//! Frame layouts. Every frame starts with the version byte and a type byte; integers are
//! little-endian. Tagged frames (command, ready, result) stay as raw bytes here because
//! their tag is checked by the session, which owns the keys.

use std::fmt;

use crate::{Nonce, PcId, Sid, WatchId, MAX_NAME, VERSION};

pub mod kind {
    pub const PAIR_HELLO: u8 = 0x01;
    pub const PAIR_COMMIT: u8 = 0x02;
    pub const PAIR_KEY: u8 = 0x03;
    pub const PAIR_REVEAL: u8 = 0x04;
    pub const PAIR_DONE: u8 = 0x05;
    pub const PAIR_CONFIRM: u8 = 0x06;
    pub const PAIR_FAIL: u8 = 0x07;
    pub const PAIR_RETRY: u8 = 0x08;
    pub const HELLO: u8 = 0x10;
    pub const CHALLENGE: u8 = 0x11;
    pub const AUTH: u8 = 0x12;
    pub const UNKNOWN: u8 = 0x13;
    pub const READY: u8 = 0x14;
    pub const COMMAND: u8 = 0x20;
    pub const RESULT: u8 = 0x21;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    Empty,
    Version(u8),
    Kind(u8),
    Length,
    Name,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Empty => write!(f, "empty frame"),
            FrameError::Version(v) => write!(f, "unsupported protocol version {v}"),
            FrameError::Kind(k) => write!(f, "unexpected frame type {k:#04x}"),
            FrameError::Length => write!(f, "frame has the wrong length"),
            FrameError::Name => write!(f, "name field is too long"),
        }
    }
}

impl std::error::Error for FrameError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left = 0,
    Right = 1,
}

/// Click is the usual case; down and up let the watch drag ("tap, then hold and move").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    Click = 0,
    Down = 1,
    Up = 2,
}

/// Keys of the watch's arrow-key mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
    Enter = 4,
    Backspace = 5,
}

impl KeyCode {
    pub fn from_byte(b: u8) -> Option<KeyCode> {
        Some(match b {
            0 => KeyCode::Up,
            1 => KeyCode::Down,
            2 => KeyCode::Left,
            3 => KeyCode::Right,
            4 => KeyCode::Enter,
            5 => KeyCode::Backspace,
            _ => return None,
        })
    }
}

/// Longest diagnostics line the watch may send, in bytes of UTF-8.
pub const MAX_LOG: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Next,
    Previous,
    /// One key of the arrow-key mode, pressed and released.
    Key(KeyCode),
    /// Relative pointer movement in points; the PC applies speed and acceleration.
    MouseMove { dx: i16, dy: i16 },
    MouseButton { button: Button, action: ButtonAction },
    /// Wheel steps, positive scrolls up (away from the user).
    Scroll { steps: i8 },
    Ping,
    Bye,
    /// Diagnostics lines from the watch for the PC's debug log; only sent when the PC asks
    /// for them (info flag). Never answered.
    Log(String),
    /// A command this version does not know; answered with `Status::Unsupported`.
    Unsupported(u8),
}

pub mod command {
    pub const NEXT: u8 = 0x01;
    pub const PREVIOUS: u8 = 0x02;
    pub const KEY: u8 = 0x03;
    pub const MOUSE_MOVE: u8 = 0x10;
    pub const MOUSE_BUTTON: u8 = 0x11;
    pub const SCROLL: u8 = 0x12;
    pub const PING: u8 = 0x30;
    pub const BYE: u8 = 0x31;
    pub const LOG: u8 = 0x32;
}

