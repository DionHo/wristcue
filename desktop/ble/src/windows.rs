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
    GattCharacteristicProperties, GattCommunicationStatus, GattLocalCharacteristic, GattLocalCharacteristicParameters,
    GattProtectionLevel, GattReadRequestedEventArgs, GattServiceProvider, GattServiceProviderAdvertisementStatus,
    GattServiceProviderAdvertisementStatusChangedEventArgs, GattServiceProviderAdvertisingParameters, GattSession,
    GattSessionStatus, GattSessionStatusChangedEventArgs, GattWriteOption, GattWriteRequestedEventArgs,
};
use windows::Devices::Bluetooth::{
    BluetoothAdapter, BluetoothError, BluetoothLEDevice, BluetoothLEPreferredConnectionParameters,
    BluetoothLEPreferredConnectionParametersRequest, BluetoothLEPreferredConnectionParametersRequestStatus,
};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioState};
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
        let activity = Arc::new(Mutex::new(None));
        let worker = thread::Builder::new()
            .name("ble-winrt".into())
            .spawn(move || {
                // Our own apartment: the GUI thread is an STA (winit initialises COM for
                // drag and drop), where blocking on WinRT operations is not allowed.
                unsafe {
                    let _ = RoInitialize(RO_INIT_MULTITHREADED);
                }
                let variants = Variant::list(&spec);
                let sessions = Sessions::default();
                match Service::create(spec, info.clone(), events.clone(), worker_limits.clone(), activity.clone(), sessions.clone(), variants[0]) {
                    Ok(service) => {
                        let _ = ready_tx.send(Ok(()));
                        let _radio = watch_radio(&events);
                        let mut worker =
                            Worker { spec, info, events, limits: worker_limits, activity, sessions, variants, service: Some(service) };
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

/// The GATT sessions of the watches that wrote or subscribed, with their status handlers,
/// so the debug log shows when and why Windows closed a connection (the watch left, or the
/// link was lost). Holding a session does not keep the connection up (`MaintainConnection`
/// stays off).
#[derive(Clone, Default)]
struct Sessions(Arc<Mutex<HashMap<ClientId, Tracked>>>);

struct Tracked {
    _session: GattSession,
    /// Filled in from another thread once the device is found; dropped with the session,
    /// which also withdraws the request for a shorter connection interval.
    _tuning: Arc<Mutex<Option<LinkTuning>>>,
}

/// The connection interval: the watch (the central) chooses it, and pointer moves can only
/// reach the PC once per interval. Logged, and a shorter one requested. The request API
/// exists from Windows 11 on and is meant for connections the PC started; whether it works
/// for ours, and whether the watch agrees, only the log can tell.
struct LinkTuning {
    _device: BluetoothLEDevice,
    _request: Option<BluetoothLEPreferredConnectionParametersRequest>,
}

fn tune_link(client: &ClientId, events: &Sender<BleEvent>) -> windows::core::Result<LinkTuning> {
    let device = BluetoothLEDevice::FromIdAsync(&HSTRING::from(client.as_str()))?.join()?;
    let _ = events.send(BleEvent::Log(format!("{}: connection {}", short(client), connection_parameters(&device))));
    let changed_events = events.clone();
    let changed_client = client.clone();
    device.ConnectionParametersChanged(&TypedEventHandler::new(move |sender: Ref<BluetoothLEDevice>, _args: Ref<windows::core::IInspectable>| {
        if let Ok(device) = sender.ok() {
            let _ = changed_events.send(BleEvent::Log(format!("{}: connection now {}", short(&changed_client), connection_parameters(device))));
        }
        Ok(())
    }))?;
    let request = BluetoothLEPreferredConnectionParameters::ThroughputOptimized().and_then(|p| device.RequestPreferredConnectionParameters(&p));
    let note = match &request {
        Ok(request) => match request.Status() {
            Ok(s) if s == BluetoothLEPreferredConnectionParametersRequestStatus::Success => "accepted by Windows".to_string(),
            Ok(s) if s == BluetoothLEPreferredConnectionParametersRequestStatus::DeviceNotAvailable => "device not available".into(),
            Ok(s) if s == BluetoothLEPreferredConnectionParametersRequestStatus::AccessDenied => "access denied".into(),
            Ok(s) => format!("status {}", s.0),
            Err(e) => format!("status unknown ({})", e.message()),
        },
        Err(e) => format!("failed ({})", e.message()),
    };
    let _ = events.send(BleEvent::Log(format!("{}: asked for a shorter connection interval: {note}", short(client))));
    Ok(LinkTuning { _device: device, _request: request.ok() })
}

fn connection_parameters(device: &BluetoothLEDevice) -> String {
    match device.GetConnectionParameters() {
        Ok(p) => format!(
            "interval {} ms, peripheral latency {}, supervision timeout {} ms",
            p.ConnectionInterval().map(|i| format!("{:.2}", f64::from(i) * 1.25)).unwrap_or("?".into()),
            p.ConnectionLatency().map(|l| l.to_string()).unwrap_or("?".into()),
            p.LinkTimeout().map(|t| (u32::from(t) * 10).to_string()).unwrap_or("?".into()),
        ),
        Err(e) => format!("parameters not available ({})", e.message()),
    }
}

impl Sessions {
    /// Starts watching the session of `client` if it is new.
    fn track(&self, client: &ClientId, session: GattSession, events: &Sender<BleEvent>) {
        let mut known = self.0.lock().unwrap();
        if known.contains_key(client) {
            return;
        }
        let status_events = events.clone();
        let status_sessions = self.clone();
        let status_client = client.clone();
        let registered = session.SessionStatusChanged(&TypedEventHandler::new(
            move |_sender: Ref<GattSession>, args: Ref<GattSessionStatusChangedEventArgs>| {
                let Ok(args) = args.ok() else { return Ok(()) };
                let status = args.Status().unwrap_or(GattSessionStatus::Closed);
                let error = args.Error().unwrap_or(BluetoothError::Success);
                let name = if status == GattSessionStatus::Active { "active" } else { "closed" };
                let _ = status_events.send(BleEvent::Log(format!("{}: GATT session {name} ({})", short(&status_client), describe(error))));
                if status == GattSessionStatus::Closed {
                    status_sessions.0.lock().unwrap().remove(&status_client);
                }
                Ok(())
            },
        ));
        let pdu_events = events.clone();
        let pdu_client = client.clone();
        let _ = session.MaxPduSizeChanged(&TypedEventHandler::new(move |sender: Ref<GattSession>, _args: Ref<windows::core::IInspectable>| {
            if let Ok(session) = sender.ok() {
                let size = session.MaxPduSize().map(|s| s.to_string()).unwrap_or("?".into());
                let _ = pdu_events.send(BleEvent::Log(format!("{}: ATT MTU now {size}", short(&pdu_client))));
            }
            Ok(())
        }));
        let state = match session.SessionStatus() {
            Ok(s) if s == GattSessionStatus::Active => "active",
            Ok(_) => "closed",
            Err(_) => "?",
        };
        let pdu = session.MaxPduSize().map(|s| s.to_string()).unwrap_or("?".into());
        let note = if registered.is_err() { "; status changes not available" } else { "" };
        let _ = events.send(BleEvent::Log(format!("{}: watching GATT session ({state}, ATT MTU {pdu}){note}", short(client))));
        let tuning: Arc<Mutex<Option<LinkTuning>>> = Arc::default();
        known.insert(client.clone(), Tracked { _session: session, _tuning: tuning.clone() });
        // Finding the device blocks; not in a Bluetooth event handler.
        let tune_events = events.clone();
        let tune_client = client.clone();
        thread::spawn(move || {
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            match tune_link(&tune_client, &tune_events) {
                Ok(link) => *tuning.lock().unwrap() = Some(link),
                Err(e) => {
                    let _ = tune_events.send(BleEvent::Log(format!("{}: connection interval not available ({})", short(&tune_client), e.message())));
                }
            }
        });
    }
}

/// The end of a WinRT device id ("BluetoothLE#BluetoothLE<adapter>-<peer>"): the peer's
/// address, enough to tell connections apart.
fn short(client: &str) -> &str {
    client.rsplit(['-', '#']).next().unwrap_or(client)
}

/// Logs when the Bluetooth radio is switched off or on (by the user, airplane mode, or a
/// driver reset). The returned radio must be kept for the handler to stay registered.
fn watch_radio(events: &Sender<BleEvent>) -> Option<Radio> {
    let radio = BluetoothAdapter::GetDefaultAsync().and_then(|op| op.join()).and_then(|a| a.GetRadioAsync()).and_then(|op| op.join()).ok()?;
    let radio_events = events.clone();
    radio
        .StateChanged(&TypedEventHandler::new(move |sender: Ref<Radio>, _args: Ref<windows::core::IInspectable>| {
            if let Ok(radio) = sender.ok() {
                let state = match radio.State() {
                    Ok(s) if s == RadioState::On => "on",
                    Ok(s) if s == RadioState::Off => "off",
                    Ok(s) if s == RadioState::Disabled => "disabled",
                    _ => "unknown",
                };
                let _ = radio_events.send(BleEvent::Log(format!("Bluetooth radio {state}")));
            }
            Ok(())
        }))
        .ok()?;
    Some(radio)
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
    /// The same service under its 16-bit fallback UUID. The MediaTek MT7922 driver
    /// (24.34.2.208) aborts every advertisement with our 128-bit UUID at once but starts
    /// this one; the watch scans for both UUIDs.
    ShortUuid,
    /// Bluetooth 5 extended advertising (1M secondary PHY, Windows 11). Some controllers
    /// refuse legacy connectable advertising but take the extended kind; the watch
    /// (Bluetooth 5.3) can scan for it.
    ConnectableDiscoverableExtended,
    /// Diagnostic only: our characteristics under the standard 16-bit Heart Rate service
    /// UUID, as Microsoft's Bluetooth LE Explorer advertises it. The reference that is
    /// known to start where the 128-bit UUID aborts.
    HeartRateUuid,
    /// Diagnostic only: `StartAdvertising()` with Windows' defaults (not discoverable).
    Default,
    /// Diagnostic only: connectable without the UUID.
    ConnectableOnly,
}

/// The Bluetooth SIG Heart Rate service (0x180D) as a full 128-bit UUID.
const HEART_RATE_SERVICE: u128 = 0x0000180D_0000_1000_8000_00805F9B34FB;

impl Variant {
    /// The order in which they are tried. The app only uses the ones the watch can find:
    /// it scans for the service UUIDs, so an advertisement without one is useless.
    fn list(spec: &ServiceSpec) -> Vec<Variant> {
        let all: &[Variant] = if spec.diagnostic {
            &[
                Variant::ConnectableDiscoverable,
                Variant::ShortUuid,
                Variant::ConnectableDiscoverableExtended,
                Variant::HeartRateUuid,
                Variant::Default,
                Variant::ConnectableOnly,
            ]
        } else {
            &[Variant::ConnectableDiscoverable, Variant::ShortUuid, Variant::ConnectableDiscoverableExtended]
        };
        all.iter().copied().filter(|v| *v != Variant::ShortUuid || spec.short_service.is_some()).collect()
    }

    fn service_uuid(self, spec: &ServiceSpec) -> u128 {
        match self {
            Variant::ShortUuid => spec.short_service.unwrap_or(spec.service),
            Variant::HeartRateUuid => HEART_RATE_SERVICE,
            _ => spec.service,
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Variant::ConnectableDiscoverable => "connectable + discoverable (128-bit service UUID advertised)",
            Variant::ShortUuid => "connectable + discoverable with the 16-bit fallback UUID",
            Variant::ConnectableDiscoverableExtended => "connectable + discoverable, extended advertising (Bluetooth 5)",
            Variant::HeartRateUuid => "connectable + discoverable with the 16-bit Heart Rate UUID like LE Explorer (diagnostic)",
            Variant::Default => "Windows defaults (diagnostic)",
            Variant::ConnectableOnly => "connectable only, without service UUID (diagnostic)",
        }
    }
}

/// Some drivers report Aborted first and Started a moment later; only a status that holds
/// for this long counts.
const GRACE: Duration = Duration::from_secs(3);

/// How long the probe's survey gives each variant before it notes the status.
const SURVEY_HOLD: Duration = Duration::from_secs(5);

/// A subscribed central that wrote within this time counts as connected. The watch pings
/// every 10 s; the limit guards against a subscription Windows never cleaned up.
const ACTIVE_CLIENT: Duration = Duration::from_secs(30);

fn is_running(status: Option<GattServiceProviderAdvertisementStatus>) -> bool {
    status == Some(GattServiceProviderAdvertisementStatus::Started)
        || status == Some(GattServiceProviderAdvertisementStatus::StartedWithoutAllAdvertisementData)
}

/// Owns the service on the worker thread: forwards notifications, watches the advertising
/// status and, while it stays aborted, rebuilds the service with the next variant.
struct Worker {
    spec: ServiceSpec,
    info: InfoValue,
    events: Sender<BleEvent>,
    limits: Arc<Mutex<HashMap<ClientId, usize>>>,
    /// When a central last wrote to rx.
    activity: Arc<Mutex<Option<Instant>>>,
    sessions: Sessions,
    variants: Vec<Variant>,
    service: Option<Service>,
}

/// The owner dropped the peripheral.
struct Stopped;

impl Worker {
    fn log(&self, text: String) {
        let _ = self.events.send(BleEvent::Log(text));
    }

    /// Waits up to `timeout` for a command and handles it.
    fn handle(&self, commands: &mpsc::Receiver<Command>, timeout: Duration) -> Result<(), Stopped> {
        match commands.recv_timeout(timeout) {
            Ok(Command::Notify(client, data)) => {
                if let Some(service) = &self.service {
                    match service.notify(&client, &data) {
                        Ok(Delivery::Sent) => {}
                        Ok(Delivery::NotSubscribed) => self.log(format!("{}: notification dropped, not subscribed (any more)", short(&client))),
                        Ok(Delivery::Failed(why)) => self.log(format!("{}: notification failed: {why}", short(&client))),
                        Err(e) => {
                            let _ = self.events.send(BleEvent::Error(BleError::Other(format!("notification: {e}"))));
                        }
                    }
                }
                Ok(())
            }
            Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => Err(Stopped),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
        }
    }

    /// Replaces the service with one advertised the given way.
    fn rebuild(&mut self, variant: Variant) {
        self.service = None; // stop and release before registering a UUID again
        match Service::create(
            self.spec,
            self.info.clone(),
            self.events.clone(),
            self.limits.clone(),
            self.activity.clone(),
            self.sessions.clone(),
            variant,
        ) {
            Ok(service) => self.service = Some(service),
            Err(e) => self.log(format!("rebuild failed: {e}")),
        }
    }

    fn status(&self) -> Option<GattServiceProviderAdvertisementStatus> {
        self.service.as_ref().map(Service::status)
    }

    /// For the debug log: how long ago a watch last wrote, and how many are subscribed.
    fn activity_note(&self) -> String {
        let last = self.activity.lock().unwrap().map(|t| format!("{:.0} s ago", t.elapsed().as_secs_f64())).unwrap_or("never".into());
        format!("last write {last}, {} subscribed", self.limits.lock().unwrap().len())
    }

    fn client_connected(&self) -> bool {
        let recent = self.activity.lock().unwrap().is_some_and(|t| t.elapsed() < ACTIVE_CLIENT);
        recent && !self.limits.lock().unwrap().is_empty()
    }

    fn run(&mut self, commands: mpsc::Receiver<Command>) {
        let _ = self.advertise(&commands);
        self.service = None;
        let _ = self.events.send(BleEvent::Advertising(AdvertisingState::Stopped));
    }

    fn advertise(&mut self, commands: &mpsc::Receiver<Command>) -> Result<(), Stopped> {
        let first = if self.spec.diagnostic { self.survey(commands)? } else { 0 };
        self.watch(commands, first)
    }

    /// Probe only: tries every variant for a few seconds and logs how each fared, so one
    /// run shows the whole picture. Leaves the first variant that started in place and
    /// returns its index.
    fn survey(&mut self, commands: &mpsc::Receiver<Command>) -> Result<usize, Stopped> {
        let count = self.variants.len();
        self.log(format!("trying all {count} ways to advertise, {} s each", SURVEY_HOLD.as_secs()));
        let mut results = Vec::new();
        for index in 0..count {
            let variant = self.variants[index];
            if index > 0 {
                self.rebuild(variant);
            }
            let since = Instant::now();
            while since.elapsed() < SURVEY_HOLD {
                self.handle(commands, Duration::from_millis(250))?;
            }
            let status = self.status();
            results.push(is_running(status));
            self.log(format!("RESULT {}/{count}: {} – {}", index + 1, status.map(status_name).unwrap_or("no service"), variant.describe()));
        }
        let Some(first) = results.iter().position(|ok| *ok) else {
            self.log("none of them started; retrying in turn".into());
            self.rebuild(self.variants[0]);
            return Ok(0);
        };
        self.log(format!("keeping: {}", self.variants[first].describe()));
        self.rebuild(self.variants[first]);
        Ok(first)
    }

    /// Reports the advertising state and, while it is not running, rebuilds the service
    /// with the next variant, for as long as the owner keeps the peripheral.
    fn watch(&mut self, commands: &mpsc::Receiver<Command>, first: usize) -> Result<(), Stopped> {
        let mut index = first;
        let mut rebuilds = 0usize;
        let mut working: Option<usize> = None;
        let mut holding = false;
        let mut since = Instant::now();
        let mut reported: Option<AdvertisingState> = None;
        loop {
            self.handle(commands, Duration::from_millis(500))?;

            let status = self.status();
            let name = status.map(status_name).unwrap_or("no service");
            if is_running(status) {
                rebuilds = 0;
                working = Some(index);
                holding = false;
                let state = if status == Some(GattServiceProviderAdvertisementStatus::Started) {
                    AdvertisingState::Started
                } else {
                    AdvertisingState::StartedPartially
                };
                if reported.as_ref() != Some(&state) {
                    self.log(format!("advertising runs ({})", self.variants[index].describe()));
                    let _ = self.events.send(BleEvent::Advertising(state.clone()));
                    reported = Some(state);
                }
                continue;
            }
            if self.client_connected() {
                // Some controllers stop advertising while a central is connected. Rebuilding
                // the service then would cut the watch off, so it stays until the watch leaves.
                if !holding {
                    self.log(format!("advertising {name} while a watch is connected; service left alone"));
                    holding = true;
                }
                since = Instant::now();
                continue;
            }
            if holding {
                self.log(format!("no watch active any more ({})", self.activity_note()));
            }
            holding = false;
            if since.elapsed() < GRACE {
                continue;
            }
            // Only once every variant had its turn: on a driver that refuses the first, the
            // fallback usually starts seconds later, and the window should not flash a warning.
            if rebuilds + 1 >= self.variants.len() && !matches!(reported, Some(AdvertisingState::Aborted(_))) {
                let reason = format!("advertising {name} after {} attempt(s)", rebuilds + 1);
                let _ = self.events.send(BleEvent::Advertising(AdvertisingState::Aborted(reason.clone())));
                reported = Some(AdvertisingState::Aborted(reason));
            }
            // Retry quickly a few times, then slowly.
            let interval = if rebuilds < 6 { Duration::from_secs(4) } else { Duration::from_secs(20) };
            if since.elapsed() < interval {
                continue;
            }
            rebuilds += 1;
            // The way that worked before gets two more tries before the others: after a
            // watch disconnects, the fallback that started once usually starts again.
            index = match working {
                Some(w) if rebuilds <= 2 => w,
                _ => (index + 1) % self.variants.len(),
            };
            since = Instant::now();
            if !matches!(reported, Some(AdvertisingState::Aborted(_))) {
                reported = None; // report "runs" again once it is back
            }
            self.log(format!("status: {name}; rebuilding the service, attempt {} ({})", rebuilds + 1, self.activity_note()));
            self.rebuild(self.variants[index]);
        }
    }
}

impl Service {
    fn create(
        spec: ServiceSpec,
        info: InfoValue,
        events: Sender<BleEvent>,
        limits: Arc<Mutex<HashMap<ClientId, usize>>>,
        activity: Arc<Mutex<Option<Instant>>>,
        sessions: Sessions,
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

        let result = GattServiceProvider::CreateAsync(GUID::from_u128(variant.service_uuid(&spec)))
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
        let write_sessions = sessions.clone();
        rx_ch
            .WriteRequested(&TypedEventHandler::new(
                move |_sender: Ref<GattLocalCharacteristic>, args: Ref<GattWriteRequestedEventArgs>| {
                    match take_write(&args) {
                        Ok((event, session)) => {
                            *activity.lock().unwrap() = Some(Instant::now());
                            if let BleEvent::Write { client, .. } = &event {
                                write_sessions.track(client, session, &write_events);
                            }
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
                                if let Ok(session) = client.Session() {
                                    sessions.track(&id, session, &subscribe_events);
                                }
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
            Variant::ConnectableDiscoverable
            | Variant::ShortUuid
            | Variant::ConnectableDiscoverableExtended
            | Variant::ConnectableOnly
            | Variant::HeartRateUuid => {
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

    fn notify(&self, client: &ClientId, data: &[u8]) -> windows::core::Result<Delivery> {
        let clients = self.tx.SubscribedClients()?;
        for i in 0..clients.Size()? {
            let subscribed = clients.GetAt(i)?;
            if client_id(&subscribed).ok().as_ref() == Some(client) {
                let buffer = buffer(data)?;
                let result = self.tx.NotifyValueForSubscribedClientAsync(&buffer, &subscribed)?.join()?;
                let status = result.Status()?;
                if status == GattCommunicationStatus::Success {
                    return Ok(Delivery::Sent);
                }
                let name = match status {
                    s if s == GattCommunicationStatus::Unreachable => "unreachable",
                    s if s == GattCommunicationStatus::ProtocolError => "protocol error",
                    s if s == GattCommunicationStatus::AccessDenied => "access denied",
                    _ => "unknown status",
                };
                let code = result.ProtocolError().and_then(|r| r.Value()).map(|c| format!(" {c:#04x}")).unwrap_or_default();
                return Ok(Delivery::Failed(format!("{name}{code}")));
            }
        }
        Ok(Delivery::NotSubscribed)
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

/// What became of a notification.
enum Delivery {
    Sent,
    /// The watch is not (or no longer) in the subscriber list; nothing was sent.
    NotSubscribed,
    Failed(String),
}

fn take_write(args: &Ref<GattWriteRequestedEventArgs>) -> windows::core::Result<(BleEvent, GattSession)> {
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
        Ok((BleEvent::Write { client, data, mtu }, session))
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
