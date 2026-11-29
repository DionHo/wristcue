//! The PC's half of pairing (docs/PROTOCOL.md, "Pairing").
//!
//! The PC commits to its fresh key before it sees the watch's, so whoever sits in the
//! middle cannot steer the six-digit code: the code on the watch and the code expected by
//! the PC match by chance only (1 in 10^6). Typing mistakes get three attempts against the
//! same code; they don't help an attacker, who doesn't type.

use crate::crypto::{self, KeyPair, PairingKeys};
use crate::frame::{FailReason, PcFrame};
use crate::{Nonce, PcId, Sid, WatchId};

pub const ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingError {
    /// A frame that does not belong in the current step, or for another session.
    Unexpected,
    /// The watch sent a low-order public key.
    WeakKey,
    BadMac,
}

/// A watch that finished pairing; `key` is the long-term secret to store.
#[derive(Clone)]
pub struct PairedWatch {
    pub watch_id: WatchId,
    pub name: String,
    pub key: [u8; 32],
}

pub enum CodeCheck {
    /// The code matched; send the frame and wait for the watch's PairDone.
    Accepted(PcFrame),
    /// Wrong code, attempts left; send the frame so the watch can say so.
    Retry(PcFrame, u8),
    /// No attempts left; send the frame and forget this pairing.
    Failed(PcFrame),
}

enum State {
    AwaitKey,
    AwaitCode { transcript: [u8; 32], keys: PairingKeys, code: u32 },
    AwaitDone { transcript: [u8; 32], keys: PairingKeys, pc_id: PcId },
    Over,
}

pub struct PcPairing {
    pub sid: Sid,
    pub watch_id: WatchId,
    pub watch_name: String,
    pub max_payload: u16,
    keypair: KeyPair,
    nonce: Nonce,
    commit: [u8; 32],
    state: State,
    attempts_left: u8,
}

impl PcPairing {
    /// Answers a PairHello with a commitment to a fresh key.
    pub fn start(sid: Sid, watch_id: WatchId, max_payload: u16, watch_name: &str) -> (Self, PcFrame) {
        Self::start_with(sid, watch_id, max_payload, watch_name, crypto::random(), crypto::random())
    }

    /// Fixed key and nonce, for the test vectors only.
    pub fn start_with(sid: Sid, watch_id: WatchId, max_payload: u16, watch_name: &str, private: [u8; 32], nonce: Nonce) -> (Self, PcFrame) {
        let keypair = KeyPair::from_private(private);
        let commit = crypto::commitment(&keypair.public, &nonce);
        let pairing = Self {
            sid,
            watch_id,
            watch_name: watch_name.to_owned(),
            max_payload,
            keypair,
            nonce,
            commit,
            state: State::AwaitKey,
            attempts_left: ATTEMPTS,
        };
        (pairing, PcFrame::PairCommit { sid, commit })
    }

    /// The watch's key arrived: reveal ours and work out the code.
    pub fn on_key(&mut self, sid: Sid, watch_public: [u8; 32], watch_nonce: Nonce) -> Result<PcFrame, PairingError> {
        if sid != self.sid || !matches!(self.state, State::AwaitKey) {
            return Err(PairingError::Unexpected);
        }
        let shared = self.keypair.shared(&watch_public).ok_or(PairingError::WeakKey)?;
        let transcript = crypto::transcript(&self.sid, &self.watch_id, &self.commit, &watch_public, &watch_nonce, &self.keypair.public, &self.nonce);
        let keys = crypto::pairing_keys(&shared, &transcript);
        let code = crypto::code(&keys.sas);
        self.state = State::AwaitCode { transcript, keys, code };
        Ok(PcFrame::PairReveal { sid: self.sid, public: self.keypair.public, nonce: self.nonce })
    }

    /// True once the watch shows the code and the PC should ask for it.
    pub fn awaiting_code(&self) -> bool {
        matches!(self.state, State::AwaitCode { .. })
    }

    pub fn attempts_left(&self) -> u8 {
        self.attempts_left
    }

    /// Compares what the user typed (spaces ignored) with the code, in constant time.
    pub fn check_code(&mut self, typed: &str, pc_id: PcId, pc_name: &str) -> Option<CodeCheck> {
        let State::AwaitCode { transcript, keys, code } = &self.state else { return None };
        let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
        let expected = format!("{code:06}");
        if crypto::ct_eq(typed.as_bytes(), expected.as_bytes()) {
            let mac = crypto::confirm_pc_mac(&keys.confirm, transcript, &pc_id);
            let frame = PcFrame::PairConfirm { sid: self.sid, pc_id, name: pc_name.to_owned(), mac };
            self.state = State::AwaitDone { transcript: *transcript, keys: keys.clone(), pc_id };
            return Some(CodeCheck::Accepted(frame));
        }
        self.attempts_left = self.attempts_left.saturating_sub(1);
        if self.attempts_left == 0 {
            self.state = State::Over;
            Some(CodeCheck::Failed(PcFrame::PairFail { sid: self.sid, reason: FailReason::WrongCode }))
        } else {
            Some(CodeCheck::Retry(PcFrame::PairRetry { sid: self.sid, attempts_left: self.attempts_left }, self.attempts_left))
        }
    }

    /// The watch confirmed with the same keys: the pairing is complete.
    pub fn on_done(&mut self, sid: Sid, mac: [u8; 32]) -> Result<PairedWatch, PairingError> {
        let State::AwaitDone { transcript, keys, pc_id } = &self.state else { return Err(PairingError::Unexpected) };
        if sid != self.sid {
            return Err(PairingError::Unexpected);
        }
        let expected = crypto::confirm_watch_mac(&keys.confirm, transcript, pc_id);
        if !crypto::ct_eq(&expected, &mac) {
            self.state = State::Over;
            return Err(PairingError::BadMac);
        }
        let paired = PairedWatch { watch_id: self.watch_id, name: self.watch_name.clone(), key: keys.pair };
        self.state = State::Over;
        Ok(paired)
    }

    /// Ends the pairing early (timeout, cancel) with a frame telling the watch why.
    pub fn abort(&mut self, reason: FailReason) -> PcFrame {
        self.state = State::Over;
        PcFrame::PairFail { sid: self.sid, reason }
    }

    /// For the fixtures test: the code once known.
    pub fn code(&self) -> Option<u32> {
        match &self.state {
            State::AwaitCode { code, .. } => Some(*code),
            _ => None,
        }
    }
}
