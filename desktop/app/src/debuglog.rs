//! The debug log: what the Bluetooth link does, with milliseconds, in a text file next to
//! the settings, to find out why a link dropped. Off unless switched on in the window.
//! While it is on, the PC asks the watch for its own diagnostics lines (info flag,
//! `Command::Log`), which land in the same file, so one file shows both sides.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

/// Started afresh, the old file kept as `.old.log`, once it grows past this.
const MAX_SIZE: u64 = 4 * 1024 * 1024;

pub struct DebugLog {
    file: File,
    size: u64,
}

impl DebugLog {
    pub fn path() -> PathBuf {
        crate::config::folder().join("slidecue-debug.log")
    }

    pub fn open() -> Option<Self> {
        let path = Self::path();
        fs::create_dir_all(path.parent()?).ok()?;
        let file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut log = Self { file, size };
        log.write("pc", &format!("debug log on · Slidecue {} · {}", env!("CARGO_PKG_VERSION"), crate::system::os_version()));
        Some(log)
    }

    /// One line: local date and time with milliseconds, where it comes from, the text.
    pub fn write(&mut self, source: &str, text: &str) {
        if self.size > MAX_SIZE {
            self.rotate();
        }
        let line = format!("{} {source:<5} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), one_line(text));
        // Unbuffered on purpose: the line is on disk even if the program dies right after.
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.size += line.len() as u64;
        }
    }

    fn rotate(&mut self) {
        let path = Self::path();
        let _ = fs::rename(&path, path.with_extension("old.log"));
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
            self.file = file;
            self.size = 0;
        }
    }
}

/// Keeps an entry on one line, so text from the watch cannot pose as other entries.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn control_characters_become_spaces() {
        assert_eq!(one_line("a\nb\r\tc"), "a b  c");
        assert_eq!(one_line("Zeitüberschreitung"), "Zeitüberschreitung");
    }
}
