//! Small pieces that touch the operating system: one running instance, autostart, icons.

use std::path::PathBuf;

/// Pixels of the tray and window icons, made by tools/make_icons.py (raw RGBA keeps the
/// app free of an image decoder).
pub const TRAY_IDLE: &[u8] = include_bytes!("../assets/tray-idle.rgba");
pub const TRAY_CONNECTED: &[u8] = include_bytes!("../assets/tray-connected.rgba");
pub const TRAY_ERROR: &[u8] = include_bytes!("../assets/tray-error.rgba");
pub const WINDOW_ICON: &[u8] = include_bytes!("../assets/window-64.rgba");

/// The operating system and its version, for "Copy details".
pub fn os_version() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a GUI process would otherwise flash a console window.
        if let Ok(out) = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(0x0800_0000).output() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !text.is_empty() {
                return text;
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
            if let Some(line) = text.lines().find(|l| l.starts_with("PRETTY_NAME=")) {
                return line.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_owned();
            }
        }
    }
    std::env::consts::OS.to_owned()
}

/// The file to start at login: the AppImage itself when running from one (the binary
/// inside lives in a temporary mount), otherwise this executable.
fn launch_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())
}

fn auto_launch() -> Option<auto_launch::AutoLaunch> {
    let path = launch_path()?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("Slidecue")
        .set_app_path(&path.to_string_lossy())
        .set_args(&["--minimized"])
        .build()
        .ok()
}

/// Autostart without admin rights: HKCU\...\Run on Windows, ~/.config/autostart on Linux.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let launcher = auto_launch().ok_or("no path to start")?;
    let result = if enabled { launcher.enable() } else { launcher.disable() };
    result.map_err(|e| e.to_string())
}

pub fn autostart_enabled() -> bool {
    auto_launch().and_then(|l| l.is_enabled().ok()).unwrap_or(false)
}

/// Shows `file` in the file manager (selected on Windows; its folder elsewhere).
pub fn reveal(file: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(file);
        let _ = std::process::Command::new("explorer").raw_arg(arg).spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(folder) = file.parent() {
            let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
        }
    }
}

/// Guards against a second copy fighting over the Bluetooth service. Hold the returned
/// value for the life of the process.
pub enum Instance {
    First(InstanceGuard),
    /// Another copy runs; on Linux it was asked to show its window.
    Second,
}

pub struct InstanceGuard {
    #[cfg(target_os = "linux")]
    pub listener: Option<std::os::unix::net::UnixListener>,
    #[cfg(windows)]
    _mutex: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
pub fn single_instance() -> Instance {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    match unsafe { CreateMutexW(None, true, w!("Local\\SlidecueSingleInstance")) } {
        Ok(handle) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                Instance::Second
            } else {
                Instance::First(InstanceGuard { _mutex: handle })
            }
        }
        Err(_) => Instance::First(InstanceGuard { _mutex: Default::default() }),
    }
}

#[cfg(target_os = "linux")]
pub fn single_instance() -> Instance {
    use std::io::Write;
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
    // An abstract socket disappears with the process, so a crash leaves nothing behind.
    let name = format!("slidecue-{}", std::env::var("USER").unwrap_or_default());
    let Ok(addr) = SocketAddr::from_abstract_name(name.as_bytes()) else {
        return Instance::First(InstanceGuard { listener: None });
    };
    match UnixListener::bind_addr(&addr) {
        Ok(listener) => Instance::First(InstanceGuard { listener: Some(listener) }),
        Err(_) => {
            if let Ok(mut stream) = UnixStream::connect_addr(&addr) {
                let _ = stream.write_all(b"show\n");
            }
            Instance::Second
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn single_instance() -> Instance {
    Instance::First(InstanceGuard {})
}
