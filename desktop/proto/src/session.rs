//! The PC's half of an authenticated connection (docs/PROTOCOL.md, "Session").
//!
//! Hello → Challenge → Auth → Ready, then commands. Both sides prove they hold the pairing
//! key; the session keys are fresh because both nonces are, so a recorded command never
//! verifies in another session, and the strictly rising counter stops replays within one.

use crate::crypto::{self, SessionKeys};
use crate::frame::{kind, Command, PcFrame, Status};
use crate::{Nonce, PcId, Sid, WatchId, VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// A command before the watch authenticated, or an Auth after it did.
    NotReady,
    BadMac,
    BadTag,
    /// Counter not above the last accepted one.
    Replay,
    Malformed,
}

/// Commands may arrive a little out of order: pointer movement goes without response and can
/// overtake commands that wait for one on the watch, and Windows may hand writes over on
/// several threads. Each counter is therefore accepted once if it is at most this far below
/// the highest seen, and refused if older or seen before: the anti-replay window of IPsec
/// (RFC 4303, section 3.4.3).
pub const REPLAY_WINDOW: u32 = 64;

pub struct PcSession {
    pub sid: Sid,
    pub watch_id: WatchId,
    pub max_payload: u16,
    keys: SessionKeys,
    watch_nonce: Nonce,
    pc_nonce: Nonce,
    ready: bool,
    /// The highest counter accepted.
    last_counter: u32,
    /// Bit i set: counter `last_counter - i` was accepted (bit 0 is `last_counter`). Counter
    /// 0 is never valid, so it starts as seen.
    seen: u64,
}

impl PcSession {
    /// Answers a Hello from a paired watch with a challenge that also proves the PC's key.
    pub fn start(sid: Sid, watch_id: WatchId, max_payload: u16, watch_nonce: Nonce, key: &[u8; 32], pc_id: &PcId) -> (Self, PcFrame) {
        Self::start_with(sid, watch_id, max_payload, watch_nonce, key, pc_id, crypto::random())
    }

    /// Fixed nonce, for the test vectors only.
    pub fn start_with(sid: Sid, watch_id: WatchId, max_payload: u16, watch_nonce: Nonce, key: &[u8; 32], pc_id: &PcId, pc_nonce: Nonce) -> (Self, PcFrame) {
        let keys = crypto::session_keys(key, &watch_nonce, &pc_nonce, &watch_id, pc_id);
        let mac = crypto::auth_pc_mac(&keys.auth, &sid, &watch_nonce, &pc_nonce);
        let session = Self { sid, watch_id, max_payload, keys, watch_nonce, pc_nonce, ready: false, last_counter: 0, seen: 1 };
        (session, PcFrame::Challenge { sid, nonce: pc_nonce, mac })
    }

    /// The reply to a Hello from a watch this PC has no key for.
    pub fn unknown(sid: Sid) -> PcFrame {
        PcFrame::Unknown { sid }
    }

    pub fn on_auth(&mut self, sid: Sid, mac: [u8; 32]) -> Result<PcFrame, SessionError> {
        if self.ready || sid != self.sid {
            return Err(SessionError::NotReady);
        }
        let expected = crypto::auth_watch_mac(&self.keys.auth, &self.sid, &self.watch_nonce, &self.pc_nonce);
        if !crypto::ct_eq(&expected, &mac) {
            return Err(SessionError::BadMac);
        }
        self.ready = true;
        let mut body = vec![VERSION, kind::READY];
        body.extend_from_slice(&self.sid);
        Ok(PcFrame::Ready(crypto::seal(&self.keys.res, body)))
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Checks tag and counter of a command frame and decodes it.
    pub fn open_command(&mut self, raw: &[u8]) -> Result<(u32, Command), SessionError> {
        if !self.ready {
            return Err(SessionError::NotReady);
        }
        let body = crypto::open(&self.keys.cmd, raw).ok_or(SessionError::BadTag)?;
        if body.len() < 7 || body[0] != VERSION || body[1] != kind::COMMAND {
            return Err(SessionError::Malformed);
        }
        let counter = u32::from_le_bytes(body[2..6].try_into().unwrap());
        if counter <= self.last_counter {
            let behind = self.last_counter - counter;
            if behind >= REPLAY_WINDOW || self.seen & (1 << behind) != 0 {
                return Err(SessionError::Replay);
            }
        }
        let command = Command::decode(&body[6..]).ok_or(SessionError::Malformed)?;
        if counter > self.last_counter {
            let ahead = counter - self.last_counter;
            self.seen = if ahead >= 64 { 0 } else { self.seen << ahead };
            self.seen |= 1;
            self.last_counter = counter;
        } else {
            self.seen |= 1 << (self.last_counter - counter);
        }
        Ok((counter, command))
    }

    /// The highest counter accepted so far; a command below it arrived late.
    pub fn highest_counter(&self) -> u32 {
        self.last_counter
    }

    pub fn result(&self, counter: u32, status: Status) -> PcFrame {
        let mut body = vec![VERSION, kind::RESULT];
        body.extend_from_slice(&self.sid);
        body.extend_from_slice(&counter.to_le_bytes());
        body.push(status as u8);
        PcFrame::Result(crypto::seal(&self.keys.res, body))
    }
}
