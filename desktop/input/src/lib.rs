//! Key presses and pointer input for the foreground application, without admin rights.
//!
//! - Windows: `SendInput` with scan codes. Windows silently drops injected input aimed at
//!   a window that runs elevated (UIPI); the backend checks the foreground process first
//!   and reports `TargetElevated` instead of pretending it worked.
//! - Linux/Wayland: the XDG RemoteDesktop portal (GNOME 45+, KDE 6.1+ keep the permission
//!   with a restore token, so the user is asked once).
//! - Linux/X11: XTest.
//!
//! uinput is not an option: it needs root or a udev rule.

use std::fmt;

#[cfg(target_os = "linux")]
mod portal;
#[cfg(windows)]
mod sendinput;
#[cfg(target_os = "linux")]
mod x11;

/// The keys a presentation remote sends. Presenter clickers send Page Down / Page Up,
/// which PowerPoint, LibreOffice Impress and PDF viewers all understand; the arrows are
/// the alternative for apps that don't (some web slide tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    PageDown,
    PageUp,
    Right,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyScheme {
    #[default]
    PageKeys,
    Arrows,
}

impl KeyScheme {
    pub fn next(self) -> Key {
        match self {
            KeyScheme::PageKeys => Key::PageDown,
            KeyScheme::Arrows => Key::Right,
        }
    }

    pub fn previous(self) -> Key {
        match self {
            KeyScheme::PageKeys => Key::PageUp,
            KeyScheme::Arrows => Key::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    Click,
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    /// Windows: the foreground window belongs to an elevated process; injected input
    /// would be dropped without an error.
    TargetElevated,
    /// Wayland: the user declined the remote desktop permission, or it was revoked.
    PermissionMissing,
    /// No way to inject input in this session (no display, or a Wayland compositor
    /// without the RemoteDesktop portal).
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputError::TargetElevated => write!(f, "the target window runs as administrator; key presses are blocked"),
            InputError::PermissionMissing => write!(f, "the permission to send input is missing"),
            InputError::Unavailable(detail) => write!(f, "input cannot be sent in this session: {detail}"),
            InputError::Failed(detail) => write!(f, "sending input failed: {detail}"),
        }
    }
}

impl std::error::Error for InputError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    SendInput,
    X11,
    WaylandPortal,
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Backend::SendInput => "SendInput",
            Backend::X11 => "X11 (XTest)",
            Backend::WaylandPortal => "Wayland (RemoteDesktop portal)",
        })
    }
}

pub trait Injector: Send {
    fn key(&mut self, key: Key) -> Result<(), InputError>;
    /// Relative pointer movement in device units.
    fn pointer_move(&mut self, dx: i32, dy: i32) -> Result<(), InputError>;
    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Result<(), InputError>;
    /// Wheel steps; positive scrolls up (away from the user).
    fn scroll(&mut self, steps: i32) -> Result<(), InputError>;
    fn backend(&self) -> Backend;
}

#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    /// Wayland: the restore token from the last start, so the portal doesn't ask again.
    pub portal_token: Option<String>,
}

pub struct Opened {
    pub injector: Box<dyn Injector>,
    /// Wayland: the new restore token to store (each token works once).
    pub portal_token: Option<String>,
}

/// Opens the backend for this session. On Wayland this may show the portal's permission
/// dialog and blocks until the user answers.
#[allow(unused_variables)]
pub fn open(options: OpenOptions) -> Result<Opened, InputError> {
    #[cfg(windows)]
    {
        Ok(Opened { injector: Box::new(sendinput::SendInputInjector::new()), portal_token: None })
    }
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var("XDG_SESSION_TYPE").map(|t| t == "wayland").unwrap_or(false)
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        if wayland {
            let (injector, token) = portal::PortalInjector::open(options.portal_token)?;
            return Ok(Opened { injector: Box::new(injector), portal_token: token });
        }
        if std::env::var_os("DISPLAY").is_some() {
            return Ok(Opened { injector: Box::new(x11::XTestInjector::open()?), portal_token: None });
        }
        Err(InputError::Unavailable("neither a Wayland nor an X11 display was found".into()))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(InputError::Unavailable("this platform has no input backend yet".into()))
    }
}

/// Presses and releases a key, or clicks: the common sequences, for the backends.
pub(crate) fn button_steps(action: ButtonAction) -> &'static [bool] {
    match action {
        ButtonAction::Click => &[true, false],
        ButtonAction::Down => &[true],
        ButtonAction::Up => &[false],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes() {
        assert_eq!(KeyScheme::PageKeys.next(), Key::PageDown);
        assert_eq!(KeyScheme::Arrows.previous(), Key::Left);
        assert_eq!(button_steps(ButtonAction::Click), &[true, false]);
    }
}
