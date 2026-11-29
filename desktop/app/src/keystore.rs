//! Pairing keys in the user's credential store: Windows Credential Manager, the Secret
//! Service (GNOME Keyring) on Linux. Both work without admin rights and keep the keys out
//! of the config file. Where no Secret Service is running, the keys go into a file that
//! only the user can read, and the UI says so.

use std::collections::BTreeMap;
use std::path::PathBuf;

const SERVICE: &str = "io.github.dionho.wristcue";

pub struct KeyStore {
    /// `None` while the system store works; otherwise the fallback file.
    fallback: Option<PathBuf>,
}

impl KeyStore {
    pub fn open() -> Self {
        // Probe once: a store that can't even be asked means no Secret Service.
        let probe = keyring::Entry::new(SERVICE, "probe").and_then(|e| match e.get_password() {
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e),
        });
        match probe {
            Ok(()) => Self { fallback: None },
            Err(_) => Self { fallback: Some(crate::config::folder().join("keys.json")) },
        }
    }

    /// True when keys are kept in the fallback file.
    pub fn uses_file(&self) -> bool {
        self.fallback.is_some()
    }

    pub fn get(&self, watch_id: &str) -> Option<[u8; 32]> {
        let hex = match &self.fallback {
            None => keyring::Entry::new(SERVICE, watch_id).ok()?.get_password().ok()?,
            Some(path) => read_file(path).remove(watch_id)?,
        };
        crate::config::hex_bytes(&hex)
    }

    pub fn set(&self, watch_id: &str, key: &[u8; 32]) -> Result<(), String> {
        let hex = crate::config::hex(key);
        match &self.fallback {
            None => keyring::Entry::new(SERVICE, watch_id).and_then(|e| e.set_password(&hex)).map_err(|e| e.to_string()),
            Some(path) => {
                let mut keys = read_file(path);
                keys.insert(watch_id.to_owned(), hex);
                write_file(path, &keys)
            }
        }
    }

    pub fn remove(&self, watch_id: &str) {
        match &self.fallback {
            None => {
                if let Ok(entry) = keyring::Entry::new(SERVICE, watch_id) {
                    let _ = entry.delete_credential();
                }
            }
            Some(path) => {
                let mut keys = read_file(path);
                keys.remove(watch_id);
                let _ = write_file(path, &keys);
            }
        }
    }
}

fn read_file(path: &PathBuf) -> BTreeMap<String, String> {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_file(path: &PathBuf, keys: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(keys).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
