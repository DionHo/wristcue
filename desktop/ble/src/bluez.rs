//! BlueZ backend over D-Bus (`bluer`). Needs no root: Ubuntu's policy for org.bluez lets
//! every local user register GATT applications and LE advertisements.
//!
//! BlueZ starts one notification session for the characteristic, whoever subscribed, and
//! sends every notification to all subscribed centrals. Frames therefore carry the watch's
//! session tag, and `notify` ignores the client.

use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use bluer::adv::{Advertisement, Type as AdvType};
use bluer::gatt::local::{
    Application, Characteristic, CharacteristicNotifier, CharacteristicNotify, CharacteristicNotifyMethod,
    CharacteristicRead, CharacteristicWrite, CharacteristicWriteMethod, Service,
};
use bluer::Uuid;
use futures::FutureExt;
use std::sync::Arc;
use tokio::sync::{mpsc as tmpsc, Mutex};

use crate::{AdapterStatus, AdvertisingState, BleError, BleEvent, ClientId, InfoValue, ServiceSpec};

enum Command {
    Notify(Vec<u8>),
    Stop,
}

pub(crate) struct BluezPeripheral {
    commands: tmpsc::UnboundedSender<Command>,
    worker: Option<JoinHandle<()>>,
    mtu: Arc<std::sync::Mutex<Option<usize>>>,
}

impl BluezPeripheral {
    pub(crate) fn start(spec: ServiceSpec, info: InfoValue, events: Sender<BleEvent>) -> Result<Self, BleError> {
        let (commands, command_rx) = tmpsc::unbounded_channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let mtu = Arc::new(std::sync::Mutex::new(None));
        let worker_mtu = mtu.clone();
        let worker = thread::Builder::new()
            .name("ble-bluez".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        let _ = ready_tx.send(Err(BleError::Other(format!("async runtime: {e}"))));
                        return;
                    }
                };
                runtime.block_on(run(spec, info, events, command_rx, ready_tx, worker_mtu));
            })
            .map_err(|e| BleError::Other(format!("could not start the Bluetooth thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { commands, worker: Some(worker), mtu }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => Err(BleError::Other("the Bluetooth thread ended unexpectedly".into())),
        }
    }

    pub(crate) fn notify(&self, _client: &ClientId, data: &[u8]) {
        let _ = self.commands.send(Command::Notify(data.to_vec()));
    }

    pub(crate) fn notify_limit(&self, _client: &ClientId) -> Option<usize> {
        // BlueZ does not report the notification MTU; the last write's MTU is the same link's.
        *self.mtu.lock().unwrap()
    }
}

