//! WinRT backend: `GattServiceProvider` from an ordinary (unpackaged) desktop process.
//!
//! All WinRT objects live on one worker thread that joins the multithreaded apartment;
//! event handlers run on the WinRT thread pool and only forward to the event channel.
//! Windows has no API to disconnect a central and no "connected" event: a client becomes
//! known with its first write or subscription, identified by its device id.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{Ref, GUID, HSTRING};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicProperties, GattLocalCharacteristic, GattLocalCharacteristicParameters, GattProtectionLevel,
    GattReadRequestedEventArgs, GattServiceProvider, GattServiceProviderAdvertisementStatus,
    GattServiceProviderAdvertisementStatusChangedEventArgs, GattServiceProviderAdvertisingParameters,
    GattWriteOption, GattWriteRequestedEventArgs,
};
use windows::Devices::Bluetooth::{BluetoothAdapter, BluetoothError};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::RadioState;
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use crate::{AdapterStatus, AdvertisingState, BleError, BleEvent, ClientId, InfoValue, ServiceSpec};

enum Command {
    Notify(ClientId, Vec<u8>),
    Stop,
}

pub(crate) struct WinPeripheral {
    commands: Sender<Command>,
    limits: Arc<Mutex<HashMap<ClientId, usize>>>,
    worker: Option<JoinHandle<()>>,
}