impl Command {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Command::Next => out.push(command::NEXT),
            Command::Previous => out.push(command::PREVIOUS),
            Command::Key(key) => out.extend_from_slice(&[command::KEY, *key as u8]),
            &Command::MouseMove { dx, dy } => {
                out.push(command::MOUSE_MOVE);
                out.extend_from_slice(&dx.to_le_bytes());
                out.extend_from_slice(&dy.to_le_bytes());
            }
            &Command::MouseButton { button, action } => out.extend_from_slice(&[command::MOUSE_BUTTON, button as u8, action as u8]),
            &Command::Scroll { steps } => out.extend_from_slice(&[command::SCROLL, steps as u8]),
            Command::Ping => out.push(command::PING),
            Command::Bye => out.push(command::BYE),
            Command::Log(text) => {
                out.push(command::LOG);
                out.extend_from_slice(clip(text, MAX_LOG).as_bytes());
            }
            &Command::Unsupported(code) => out.push(code),
        }
    }

    /// Decodes a command id with its arguments; `None` if the arguments don't fit.
    pub fn decode(bytes: &[u8]) -> Option<Command> {
        let (&code, args) = bytes.split_first()?;
        let command = match (code, args) {
            (command::NEXT, []) => Command::Next,
            (command::PREVIOUS, []) => Command::Previous,
            (command::KEY, [key]) => Command::Key(KeyCode::from_byte(*key)?),
            (command::MOUSE_MOVE, [a, b, c, d]) => Command::MouseMove { dx: i16::from_le_bytes([*a, *b]), dy: i16::from_le_bytes([*c, *d]) },
            (command::MOUSE_BUTTON, [button, action]) => Command::MouseButton {
                button: match button {
                    0 => Button::Left,
                    1 => Button::Right,
                    _ => return None,
                },
                action: match action {
                    0 => ButtonAction::Click,
                    1 => ButtonAction::Down,
                    2 => ButtonAction::Up,
                    _ => return None,
                },
            },
            (command::SCROLL, [steps]) => Command::Scroll { steps: *steps as i8 },
            (command::PING, []) => Command::Ping,
            (command::BYE, []) => Command::Bye,
            (command::LOG, text) if !text.is_empty() && text.len() <= MAX_LOG => Command::Log(String::from_utf8_lossy(text).into_owned()),
            (
                command::NEXT
                | command::PREVIOUS
                | command::KEY
                | command::MOUSE_MOVE
                | command::MOUSE_BUTTON
                | command::SCROLL
                | command::PING
                | command::BYE
                | command::LOG,
                _,
            ) => return None,
            (other, _) => Command::Unsupported(other),
        };
        Some(command)
    }
}

/// What happened to a command on the PC; the watch shows anything but `Ok` as a hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok = 0,
    /// Windows UIPI: the foreground window runs elevated and ignores injected input.
    Blocked = 1,
    /// Wayland: the RemoteDesktop portal permission is missing.
    PermissionMissing = 2,
    /// No way to inject input in this session at all.
    InputUnavailable = 3,
    Unsupported = 4,
    Failed = 5,
}

