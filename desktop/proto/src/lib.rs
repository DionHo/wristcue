//! The Slidecue protocol between the watch (BLE central) and the PC (peripheral), without
//! any I/O: frame layouts, fragmentation into GATT values, the pairing handshake with its
//! six-digit code, the authenticated session and its commands.
//!
//! The byte layout is specified in docs/PROTOCOL.md and pinned by fixtures/protocol/
//! vectors.json, which the Swift side (WristcueKit) reproduces as well.
//!
//! Security goal: nobody without a pairing can make the PC press keys or move the mouse.
//! Confidentiality is not a goal; nothing is encrypted.

pub mod crypto;
pub mod fragment;
pub mod frame;
pub mod info;
pub mod pairing;
pub mod session;
#[cfg(feature = "watch-side")]
pub mod watch;

pub use frame::{Button, ButtonAction, Command, KeyCode, PcFrame, Status, WatchFrame};

/// First byte of every frame and of the info value.
pub const VERSION: u8 = 1;

/// Identifiers of the GATT service and its characteristics.
pub mod uuids {
    pub const SERVICE: u128 = 0xD5B8E34B_30D4_4B2F_ADD0_6EC11AEC7513;
    /// Fallback for Windows drivers that abort advertising a 128-bit service UUID: the same
    /// service under the 16-bit UUID 0xD5B8 (Bluetooth base UUID). Not assigned by the
    /// Bluetooth SIG; picked far from every assigned block. The watch scans for both and
    /// tells a Slidecue PC from anything else by the characteristics and the info value.
    pub const SHORT_SERVICE: u128 = 0x0000D5B8_0000_1000_8000_00805F9B34FB;
    /// Read: version, flags, PC id, PC name.
    pub const INFO: u128 = 0xD5B8E34C_30D4_4B2F_ADD0_6EC11AEC7513;
    /// Write / write without response: frames from the watch.
    pub const RX: u128 = 0xD5B8E34D_30D4_4B2F_ADD0_6EC11AEC7513;
    /// Notify: frames from the PC.
    pub const TX: u128 = 0xD5B8E34E_30D4_4B2F_ADD0_6EC11AEC7513;
}

/// Session tag chosen by the watch per connection. It is echoed in every PC frame because
/// BlueZ notifies all subscribed centrals; a watch drops frames with another tag.
pub type Sid = [u8; 4];
pub type WatchId = [u8; 8];
pub type PcId = [u8; 8];
pub type Nonce = [u8; 16];

/// Longest name the watch shows, in bytes of UTF-8.
pub const MAX_NAME: usize = 40;

/// Cuts a name to at most `MAX_NAME` bytes without splitting a character.
pub fn clip_name(name: &str) -> &str {
    if name.len() <= MAX_NAME {
        return name;
    }
    let mut end = MAX_NAME;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

#[cfg(test)]
mod tests {
    use super::uuids;

    /// The fallback must be a 16-bit UUID on the Bluetooth base, or Windows advertises it in
    /// the long form again; the watch has the same value as "D5B8".
    #[test]
    fn short_service_is_a_16_bit_uuid() {
        const BASE: u128 = 0x00000000_0000_1000_8000_00805F9B34FB;
        assert_eq!(uuids::SHORT_SERVICE & !(0xFFFF << 96), BASE);
        assert_eq!(uuids::SHORT_SERVICE >> 96, 0xD5B8);
    }
}