impl WinPeripheral {
    pub(crate) fn start(spec: ServiceSpec, info: InfoValue, events: Sender<BleEvent>) -> Result<Self, BleError> {
        let (commands, command_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let limits = Arc::new(Mutex::new(HashMap::new()));
        let worker_limits = limits.clone();
        let worker = thread::Builder::new()
            .name("ble-winrt".into())
            .spawn(move || {
                // Our own apartment: the GUI thread is an STA (winit initialises COM for
                // drag and drop), where blocking on WinRT operations is not allowed.
                unsafe {
                    let _ = RoInitialize(RO_INIT_MULTITHREADED);
                }
                let variants = Variant::list(spec.diagnostic);
                match Service::create(spec, info.clone(), events.clone(), worker_limits.clone(), variants[0]) {
                    Ok(service) => {
                        let _ = ready_tx.send(Ok(()));
                        let mut worker = Worker { spec, info, events, limits: worker_limits, variants, service: Some(service) };
                        worker.run(command_rx);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| BleError::Other(format!("could not start the Bluetooth thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { commands, limits, worker: Some(worker) }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => Err(BleError::Other("the Bluetooth thread ended unexpectedly".into())),
        }
    }

    pub(crate) fn notify(&self, client: &ClientId, data: &[u8]) {
        let _ = self.commands.send(Command::Notify(client.clone(), data.to_vec()));
    }

    pub(crate) fn notify_limit(&self, client: &ClientId) -> Option<usize> {
        self.limits.lock().unwrap().get(client).copied()
    }
}

impl Drop for WinPeripheral {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The registered service. Holding the objects keeps the service and its handlers alive.
struct Service {
    provider: GattServiceProvider,
    tx: GattLocalCharacteristic,
    _info: GattLocalCharacteristic,
    _rx: GattLocalCharacteristic,
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.provider.StopAdvertising();
    }
}

/// How advertising is started. Windows decides what goes into the packet; drivers differ
/// in which of these they accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// Connectable and discoverable: the service UUID is advertised. What the watch needs.
    ConnectableDiscoverable,
    /// The same as Bluetooth 5 extended advertising (1M secondary PHY, Windows 11). Some
    /// controllers refuse legacy connectable advertising but take the extended kind; the
    /// watch (Bluetooth 5.3) can scan for it.
    ConnectableDiscoverableExtended,
    /// `StartAdvertising()` with Windows' defaults.
    Default,
    /// Connectable without the UUID: diagnostic only (the probe).
    ConnectableOnly,
    /// Diagnostic only: our characteristics under the standard 16-bit Heart Rate service
    /// UUID, as Microsoft's Bluetooth LE Explorer advertises it. If this starts where the
    /// 128-bit UUID aborts, the driver chokes on the longer advertisement, not on the
    /// unpackaged process.
    HeartRateUuid,
}

/// The Bluetooth SIG Heart Rate service (0x180D) as a full 128-bit UUID.
const HEART_RATE_SERVICE: u128 = 0x0000180D_0000_1000_8000_00805F9B34FB;

impl Variant {
    fn list(diagnostic: bool) -> &'static [Variant] {
        if diagnostic {
            &[Variant::ConnectableDiscoverable, Variant::HeartRateUuid, Variant::ConnectableDiscoverableExtended, Variant::Default, Variant::ConnectableOnly]
        } else {
            &[Variant::ConnectableDiscoverable, Variant::ConnectableDiscoverableExtended, Variant::Default]
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Variant::ConnectableDiscoverable => "connectable + discoverable (service UUID advertised)",
            Variant::ConnectableDiscoverableExtended => "connectable + discoverable, extended advertising (Bluetooth 5)",
            Variant::Default => "Windows defaults",
            Variant::ConnectableOnly => "connectable only, without service UUID (diagnostic)",
            Variant::HeartRateUuid => "connectable + discoverable with the 16-bit Heart Rate UUID like LE Explorer (diagnostic)",
        }
    }
}

/// Some drivers report Aborted first and Started a moment later; only a status that holds
/// for this long counts.
const GRACE: Duration = Duration::from_secs(3);

/// Owns the service on the worker thread: forwards notifications, watches the advertising
/// status and, while it stays aborted, rebuilds the service with the next variant.
struct Worker {
    spec: ServiceSpec,
    info: InfoValue,
    events: Sender<BleEvent>,
    limits: Arc<Mutex<HashMap<ClientId, usize>>>,
    variants: &'static [Variant],
    service: Option<Service>,
}

impl Worker {
    fn run(&mut self, commands: mpsc::Receiver<Command>) {
        let mut attempt = 0usize;
        let mut since = Instant::now();
        let mut reported: Option<AdvertisingState> = None;
        loop {
            match commands.recv_timeout(Duration::from_millis(500)) {
                Ok(Command::Notify(client, data)) => {
                    if let Some(service) = &self.service {
                        if let Err(e) = service.notify(&client, &data) {
                            let _ = self.events.send(BleEvent::Error(BleError::Other(format!("notification: {e}"))));
                        }
                    }
                }
                Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }

            let status = self.service.as_ref().map(Service::status);
            let state = match status {
                Some(s) if s == GattServiceProviderAdvertisementStatus::Started => Some(AdvertisingState::Started),
                Some(s) if s == GattServiceProviderAdvertisementStatus::StartedWithoutAllAdvertisementData => Some(AdvertisingState::StartedPartially),
                _ => None,
            };
            if let Some(state) = state {
                if reported.as_ref() != Some(&state) {
                    let _ = self.events.send(BleEvent::Log(format!("advertising runs ({})", self.variants[attempt % self.variants.len()].describe())));
                    let _ = self.events.send(BleEvent::Advertising(state.clone()));
                    reported = Some(state);
                }
                continue;
            }
            if since.elapsed() < GRACE {
                continue;
            }
            if !matches!(reported, Some(AdvertisingState::Aborted(_))) {
                let name = status.map(status_name).unwrap_or("no service");
                let reason = format!("advertising {name} after {} attempt(s)", attempt + 1);
                let _ = self.events.send(BleEvent::Advertising(AdvertisingState::Aborted(reason.clone())));
                reported = Some(AdvertisingState::Aborted(reason));
            }
            // Retry quickly a few times, then slowly, for as long as the app runs.
            let interval = if attempt < 6 { Duration::from_secs(4) } else { Duration::from_secs(20) };
            if since.elapsed() < interval {
                continue;
            }
            let name = status.map(status_name).unwrap_or("no service");
            attempt += 1;
            since = Instant::now();
            let variant = self.variants[attempt % self.variants.len()];
            let _ = self.events.send(BleEvent::Log(format!("status: {name}; rebuilding the service, attempt {}", attempt + 1)));
            self.service = None; // stop and release before registering the UUID again
            match Service::create(self.spec, self.info.clone(), self.events.clone(), self.limits.clone(), variant) {
                Ok(service) => self.service = Some(service),
                Err(e) => {
                    let _ = self.events.send(BleEvent::Log(format!("rebuild failed: {e}")));
                }
            }
        }
        self.service = None;
        let _ = self.events.send(BleEvent::Advertising(AdvertisingState::Stopped));
    }
}

impl Service {
    fn create(
        spec: ServiceSpec,
        info: InfoValue,
        events: Sender<BleEvent>,
        limits: Arc<Mutex<HashMap<ClientId, usize>>>,
        variant: Variant,
    ) -> Result<Self, BleError> {
        let status = adapter_status()?;
        if !status.low_energy {
            return Err(BleError::LowEnergyUnsupported);
        }
        if !status.peripheral_role {
            return Err(BleError::PeripheralRoleUnsupported);
        }
        if !status.powered {
            return Err(BleError::PoweredOff);
        }

        let service_uuid = if variant == Variant::HeartRateUuid { HEART_RATE_SERVICE } else { spec.service };
        let result = GattServiceProvider::CreateAsync(GUID::from_u128(service_uuid))
            .and_then(|op| op.join())
            .map_err(winrt)?;
        check(result.Error().map_err(winrt)?)?;
        let provider = result.ServiceProvider().map_err(winrt)?;
        let service = provider.Service().map_err(winrt)?;

        let make = |uuid: u128, properties: GattCharacteristicProperties, description: &str| -> Result<GattLocalCharacteristic, BleError> {
            let params = GattLocalCharacteristicParameters::new().map_err(winrt)?;
            params.SetCharacteristicProperties(properties).map_err(winrt)?;
            // Plain on purpose: an encrypted characteristic makes iOS and Windows ask for
            // Bluetooth pairing. Authentication is done by the protocol itself.
            params.SetReadProtectionLevel(GattProtectionLevel::Plain).map_err(winrt)?;
            params.SetWriteProtectionLevel(GattProtectionLevel::Plain).map_err(winrt)?;
            params.SetUserDescription(&HSTRING::from(description)).map_err(winrt)?;
            let result = service
                .CreateCharacteristicAsync(GUID::from_u128(uuid), &params)
                .and_then(|op| op.join())
                .map_err(winrt)?;
            check(result.Error().map_err(winrt)?)?;
            result.Characteristic().map_err(winrt)
        };

        let info_ch = make(spec.info, GattCharacteristicProperties::Read, "Slidecue info")?;
        let rx_ch = make(
            spec.rx,
            GattCharacteristicProperties::Write | GattCharacteristicProperties::WriteWithoutResponse,
            "Slidecue rx",
        )?;
        let tx_ch = make(spec.tx, GattCharacteristicProperties::Notify, "Slidecue tx")?;

        let read_events = events.clone();
        info_ch
            .ReadRequested(&TypedEventHandler::new(
                move |_sender: Ref<GattLocalCharacteristic>, args: Ref<GattReadRequestedEventArgs>| {
                    if let Err(e) = answer_read(&args, &info) {
                        let _ = read_events.send(BleEvent::Error(BleError::Other(format!("read request: {e}"))));
                    }
                    Ok(())
                },
            ))
            .map_err(winrt)?;

        let write_events = events.clone();
        rx_ch
            .WriteRequested(&TypedEventHandler::new(
                move |_sender: Ref<GattLocalCharacteristic>, args: Ref<GattWriteRequestedEventArgs>| {
                    match take_write(&args) {
                        Ok(event) => {
                            let _ = write_events.send(event);
                        }
                        Err(e) => {
                            let _ = write_events.send(BleEvent::Error(BleError::Other(format!("write request: {e}"))));
                        }
                    }
                    Ok(())
                },
            ))
            .map_err(winrt)?;

        let known: Arc<Mutex<HashSet<ClientId>>> = Arc::default();
        let subscribe_events = events.clone();
        tx_ch
            .SubscribedClientsChanged(&TypedEventHandler::new(move |sender: Ref<GattLocalCharacteristic>, _args: Ref<windows::core::IInspectable>| {
                let Ok(characteristic) = sender.ok() else { return Ok(()) };
                let mut now = HashMap::new();
                if let Ok(clients) = characteristic.SubscribedClients() {
                    for i in 0..clients.Size().unwrap_or(0) {
                        if let Ok(client) = clients.GetAt(i) {
                            if let (Ok(id), Ok(size)) = (client_id(&client), client.MaxNotificationSize()) {
                                now.insert(id, size as usize);
                            }
                        }
                    }
                }
                let mut known = known.lock().unwrap();
                for id in now.keys().filter(|id| !known.contains(*id)) {
                    let _ = subscribe_events.send(BleEvent::Subscribed { client: Some(id.clone()) });
                }
                for id in known.iter().filter(|id| !now.contains_key(*id)) {
                    let _ = subscribe_events.send(BleEvent::Unsubscribed { client: Some(id.clone()) });
                }
                *known = now.keys().cloned().collect();
                *limits.lock().unwrap() = now;
                Ok(())
            }))
            .map_err(winrt)?;

        let advert_events = events.clone();
        provider
            .AdvertisementStatusChanged(&TypedEventHandler::new(
                move |_sender: Ref<GattServiceProvider>, args: Ref<GattServiceProviderAdvertisementStatusChangedEventArgs>| {
                    let Ok(args) = args.ok() else { return Ok(()) };
                    let status = args.Status().unwrap_or(GattServiceProviderAdvertisementStatus::Stopped);
                    let error = args.Error().unwrap_or(BluetoothError::Success);
                    // Only logged: some Intel drivers report Aborted first and Started a moment
                    // later, so the worker judges the status after a grace period.
                    let _ = advert_events.send(BleEvent::Log(format!("advertising status {} ({})", status_name(status), describe(error))));
                    if error == BluetoothError::DisabledByPolicy || error == BluetoothError::DisabledByUser {
                        let _ = advert_events.send(BleEvent::Error(BleError::AdvertisingDisabled));
                    }
                    Ok(())
                },
            ))
            .map_err(winrt)?;

        let _ = events.send(BleEvent::Log(format!("starting advertising: {}", variant.describe())));
        match variant {
            Variant::ConnectableDiscoverable | Variant::ConnectableDiscoverableExtended | Variant::ConnectableOnly | Variant::HeartRateUuid => {
                let params = GattServiceProviderAdvertisingParameters::new().map_err(winrt)?;
                // Both must be set for the watch: only a connectable, discoverable provider
                // puts the service UUID into the advertisement, and the watch scans for it.
                params.SetIsConnectable(true).map_err(winrt)?;
                params.SetIsDiscoverable(variant != Variant::ConnectableOnly).map_err(winrt)?;
                if variant == Variant::ConnectableDiscoverableExtended {
                    // Not on older Windows builds; then this variant simply fails and the
                    // next one is tried.
                    params.SetUseLowEnergyUncoded1MPhyAsSecondaryPhy(true).map_err(winrt)?;
                }
                provider.StartAdvertisingWithParameters(&params).map_err(winrt)?;
            }
            Variant::Default => provider.StartAdvertising().map_err(winrt)?,
        }

        Ok(Self { provider, tx: tx_ch, _info: info_ch, _rx: rx_ch })
    }

    fn status(&self) -> GattServiceProviderAdvertisementStatus {
        self.provider.AdvertisementStatus().unwrap_or(GattServiceProviderAdvertisementStatus::Stopped)
    }

    fn notify(&self, client: &ClientId, data: &[u8]) -> windows::core::Result<()> {
        let clients = self.tx.SubscribedClients()?;
        for i in 0..clients.Size()? {
            let subscribed = clients.GetAt(i)?;
            if client_id(&subscribed).ok().as_ref() == Some(client) {
                let buffer = buffer(data)?;
                self.tx.NotifyValueForSubscribedClientAsync(&buffer, &subscribed)?.join()?;
            }
        }
        Ok(())
    }
}

fn answer_read(args: &Ref<GattReadRequestedEventArgs>, info: &InfoValue) -> windows::core::Result<()> {
    let args = args.ok()?;
    let deferral = args.GetDeferral()?;
    let result = (|| {
        let request = args.GetRequestAsync()?.join()?;
        let offset = request.Offset()? as usize;
        request.RespondWithValue(&buffer(&info.read_from(offset))?)
    })();
    deferral.Complete()?;
    result
}

fn take_write(args: &Ref<GattWriteRequestedEventArgs>) -> windows::core::Result<BleEvent> {
    let args = args.ok()?;
    let deferral = args.GetDeferral()?;
    let result = (|| {
        let session = args.Session()?;
        let client = session.DeviceId()?.Id()?.to_string();
        let mtu = session.MaxPduSize().ok();
        let request = args.GetRequestAsync()?.join()?;
        let data = bytes(&request.Value()?)?;
        if request.Option()? == GattWriteOption::WriteWithResponse {
            request.Respond()?;
        }
        Ok(BleEvent::Write { client, data, mtu })
    })();
    deferral.Complete()?;
    result
}

fn client_id(client: &windows::Devices::Bluetooth::GenericAttributeProfile::GattSubscribedClient) -> windows::core::Result<ClientId> {
    Ok(client.Session()?.DeviceId()?.Id()?.to_string())
}

fn buffer(data: &[u8]) -> windows::core::Result<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(data)?;
    writer.DetachBuffer()
}

fn bytes(buffer: &IBuffer) -> windows::core::Result<Vec<u8>> {
    let reader = DataReader::FromBuffer(buffer)?;
    let mut data = vec![0u8; buffer.Length()? as usize];
    reader.ReadBytes(&mut data)?;
    Ok(data)
}

fn winrt(e: windows::core::Error) -> BleError {
    BleError::Other(format!("Windows Bluetooth API: {} ({:#010x})", e.message(), e.code().0))
}

fn check(error: BluetoothError) -> Result<(), BleError> {
    if error == BluetoothError::Success {
        Ok(())
    } else if error == BluetoothError::DisabledByPolicy || error == BluetoothError::DisabledByUser {
        Err(BleError::AdvertisingDisabled)
    } else if error == BluetoothError::RadioNotAvailable {
        Err(BleError::PoweredOff)
    } else if error == BluetoothError::NotSupported {
        Err(BleError::PeripheralRoleUnsupported)
    } else {
        Err(BleError::Other(describe(error)))
    }
}

fn status_name(status: GattServiceProviderAdvertisementStatus) -> &'static str {
    match status {
        s if s == GattServiceProviderAdvertisementStatus::Created => "created",
        s if s == GattServiceProviderAdvertisementStatus::Stopped => "stopped",
        s if s == GattServiceProviderAdvertisementStatus::Started => "started",
        s if s == GattServiceProviderAdvertisementStatus::Aborted => "aborted",
        s if s == GattServiceProviderAdvertisementStatus::StartedWithoutAllAdvertisementData => "started without all data",
        _ => "unknown",
    }
}

fn describe(error: BluetoothError) -> String {
    let name = match error {
        e if e == BluetoothError::Success => "success",
        e if e == BluetoothError::RadioNotAvailable => "radio not available",
        e if e == BluetoothError::ResourceInUse => "resource in use",
        e if e == BluetoothError::OtherError => "other error",
        e if e == BluetoothError::DisabledByPolicy => "disabled by policy",
        e if e == BluetoothError::NotSupported => "not supported",
        e if e == BluetoothError::DisabledByUser => "disabled by user",
        _ => "unknown",
    };
    format!("Bluetooth error {} ({name})", error.0)
}

pub(crate) fn adapter_status() -> Result<AdapterStatus, BleError> {
    // GetDefaultAsync yields no adapter (an error here) when the PC has none or it is
    // disabled in Device Manager.
    let adapter = BluetoothAdapter::GetDefaultAsync()
        .and_then(|op| op.join())
        .map_err(|_| BleError::NoAdapter)?;
    let address = adapter.BluetoothAddress().unwrap_or(0);
    let address = (0..6).rev().map(|i| format!("{:02X}", (address >> (i * 8)) & 0xff)).collect::<Vec<_>>().join(":");
    let powered = adapter
        .GetRadioAsync()
        .and_then(|op| op.join())
        .and_then(|radio| radio.State())
        .map(|state| state == RadioState::On)
        .unwrap_or(false);
    let name = adapter
        .DeviceId()
        .and_then(|id| DeviceInformation::CreateFromIdAsync(&id))
        .and_then(|op| op.join())
        .and_then(|device| device.Name())
        .map(|name| name.to_string())
        .unwrap_or_default();
    Ok(AdapterStatus {
        name,
        address,
        low_energy: adapter.IsLowEnergySupported().unwrap_or(false),
        peripheral_role: adapter.IsPeripheralRoleSupported().unwrap_or(false),
        powered,
    })
}

/// Probe only: can this adapter advertise at all? Starts a plain, non-connectable
/// advertisement with the other WinRT API (manufacturer data, company id 0xFFFF is reserved
/// for tests) and reports the statuses it goes through within three seconds.
pub(crate) fn publisher_test() -> String {
    use windows::Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementPublisher, BluetoothLEAdvertisementPublisherStatus, BluetoothLEAdvertisementPublisherStatusChangedEventArgs,
        BluetoothLEManufacturerData,
    };
    fn name(status: BluetoothLEAdvertisementPublisherStatus) -> &'static str {
        match status {
            s if s == BluetoothLEAdvertisementPublisherStatus::Created => "created",
            s if s == BluetoothLEAdvertisementPublisherStatus::Waiting => "waiting",
            s if s == BluetoothLEAdvertisementPublisherStatus::Started => "started",
            s if s == BluetoothLEAdvertisementPublisherStatus::Stopping => "stopping",
            s if s == BluetoothLEAdvertisementPublisherStatus::Stopped => "stopped",
            s if s == BluetoothLEAdvertisementPublisherStatus::Aborted => "aborted",
            _ => "unknown",
        }
    }
    let worker = thread::spawn(|| {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let errors: Arc<Mutex<Vec<String>>> = Arc::default();
        let result = (|| -> windows::core::Result<Vec<&'static str>> {
            let publisher = BluetoothLEAdvertisementPublisher::new()?;
            let data = BluetoothLEManufacturerData::new()?;
            data.SetCompanyId(0xFFFF)?;
            data.SetData(&buffer(b"slidecue")?)?;
            publisher.Advertisement()?.ManufacturerData()?.Append(&data)?;
            let seen = errors.clone();
            publisher.StatusChanged(&TypedEventHandler::new(
                move |_sender: Ref<BluetoothLEAdvertisementPublisher>, args: Ref<BluetoothLEAdvertisementPublisherStatusChangedEventArgs>| {
                    if let Ok(args) = args.ok() {
                        let error = args.Error().unwrap_or(BluetoothError::Success);
                        seen.lock().unwrap().push(format!("{} ({})", name(args.Status().unwrap_or(BluetoothLEAdvertisementPublisherStatus::Stopped)), describe(error)));
                    }
                    Ok(())
                },
            ))?;
            publisher.Start()?;
            let mut statuses = Vec::new();
            for _ in 0..12 {
                thread::sleep(Duration::from_millis(250));
                let status = name(publisher.Status()?);
                if statuses.last() != Some(&status) {
                    statuses.push(status);
                }
            }
            let _ = publisher.Stop();
            Ok(statuses)
        })();
        match result {
            Ok(statuses) => format!("polled: {}; events: {}", statuses.join(" → "), errors.lock().unwrap().join(", ")),
            Err(e) => format!("failed: {} ({:#010x})", e.message(), e.code().0),
        }
    });
    worker.join().unwrap_or_else(|_| "failed: the test thread panicked".into())
}