impl Drop for BluezPeripheral {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

async fn run(
    spec: ServiceSpec,
    info: InfoValue,
    events: Sender<BleEvent>,
    mut commands: tmpsc::UnboundedReceiver<Command>,
    ready: mpsc::Sender<Result<(), BleError>>,
    mtu: Arc<std::sync::Mutex<Option<usize>>>,
) {
    let setup = async {
        let session = bluer::Session::new().await.map_err(dbus_error)?;
        let adapter = session.default_adapter().await.map_err(dbus_error)?;
        if !adapter.is_powered().await.map_err(dbus_error)? {
            return Err(BleError::PoweredOff);
        }
        if adapter.supported_advertising_instances().await.unwrap_or(0) == 0 {
            return Err(BleError::PeripheralRoleUnsupported);
        }

        let notifier: Arc<Mutex<Option<CharacteristicNotifier>>> = Arc::default();
        let read_info = info.clone();
        let write_events = events.clone();
        let notify_events = events.clone();
        let notify_slot = notifier.clone();
        let write_mtu = mtu.clone();

        let app = Application {
            services: vec![Service {
                uuid: Uuid::from_u128(spec.service),
                primary: true,
                characteristics: vec![
                    Characteristic {
                        uuid: Uuid::from_u128(spec.info),
                        read: Some(CharacteristicRead {
                            read: true,
                            fun: Box::new(move |request| {
                                let value = read_info.read_from(request.offset as usize);
                                async move { Ok(value) }.boxed()
                            }),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    Characteristic {
                        uuid: Uuid::from_u128(spec.rx),
                        write: Some(CharacteristicWrite {
                            write: true,
                            write_without_response: true,
                            method: CharacteristicWriteMethod::Fun(Box::new(move |data, request| {
                                *write_mtu.lock().unwrap() = Some(request.mtu.saturating_sub(3) as usize);
                                let _ = write_events.send(BleEvent::Write {
                                    client: request.device_address.to_string(),
                                    data,
                                    mtu: Some(request.mtu),
                                });
                                async move { Ok(()) }.boxed()
                            })),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    Characteristic {
                        uuid: Uuid::from_u128(spec.tx),
                        notify: Some(CharacteristicNotify {
                            notify: true,
                            method: CharacteristicNotifyMethod::Fun(Box::new(move |new_notifier| {
                                let slot = notify_slot.clone();
                                let events = notify_events.clone();
                                async move {
                                    let stopped = new_notifier.stopped();
                                    *slot.lock().await = Some(new_notifier);
                                    let _ = events.send(BleEvent::Subscribed { client: None });
                                    tokio::spawn(async move {
                                        stopped.await;
                                        let _ = events.send(BleEvent::Unsubscribed { client: None });
                                    });
                                }
                                .boxed()
                            })),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let app_handle = adapter.serve_gatt_application(app).await.map_err(dbus_error)?;

        let advertisement = Advertisement {
            advertisement_type: AdvType::Peripheral,
            service_uuids: [Uuid::from_u128(spec.service)].into_iter().collect(),
            discoverable: Some(true),
            local_name: spec.local_name.map(str::to_owned),
            ..Default::default()
        };
        let adv_handle = adapter.advertise(advertisement).await.map_err(dbus_error)?;
        Ok((session, app_handle, adv_handle, notifier))
    };

    let (_session, app_handle, adv_handle, notifier) = match setup.await {
        Ok(parts) => {
            let _ = ready.send(Ok(()));
            let _ = events.send(BleEvent::Advertising(AdvertisingState::Started));
            parts
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };

    while let Some(command) = commands.recv().await {
        match command {
            Command::Notify(data) => {
                let mut slot = notifier.lock().await;
                if let Some(active) = slot.as_mut() {
                    if active.notify(data).await.is_err() {
                        // The session ended; the next subscription brings a new notifier.
                        *slot = None;
                    }
                }
            }
            Command::Stop => break,
        }
    }
    drop(adv_handle);
    drop(app_handle);
    let _ = events.send(BleEvent::Advertising(AdvertisingState::Stopped));
}

fn dbus_error(e: bluer::Error) -> BleError {
    let text = e.to_string();
    // org.freedesktop.DBus.Error.ServiceUnknown: nobody owns org.bluez, bluetoothd is down.
    if text.contains("ServiceUnknown") || text.contains("org.bluez was not provided") {
        BleError::ServiceUnavailable(text)
    } else if text.contains("No such adapter") || text.contains("NotFound") || e.kind == bluer::ErrorKind::NotFound {
        BleError::NoAdapter
    } else if text.contains("NotPermitted") || text.contains("Not Permitted") {
        BleError::AdvertisingDisabled
    } else {
        BleError::Other(text)
    }
}

pub(crate) fn adapter_status() -> Result<AdapterStatus, BleError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| BleError::Other(format!("async runtime: {e}")))?;
    runtime.block_on(async {
        let session = bluer::Session::new().await.map_err(dbus_error)?;
        let adapter = session.default_adapter().await.map_err(dbus_error)?;
        Ok(AdapterStatus {
            name: adapter.alias().await.unwrap_or_else(|_| adapter.name().to_owned()),
            address: adapter.address().await.map(|a| a.to_string()).unwrap_or_default(),
            low_energy: true,
            peripheral_role: adapter.supported_advertising_instances().await.unwrap_or(0) > 0,
            powered: adapter.is_powered().await.unwrap_or(false),
        })
    })
}
