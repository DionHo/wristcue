//! Settings and the list of paired watches, as JSON in the user's config folder. The
//! pairing keys are not in here; they live in the system's credential store (keystore.rs).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use wristcue_input::KeyScheme;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchEntry {
    /// Watch id as hex.
    pub id: String,
    pub name: String,
    /// Unix seconds.
    pub paired_at: u64,
    pub last_seen: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Keys {
    #[default]
    PageKeys,
    Arrows,
}

impl From<Keys> for KeyScheme {
    fn from(keys: Keys) -> Self {
        match keys {
            Keys::PageKeys => KeyScheme::PageKeys,
            Keys::Arrows => KeyScheme::Arrows,
        }
    }
}

/// Every field has a default, so a config from an older version still loads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Random, made on first start; the watch recognises this PC by it.
    pub pc_id: String,
    /// The name the watch shows.
    pub pc_name: String,
    pub keys: Keys,
    /// 1–10, 5 = as the watch sends it.
    pub mouse_speed: u8,
    pub autostart: bool,
    pub tray_on_close: bool,
    /// Writes `slidecue-debug.log` next to this file and asks watches for their lines.
    pub debug_log: bool,
    /// Spreads pointer moves evenly over the time between radio exchanges (`smooth.rs`).
    pub smooth_pointer: bool,
    /// Wayland: restore token of the RemoteDesktop portal.
    pub portal_token: Option<String>,
    pub watches: Vec<WatchEntry>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pc_id: String::new(),
            pc_name: default_name(),
            keys: Keys::PageKeys,
            mouse_speed: 5,
            autostart: false,
            tray_on_close: true,
            debug_log: false,
            smooth_pointer: true,
            portal_token: None,
            watches: Vec::new(),
        }
    }
}

fn default_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "PC".to_owned());
    wristcue_proto::clip_name(&name).to_owned()
}

/// %APPDATA%\Slidecue on Windows, $XDG_CONFIG_HOME/slidecue (~/.config/slidecue) elsewhere.
pub fn folder() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Slidecue");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("slidecue");
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    PathBuf::from(home).join(".config").join("slidecue")
}

impl Config {
    pub fn load() -> Self {
        let path = folder().join("config.json");
        let mut config: Config = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        if config.pc_id.len() != 16 {
            config.pc_id = wristcue_proto::crypto::random::<8>().iter().map(|b| format!("{b:02x}")).collect();
            config.save();
        }
        config.mouse_speed = config.mouse_speed.clamp(1, 10);
        config
    }

    pub fn save(&self) {
        let dir = folder();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string_pretty(self) {
            // Write and rename, so a crash never leaves half a file behind.
            let tmp = dir.join("config.json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, dir.join("config.json"));
            }
        }
    }

    pub fn pc_id_bytes(&self) -> [u8; 8] {
        hex_bytes(&self.pc_id).unwrap_or_default()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let bytes = [0xf1, 0x02, 0xab, 0x00, 0xff, 0x10, 0x20, 0x30];
        assert_eq!(hex_bytes::<8>(&hex(&bytes)), Some(bytes));
        assert_eq!(hex_bytes::<8>("zz"), None);
    }

    #[test]
    fn old_config_loads_with_defaults() {
        let config: Config = serde_json::from_str(r#"{"pc_name":"X"}"#).unwrap();
        assert_eq!(config.pc_name, "X");
        assert_eq!(config.mouse_speed, 5);
        assert!(config.tray_on_close);
    }
}