impl Status {
    pub fn from_byte(b: u8) -> Status {
        match b {
            0 => Status::Ok,
            1 => Status::Blocked,
            2 => Status::PermissionMissing,
            3 => Status::InputUnavailable,
            4 => Status::Unsupported,
            _ => Status::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    WrongCode = 1,
    Timeout = 2,
    Cancelled = 3,
    NotOpen = 4,
    Busy = 5,
    ProtocolError = 6,
}

impl FailReason {
    pub fn from_byte(b: u8) -> FailReason {
        match b {
            1 => FailReason::WrongCode,
            2 => FailReason::Timeout,
            3 => FailReason::Cancelled,
            4 => FailReason::NotOpen,
            5 => FailReason::Busy,
            _ => FailReason::ProtocolError,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchFrame {
    PairHello { sid: Sid, watch_id: WatchId, max_payload: u16, name: String },
    PairKey { sid: Sid, public: [u8; 32], nonce: Nonce },
    PairDone { sid: Sid, mac: [u8; 32] },
    Hello { sid: Sid, watch_id: WatchId, max_payload: u16, nonce: Nonce },
    Auth { sid: Sid, mac: [u8; 32] },
    /// Tagged: counter, command and tag, checked by `PcSession::open_command`.
    Command(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PcFrame {
    PairCommit { sid: Sid, commit: [u8; 32] },
    PairReveal { sid: Sid, public: [u8; 32], nonce: Nonce },
    PairConfirm { sid: Sid, pc_id: PcId, name: String, mac: [u8; 32] },
    PairFail { sid: Sid, reason: FailReason },
    PairRetry { sid: Sid, attempts_left: u8 },
    Challenge { sid: Sid, nonce: Nonce, mac: [u8; 32] },
    Unknown { sid: Sid },
    /// Tagged, checked by the watch's session.
    Ready(Vec<u8>),
    /// Tagged, checked by the watch's session.
    Result(Vec<u8>),
}

fn header(kind: u8) -> Vec<u8> {
    vec![VERSION, kind]
}

/// Cuts `text` to at most `max` bytes without splitting a character.
fn clip(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn push_name(out: &mut Vec<u8>, name: &str) {
    let name = crate::clip_name(name);
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
}

/// A cursor over a frame body that fails cleanly on short input.
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FrameError> {
        if self.rest.len() < n {
            return Err(FrameError::Length);
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, FrameError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn name(&mut self) -> Result<String, FrameError> {
        let len = self.u8()? as usize;
        if len > MAX_NAME {
            return Err(FrameError::Name);
        }
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    fn end(self) -> Result<(), FrameError> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(FrameError::Length)
        }
    }
}

fn split_header(bytes: &[u8]) -> Result<(u8, Reader<'_>), FrameError> {
    match bytes {
        [] | [_] => Err(FrameError::Empty),
        [version, kind, rest @ ..] => {
            if *version != VERSION {
                return Err(FrameError::Version(*version));
            }
            Ok((*kind, Reader { rest }))
        }
    }
}

impl WatchFrame {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            WatchFrame::PairHello { sid, watch_id, max_payload, name } => {
                let mut out = header(kind::PAIR_HELLO);
                out.extend_from_slice(sid);
                out.extend_from_slice(watch_id);
                out.extend_from_slice(&max_payload.to_le_bytes());
                push_name(&mut out, name);
                out
            }
            WatchFrame::PairKey { sid, public, nonce } => [&header(kind::PAIR_KEY)[..], sid, public, nonce].concat(),
            WatchFrame::PairDone { sid, mac } => [&header(kind::PAIR_DONE)[..], sid, mac].concat(),
            WatchFrame::Hello { sid, watch_id, max_payload, nonce } => {
                [&header(kind::HELLO)[..], sid, watch_id, &max_payload.to_le_bytes(), nonce].concat()
            }
            WatchFrame::Auth { sid, mac } => [&header(kind::AUTH)[..], sid, mac].concat(),
            WatchFrame::Command(raw) => raw.clone(),
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<WatchFrame, FrameError> {
        let (kind, mut r) = split_header(bytes)?;
        let frame = match kind {
            kind::PAIR_HELLO => WatchFrame::PairHello { sid: r.array()?, watch_id: r.array()?, max_payload: r.u16()?, name: r.name()? },
            kind::PAIR_KEY => WatchFrame::PairKey { sid: r.array()?, public: r.array()?, nonce: r.array()? },
            kind::PAIR_DONE => WatchFrame::PairDone { sid: r.array()?, mac: r.array()? },
            kind::HELLO => WatchFrame::Hello { sid: r.array()?, watch_id: r.array()?, max_payload: r.u16()?, nonce: r.array()? },
            kind::AUTH => WatchFrame::Auth { sid: r.array()?, mac: r.array()? },
            kind::COMMAND => {
                // counter (4) + command (1+) + tag (16)
                if bytes.len() < 2 + 4 + 1 + crate::crypto::TAG_LEN {
                    return Err(FrameError::Length);
                }
                return Ok(WatchFrame::Command(bytes.to_vec()));
            }
            other => return Err(FrameError::Kind(other)),
        };
        r.end()?;
        Ok(frame)
    }
}

impl PcFrame {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            PcFrame::PairCommit { sid, commit } => [&header(kind::PAIR_COMMIT)[..], sid, commit].concat(),
            PcFrame::PairReveal { sid, public, nonce } => [&header(kind::PAIR_REVEAL)[..], sid, public, nonce].concat(),
            PcFrame::PairConfirm { sid, pc_id, name, mac } => {
                let mut out = header(kind::PAIR_CONFIRM);
                out.extend_from_slice(sid);
                out.extend_from_slice(pc_id);
                push_name(&mut out, name);
                out.extend_from_slice(mac);
                out
            }
            PcFrame::PairFail { sid, reason } => [&header(kind::PAIR_FAIL)[..], sid, &[*reason as u8]].concat(),
            PcFrame::PairRetry { sid, attempts_left } => [&header(kind::PAIR_RETRY)[..], sid, &[*attempts_left]].concat(),
            PcFrame::Challenge { sid, nonce, mac } => [&header(kind::CHALLENGE)[..], sid, nonce, mac].concat(),
            PcFrame::Unknown { sid } => [&header(kind::UNKNOWN)[..], sid].concat(),
            PcFrame::Ready(raw) | PcFrame::Result(raw) => raw.clone(),
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<PcFrame, FrameError> {
        let (kind, mut r) = split_header(bytes)?;
        let frame = match kind {
            kind::PAIR_COMMIT => PcFrame::PairCommit { sid: r.array()?, commit: r.array()? },
            kind::PAIR_REVEAL => PcFrame::PairReveal { sid: r.array()?, public: r.array()?, nonce: r.array()? },
            kind::PAIR_CONFIRM => PcFrame::PairConfirm { sid: r.array()?, pc_id: r.array()?, name: r.name()?, mac: r.array()? },
            kind::PAIR_FAIL => PcFrame::PairFail { sid: r.array()?, reason: FailReason::from_byte(r.u8()?) },
            kind::PAIR_RETRY => PcFrame::PairRetry { sid: r.array()?, attempts_left: r.u8()? },
            kind::CHALLENGE => PcFrame::Challenge { sid: r.array()?, nonce: r.array()?, mac: r.array()? },
            kind::UNKNOWN => PcFrame::Unknown { sid: r.array()? },
            kind::READY => {
                if bytes.len() != 2 + 4 + crate::crypto::TAG_LEN {
                    return Err(FrameError::Length);
                }
                return Ok(PcFrame::Ready(bytes.to_vec()));
            }
            kind::RESULT => {
                if bytes.len() != 2 + 4 + 4 + 1 + crate::crypto::TAG_LEN {
                    return Err(FrameError::Length);
                }
                return Ok(PcFrame::Result(bytes.to_vec()));
            }
            other => return Err(FrameError::Kind(other)),
        };
        r.end()?;
        Ok(frame)
    }

    /// The session tag of any PC frame, for a watch that shares the PC with others.
    pub fn sid(&self) -> Sid {
        match self {
            PcFrame::PairCommit { sid, .. }
            | PcFrame::PairReveal { sid, .. }
            | PcFrame::PairConfirm { sid, .. }
            | PcFrame::PairFail { sid, .. }
            | PcFrame::PairRetry { sid, .. }
            | PcFrame::Challenge { sid, .. }
            | PcFrame::Unknown { sid } => *sid,
            PcFrame::Ready(raw) | PcFrame::Result(raw) => raw[2..6].try_into().unwrap(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_round_trip() {
        for key in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right, KeyCode::Enter, KeyCode::Backspace] {
            let mut out = Vec::new();
            Command::Key(key).encode(&mut out);
            assert_eq!(Command::decode(&out), Some(Command::Key(key)));
        }
        assert_eq!(Command::decode(&[command::KEY, 6]), None);
        assert_eq!(Command::decode(&[command::KEY]), None);
    }

    #[test]
    fn log_lines_are_bounded() {
        assert_eq!(Command::decode(&[command::LOG]), None, "empty");
        let mut long = vec![command::LOG];
        long.extend(std::iter::repeat_n(b'x', MAX_LOG + 1));
        assert_eq!(Command::decode(&long), None, "too long");

        // Encoding clips at a character boundary instead of producing a refused frame.
        let text = "ü".repeat(MAX_LOG);
        let mut out = Vec::new();
        Command::Log(text).encode(&mut out);
        assert_eq!(out.len(), 1 + MAX_LOG);
        assert!(matches!(Command::decode(&out), Some(Command::Log(t)) if t.chars().all(|c| c == 'ü')));
    }
}
