//! Bluetooth LE peripheral role for the PC companion: one primary GATT service with three
//! characteristics (info: read, rx: write, tx: notify), advertised so that the watch can
//! scan for the service UUID.
//!
//! Two backends behind one API, chosen at compile time:
//! - Windows: WinRT `GattServiceProvider` (works unpackaged and without admin rights, as
//!   long as the adapter supports the peripheral role).
//! - Linux: BlueZ over D-Bus via `bluer`; Ubuntu's D-Bus policy lets every local user
//!   register GATT applications and advertisements, so no root and no extra group.
//!
//! Both run on their own thread and report through an `mpsc` channel, so the caller never
//! has to deal with WinRT apartments or an async runtime.

use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
mod bluez;
#[cfg(windows)]
mod windows;

/// UUIDs of the service and its characteristics, as 128-bit numbers.
#[derive(Clone, Copy, Debug)]
pub struct ServiceSpec {
    pub service: u128,
    pub info: u128,
    pub rx: u128,
    pub tx: u128,
    /// Windows: a fallback service UUID of the 16-bit form (Bluetooth base UUID), used when
    /// the driver refuses to advertise the 128-bit one (MediaTek MT7922: aborts at once,
    /// while 16-bit service UUIDs start). The characteristics stay the same, so the watch
    /// still recognises the service by them and by the info value. BlueZ ignores it.
    pub short_service: Option<u128>,
    /// Local name in the advertisement. Only BlueZ honours it; Windows always advertises the
    /// computer's Bluetooth name and needs admin rights to change it.
    pub local_name: Option<&'static str>,
    /// Windows, probe only: first try every way of advertising for a few seconds and log how
    /// each fared, including ones that are useless for the watch (no service UUID, a
    /// standard 16-bit UUID), then keep the first one that started.
    pub diagnostic: bool,
}

/// Identifies a connected central for the lifetime of its connection: the WinRT device id
/// on Windows, the Bluetooth address on Linux.
pub type ClientId = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BleError {
    NoAdapter,
    LowEnergyUnsupported,
    PeripheralRoleUnsupported,
    PoweredOff,
    /// Advertising blocked by an MDM/group policy or switched off by the user.
    AdvertisingDisabled,
    /// The Bluetooth service of the system is not reachable (bluetoothd not running).
    ServiceUnavailable(String),
    Other(String),
}

impl fmt::Display for BleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BleError::NoAdapter => write!(f, "no Bluetooth adapter found"),
            BleError::LowEnergyUnsupported => write!(f, "the Bluetooth adapter does not support Bluetooth LE"),
            BleError::PeripheralRoleUnsupported => write!(f, "the Bluetooth adapter does not support the peripheral role"),
            BleError::PoweredOff => write!(f, "Bluetooth is switched off"),
            BleError::AdvertisingDisabled => write!(f, "Bluetooth advertising is disabled by policy or settings"),
            BleError::ServiceUnavailable(detail) => write!(f, "the Bluetooth service is not available: {detail}"),
            BleError::Other(detail) => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for BleError {}

/// What the adapter can do, for the status line and the probe.
#[derive(Debug, Clone, Default)]
pub struct AdapterStatus {
    pub name: String,
    pub address: String,
    pub low_energy: bool,
    pub peripheral_role: bool,
    pub powered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvertisingState {
    Started,
    /// Started, but Windows could not fit everything into the advertisement.
    StartedPartially,
    Stopped,
    Aborted(String),
}

#[derive(Debug, Clone)]
pub enum BleEvent {
    Advertising(AdvertisingState),
    /// A complete GATT write to rx. `mtu` is the negotiated ATT MTU when the backend knows it.
    Write { client: ClientId, data: Vec<u8>, mtu: Option<u16> },
    /// A central started or stopped notifications on tx. BlueZ does not say which one.
    Subscribed { client: Option<ClientId> },
    Unsubscribed { client: Option<ClientId> },
    Error(BleError),
    /// Details for diagnostics (advertising status changes, retries); not for the user.
    Log(String),
}

/// The value of the info characteristic; the caller may change it at any time (for the
/// "pairing open" flag), reads always see the current bytes.
#[derive(Clone, Default)]
pub struct InfoValue(Arc<Mutex<Vec<u8>>>);

impl InfoValue {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Arc::new(Mutex::new(bytes)))
    }

    pub fn set(&self, bytes: Vec<u8>) {
        *self.0.lock().unwrap() = bytes;
    }

    /// The bytes from `offset` on: long values are read in pieces (ATT Read Blob).
    pub fn read_from(&self, offset: usize) -> Vec<u8> {
        let value = self.0.lock().unwrap();
        value.get(offset..).map(<[u8]>::to_vec).unwrap_or_default()
    }
}

/// A running peripheral. Dropping it stops advertising and removes the service.
pub struct Peripheral {
    #[cfg(windows)]
    inner: windows::WinPeripheral,
    #[cfg(target_os = "linux")]
    inner: bluez::BluezPeripheral,
}

impl Peripheral {
    /// Checks the adapter, registers the service and starts advertising.
    #[allow(unused_variables)]
    pub fn start(spec: ServiceSpec, info: InfoValue, events: Sender<BleEvent>) -> Result<Self, BleError> {
        #[cfg(windows)]
        {
            Ok(Self { inner: windows::WinPeripheral::start(spec, info, events)? })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self { inner: bluez::BluezPeripheral::start(spec, info, events)? })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Err(BleError::Other("this platform has no Bluetooth LE peripheral backend yet".into()))
        }
    }

    /// Sends `data` as one notification on tx. Windows addresses the given client; BlueZ
    /// notifies every subscribed central, so frames carry the watch's session tag.
    pub fn notify(&self, client: &ClientId, data: &[u8]) {
        self.inner.notify(client, data);
    }

    /// The largest notification the client can take, if the backend knows it.
    pub fn notify_limit(&self, client: &ClientId) -> Option<usize> {
        self.inner.notify_limit(client)
    }
}

/// Reports what the default adapter can do without registering anything.
pub fn adapter_status() -> Result<AdapterStatus, BleError> {
    #[cfg(windows)]
    {
        windows::adapter_status()
    }
    #[cfg(target_os = "linux")]
    {
        bluez::adapter_status()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(BleError::Other("this platform has no Bluetooth LE peripheral backend yet".into()))
    }
}

/// Windows only: whether a plain, non-connectable advertisement starts at all. Tells a
/// driver that can't advertise from one that only refuses connectable advertising.
pub fn publisher_test() -> Option<String> {
    #[cfg(windows)]
    {
        Some(windows::publisher_test())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Formats a 128-bit UUID the usual way, for logs.
pub fn uuid_string(value: u128) -> String {
    let b = value.to_be_bytes();
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_formatting() {
        assert_eq!(uuid_string(0xD5B8E34B_30D4_4B2F_ADD0_6EC11AEC7513), "D5B8E34B-30D4-4B2F-ADD0-6EC11AEC7513");
    }

    #[test]
    fn info_reads_from_offset() {
        let info = InfoValue::new(vec![1, 2, 3, 4]);
        assert_eq!(info.read_from(0), vec![1, 2, 3, 4]);
        assert_eq!(info.read_from(3), vec![4]);
        assert!(info.read_from(9).is_empty());
    }
}
