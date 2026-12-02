//! Windows: `SendInput`. Works for normal processes without any rights; fails silently
//! (UIPI) when the foreground window runs at a higher integrity level, which is checked
//! before every key or click so the watch can say so.

use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE, POINT};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_BACK, VK_DOWN, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::{button_steps, normalise, Backend, ButtonAction, InputError, Injector, Key, MouseButton, PointerResyncs, PointerTrack};

const WHEEL_DELTA: i32 = 120;

pub(crate) struct SendInputInjector {
    /// An elevated Slidecue reaches elevated windows too; then no check is needed.
    self_elevated: bool,
    pointer: PointerTrack,
}

impl SendInputInjector {
    pub(crate) fn new() -> Self {
        let self_elevated = unsafe { is_elevated(GetCurrentProcess()) }.unwrap_or(false);
        Self { self_elevated, pointer: PointerTrack::default() }
    }

    fn check_target(&self) -> Result<(), InputError> {
        if self.self_elevated {
            return Ok(());
        }
        unsafe {
            let window = GetForegroundWindow();
            if window.0.is_null() {
                return Ok(());
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 {
                return Ok(());
            }
            // Querying an elevated process from a normal one works for processes of the
            // same user. Access denied means another account or a protected process,
            // which UIPI blocks as well.
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return Err(InputError::TargetElevated);
            };
            let elevated = is_elevated(process);
            let _ = CloseHandle(process);
            match elevated {
                Some(true) => Err(InputError::TargetElevated),
                _ => Ok(()),
            }
        }
    }

    fn send(&self, inputs: &[INPUT]) -> Result<(), InputError> {
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(InputError::Failed(format!("SendInput accepted {sent} of {} events", inputs.len())))
        }
    }
}

unsafe fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0u32;
    let result = GetTokenInformation(
        token,
        TokenElevation,
        Some(&mut elevation as *mut _ as *mut core::ffi::c_void),
        size_of::<TOKEN_ELEVATION>() as u32,
        &mut length,
    );
    let _ = CloseHandle(token);
    result.ok()?;
    Some(elevation.TokenIsElevated != 0)
}

fn key_input(vk: VIRTUAL_KEY, extended: bool, up: bool) -> INPUT {
    // Scan codes rather than virtual keys: some apps (and remote sessions) only look at
    // scan codes. Page Up/Down and the arrows are "extended" keys; without the flag they
    // would arrive as the numeric keypad's 9/3/4/6. Enter and Backspace are not: extended
    // Enter is the keypad's Enter.
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

impl Injector for SendInputInjector {
    fn key(&mut self, key: Key) -> Result<(), InputError> {
        self.check_target()?;
        let (vk, extended) = match key {
            Key::PageDown => (VK_NEXT, true),
            Key::PageUp => (VK_PRIOR, true),
            Key::Right => (VK_RIGHT, true),
            Key::Left => (VK_LEFT, true),
            Key::Up => (VK_UP, true),
            Key::Down => (VK_DOWN, true),
            Key::Enter => (VK_RETURN, false),
            Key::Backspace => (VK_BACK, false),
        };
        self.send(&[key_input(vk, extended, false), key_input(vk, extended, true)])
    }

    fn pointer_move(&mut self, dx: i32, dy: i32) -> Result<(), InputError> {
        // Absolute: Windows applies the pointer speed and "Enhance pointer precision" to
        // relative moves, which would come on top of the watch's acceleration curve.
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor) }.map_err(|e| InputError::Failed(format!("pointer position: {}", e.message())))?;
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            )
        };
        let (x, y) = self.pointer.step((cursor.x, cursor.y), dx, dy, (left, top, left + width - 1, top + height - 1));
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        self.send(&[mouse_input(normalise(x - left, width), normalise(y - top, height), 0, flags)])
    }

    fn button(&mut self, button: MouseButton, action: ButtonAction) -> Result<(), InputError> {
        if action != ButtonAction::Up {
            self.check_target()?;
        }
        let (down, up) = match button {
            MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        };
        let inputs: Vec<INPUT> = button_steps(action).iter().map(|&press| mouse_input(0, 0, 0, if press { down } else { up })).collect();
        self.send(&inputs)
    }

    fn scroll(&mut self, steps: i32) -> Result<(), InputError> {
        self.check_target()?;
        // Positive wheel data scrolls away from the user (up), as in our protocol.
        self.send(&[mouse_input(0, 0, steps * WHEEL_DELTA, MOUSEEVENTF_WHEEL)])
    }

    fn backend(&self) -> Backend {
        Backend::SendInput
    }

    fn take_resyncs(&mut self) -> PointerResyncs {
        self.pointer.take_resyncs()
    }
}
