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

/// The keys the watch sends. Presenter clickers send Page Down / Page Up, which
/// PowerPoint, LibreOffice Impress and PDF viewers all understand; the arrows are the
/// alternative for apps that don't (some web slide tools). The watch's arrow-key mode adds
/// the other arrows, Enter and Backspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    PageDown,
    PageUp,
    Right,
    Left,
    Up,
    Down,
    Enter,
    Backspace,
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
    /// Pointer movement in pixels. Windows and X11 place the pointer absolutely, so the
    /// system's pointer acceleration does not come on top of the watch's own curve.
    fn pointer_move(&mut self, dx: i32, dy: i32) -> Result<(), InputError>;
    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Result<(), InputError>;
    /// Wheel steps; positive scrolls up (away from the user).
    fn scroll(&mut self, steps: i32) -> Result<(), InputError>;
    fn backend(&self) -> Backend;
    /// How often a pointer move did not start where the previous one ended, since the last
    /// call (for the debug log). Backends that move relatively never resync.
    fn take_resyncs(&mut self) -> PointerResyncs {
        PointerResyncs::default()
    }
}

/// Pointer moves that did not start where the previous one ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PointerResyncs {
    /// The system still reported the position from before our previous move: it had not
    /// carried that move out yet, so the new one started from there and the previous step
    /// was lost.
    pub stale: u32,
    /// The pointer was somewhere else: the real mouse moved, or something held it back.
    pub other: u32,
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

/// Follows the pointer for backends that place it absolutely. Going on from where our last
/// move put it, rather than from where the system reports it, keeps a pixel lost to rounding
/// from adding up; a bigger difference means the real mouse moved, and that position wins.
#[derive(Debug, Default)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) struct PointerTrack {
    last: Option<(i32, i32)>,
    /// Where the previous move started.
    before: Option<(i32, i32)>,
    resyncs: PointerResyncs,
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
impl PointerTrack {
    /// Where a move by (dx, dy) from `current` ends, kept inside `bounds`
    /// (left, top, right, bottom, inclusive).
    pub(crate) fn step(&mut self, current: (i32, i32), dx: i32, dy: i32, bounds: (i32, i32, i32, i32)) -> (i32, i32) {
        let near = |p: (i32, i32)| (p.0 - current.0).abs() <= 1 && (p.1 - current.1).abs() <= 1;
        let from = match self.last {
            Some(last) if near(last) => last,
            Some(_) => {
                if self.before.is_some_and(near) {
                    self.resyncs.stale += 1;
                } else {
                    self.resyncs.other += 1;
                }
                current
            }
            None => current,
        };
        let to = ((from.0 + dx).clamp(bounds.0, bounds.2), (from.1 + dy).clamp(bounds.1, bounds.3));
        self.before = Some(from);
        self.last = Some(to);
        to
    }

    pub(crate) fn take_resyncs(&mut self) -> PointerResyncs {
        std::mem::take(&mut self.resyncs)
    }
}

/// Windows: a pixel offset within `size` pixels to the 0..=65535 range of absolute input.
/// Rounded up, so that mapping back (offset × size / 65536, rounded down or to nearest)
/// lands on the same pixel.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn normalise(offset: i32, size: i32) -> i32 {
    let size = i64::from(size.max(1));
    ((i64::from(offset) * 65536 + size - 1) / size).clamp(0, 65535) as i32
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

    #[test]
    fn normalised_coordinates_map_back_to_the_same_pixel() {
        for size in [800, 1366, 1920, 2560, 3440, 3840, 5760] {
            for pixel in 0..size {
                let n = i64::from(normalise(pixel, size));
                let size = i64::from(size);
                assert_eq!(n * size / 65536, i64::from(pixel), "floor, {size}");
                assert_eq!((n * size + 32768) / 65536, i64::from(pixel), "nearest, {size}");
            }
        }
    }

    #[test]
    fn pointer_track_absorbs_rounding_but_follows_the_mouse() {
        let bounds = (0, 0, 1919, 1079);
        let mut track = PointerTrack::default();
        assert_eq!(track.step((100, 100), 5, 0, bounds), (105, 100));
        // The system put the pointer a pixel short: keep going from our own position.
        assert_eq!(track.step((104, 100), 5, 0, bounds), (110, 100));
        // The real mouse moved: start from there.
        assert_eq!(track.step((500, 300), 5, 0, bounds), (505, 300));
        assert_eq!(track.step((505, 300), 5000, -5000, bounds), (1919, 0));
        assert_eq!(track.take_resyncs(), PointerResyncs { stale: 0, other: 1 });
        // The system had not carried out the last move yet.
        assert_eq!(track.step((1919, 0), -10, 10, bounds), (1909, 10));
        assert_eq!(track.step((1919, 0), -10, 10, bounds), (1909, 10));
        assert_eq!(track.take_resyncs(), PointerResyncs { stale: 1, other: 0 });
        assert_eq!(track.take_resyncs(), PointerResyncs::default());
    }
}
