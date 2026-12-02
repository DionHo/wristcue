//! X11: the XTest extension. Needs no privileges; reaches every X11 client (and, on a
//! Wayland session, only XWayland clients, which is why Wayland uses the portal).

use std::collections::HashMap;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    ConnectionExt as _, Window, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

use crate::{button_steps, Backend, ButtonAction, InputError, Injector, Key, MouseButton, PointerResyncs, PointerTrack};

// Keysyms from X11/keysymdef.h.
const XK_PRIOR: u32 = 0xff55;
const XK_NEXT: u32 = 0xff56;
const XK_LEFT: u32 = 0xff51;
const XK_RIGHT: u32 = 0xff53;
const XK_UP: u32 = 0xff52;
const XK_DOWN: u32 = 0xff54;
const XK_RETURN: u32 = 0xff0d;
const XK_BACKSPACE: u32 = 0xff08;

pub(crate) struct XTestInjector {
    conn: RustConnection,
    root: Window,
    /// Root window size in pixels.
    size: (i32, i32),
    keycodes: HashMap<u32, u8>,
    pointer: PointerTrack,
}

impl XTestInjector {
    pub(crate) fn open() -> Result<Self, InputError> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| InputError::Unavailable(format!("X11 display: {e}")))?;
        conn.extension_information(x11rb::protocol::xtest::X11_EXTENSION_NAME)
            .map_err(failed)?
            .ok_or_else(|| InputError::Unavailable("the X server has no XTest extension".into()))?;
        let root = conn.setup().roots[screen].root;
        let size = (i32::from(conn.setup().roots[screen].width_in_pixels), i32::from(conn.setup().roots[screen].height_in_pixels));
        let min = conn.setup().min_keycode;
        let max = conn.setup().max_keycode;
        let mapping = conn.get_keyboard_mapping(min, max - min + 1).map_err(failed)?.reply().map_err(failed)?;
        let per = mapping.keysyms_per_keycode.max(1) as usize;
        let mut keycodes = HashMap::new();
        for (i, syms) in mapping.keysyms.chunks(per).enumerate() {
            for &sym in syms {
                if [XK_PRIOR, XK_NEXT, XK_LEFT, XK_RIGHT, XK_UP, XK_DOWN, XK_RETURN, XK_BACKSPACE].contains(&sym) {
                    keycodes.entry(sym).or_insert(min + i as u8);
                }
            }
        }
        Ok(Self { conn, root, size, keycodes, pointer: PointerTrack::default() })
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), InputError> {
        self.conn.xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, x11rb::NONE as u8).map_err(failed)?;
        Ok(())
    }

    fn flush(&self) -> Result<(), InputError> {
        self.conn.flush().map_err(failed)
    }
}

fn failed(e: impl std::fmt::Display) -> InputError {
    InputError::Failed(format!("X11: {e}"))
}

impl Injector for XTestInjector {
    fn key(&mut self, key: Key) -> Result<(), InputError> {
        let sym = match key {
            Key::PageDown => XK_NEXT,
            Key::PageUp => XK_PRIOR,
            Key::Right => XK_RIGHT,
            Key::Left => XK_LEFT,
            Key::Up => XK_UP,
            Key::Down => XK_DOWN,
            Key::Enter => XK_RETURN,
            Key::Backspace => XK_BACKSPACE,
        };
        let code = *self.keycodes.get(&sym).ok_or_else(|| InputError::Failed("the keyboard layout has no such key".into()))?;
        self.fake(KEY_PRESS_EVENT, code, 0, 0)?;
        self.fake(KEY_RELEASE_EVENT, code, 0, 0)?;
        self.flush()
    }

    fn pointer_move(&mut self, dx: i32, dy: i32) -> Result<(), InputError> {
        // Absolute (detail 0): relative XTest motion goes through the X server's pointer
        // acceleration, which would come on top of the watch's own curve.
        let here = self.conn.query_pointer(self.root).map_err(failed)?.reply().map_err(failed)?;
        let current = (i32::from(here.root_x), i32::from(here.root_y));
        let (x, y) = self.pointer.step(current, dx, dy, (0, 0, self.size.0 - 1, self.size.1 - 1));
        self.fake(MOTION_NOTIFY_EVENT, 0, x as i16, y as i16)?;
        self.flush()
    }

    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Result<(), InputError> {
        let detail = match button {
            MouseButton::Left => 1,
            MouseButton::Right => 3,
        };
        for &press in button_steps(action) {
            self.fake(if press { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT }, detail, 0, 0)?;
        }
        self.flush()
    }

    fn scroll(&mut self, steps: i32) -> Result<(), InputError> {
        // Buttons 4 and 5 are the wheel's up and down.
        let detail = if steps > 0 { 4 } else { 5 };
        for _ in 0..steps.unsigned_abs().min(20) {
            self.fake(BUTTON_PRESS_EVENT, detail, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, detail, 0, 0)?;
        }
        self.flush()
    }

    fn backend(&self) -> Backend {
        Backend::X11
    }

    fn take_resyncs(&mut self) -> PointerResyncs {
        self.pointer.take_resyncs()
    }
}
