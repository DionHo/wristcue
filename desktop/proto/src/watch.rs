//! The watch's half of the protocol in Rust. The real watch runs WristcueKit (Swift); this
//! mirror lets the tests run complete exchanges against the PC side, and could drive a
//! simulated watch for testing the PC app without hardware.

use crate::crypto::{self, KeyPair, PairingKeys, SessionKeys};
use crate::frame::{kind, Command, Status, WatchFrame};
use crate::{Nonce, PcId, Sid, WatchId, VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchError {
    Unexpected,
    /// The revealed key does not match the commitment: someone changed it.
    CommitMismatch,
    WeakKey,
    BadMac,
}

pub struct WatchPairing {
    pub sid: Sid,
    watch_id: WatchId,
    keypair: KeyPair,
    nonce: Nonce,
    commit: Option<[u8; 32]>,
    keys: Option<(PairingKeys, [u8; 32])>,
}

impl WatchPairing {
    pub fn hello(sid: Sid, watch_id: WatchId, max_payload: u16, name: &str, private: [u8; 32], nonce: Nonce) -> (Self, WatchFrame) {
        let pairing = Self { sid, watch_id, keypair: KeyPair::from_private(private), nonce, commit: None, keys: None };
        (pairing, WatchFrame::PairHello { sid, watch_id, max_payload, name: name.to_owned() })
    }

    pub fn on_commit(&mut self, commit: [u8; 32]) -> WatchFrame {
        self.commit = Some(commit);
        WatchFrame::PairKey { sid: self.sid, public: self.keypair.public, nonce: self.nonce }
    }

    /// Returns the code to show.
    pub fn on_reveal(&mut self, pc_public: [u8; 32], pc_nonce: Nonce) -> Result<u32, WatchError> {
        let commit = self.commit.ok_or(WatchError::Unexpected)?;
        if !crypto::ct_eq(&crypto::commitment(&pc_public, &pc_nonce), &commit) {
            return Err(WatchError::CommitMismatch);
        }
        let shared = self.keypair.shared(&pc_public).ok_or(WatchError::WeakKey)?;
        let transcript = crypto::transcript(&self.sid, &self.watch_id, &commit, &self.keypair.public, &self.nonce, &pc_public, &pc_nonce);
        let keys = crypto::pairing_keys(&shared, &transcript);
        let code = crypto::code(&keys.sas);
        self.keys = Some((keys, transcript));
        Ok(code)
    }

    /// Returns PairDone and the long-term key to store under `pc_id`.
    pub fn on_confirm(&self, pc_id: PcId, mac: [u8; 32]) -> Result<(WatchFrame, [u8; 32]), WatchError> {
        let (keys, transcript) = self.keys.as_ref().ok_or(WatchError::Unexpected)?;
        if !crypto::ct_eq(&crypto::confirm_pc_mac(&keys.confirm, transcript, &pc_id), &mac) {
            return Err(WatchError::BadMac);
        }
        let done = WatchFrame::PairDone { sid: self.sid, mac: crypto::confirm_watch_mac(&keys.confirm, transcript, &pc_id) };
        Ok((done, keys.pair))
    }
}

pub struct WatchSession {
    pub sid: Sid,
    watch_id: WatchId,
    pc_id: PcId,
    key: [u8; 32],
    nonce: Nonce,
    keys: Option<SessionKeys>,
    counter: u32,
}

impl WatchSession {
    pub fn hello(sid: Sid, watch_id: WatchId, pc_id: PcId, key: [u8; 32], max_payload: u16, nonce: Nonce) -> (Self, WatchFrame) {
        let session = Self { sid, watch_id, pc_id, key, nonce, keys: None, counter: 0 };
        (session, WatchFrame::Hello { sid, watch_id, max_payload, nonce })
    }

    pub fn on_challenge(&mut self, pc_nonce: Nonce, mac: [u8; 32]) -> Result<WatchFrame, WatchError> {
        let keys = crypto::session_keys(&self.key, &self.nonce, &pc_nonce, &self.watch_id, &self.pc_id);
        if !crypto::ct_eq(&crypto::auth_pc_mac(&keys.auth, &self.sid, &self.nonce, &pc_nonce), &mac) {
            return Err(WatchError::BadMac);
        }
        let auth = WatchFrame::Auth { sid: self.sid, mac: crypto::auth_watch_mac(&keys.auth, &self.sid, &self.nonce, &pc_nonce) };
        self.keys = Some(keys);
        Ok(auth)
    }

    pub fn on_ready(&self, raw: &[u8]) -> bool {
        self.keys.as_ref().and_then(|k| crypto::open(&k.res, raw)).is_some()
    }

    pub fn command(&mut self, command: Command) -> WatchFrame {
        self.counter += 1;
        let mut body = vec![VERSION, kind::COMMAND];
        body.extend_from_slice(&self.counter.to_le_bytes());
        command.encode(&mut body);
        WatchFrame::Command(crypto::seal(&self.keys.as_ref().expect("authenticated").cmd, body))
    }

    pub fn open_result(&self, raw: &[u8]) -> Option<(u32, Status)> {
        let body = crypto::open(&self.keys.as_ref()?.res, raw)?;
        if body.len() != 11 || body[1] != kind::RESULT || body[2..6] != self.sid {
            return None;
        }
        Some((u32::from_le_bytes(body[6..10].try_into().unwrap()), Status::from_byte(body[10])))
    }
}
