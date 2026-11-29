//! Every key derivation and MAC of the protocol, in one place so the labels can be checked
//! against docs/PROTOCOL.md at a glance. Only established primitives: X25519 (dalek),
//! SHA-256, HMAC-SHA256 and HKDF-SHA256 (RustCrypto).

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{Nonce, PcId, Sid, WatchId};

type HmacSha256 = Hmac<Sha256>;

/// Length of the truncated tag on command, result and ready frames.
pub const TAG_LEN: usize = 16;

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn hkdf96(ikm: &[u8], salt: &[u8], info: &[&[u8]]) -> [[u8; 32]; 3] {
    let info: Vec<u8> = info.concat();
    let mut okm = [0u8; 96];
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(&info, &mut okm).expect("96 bytes is a valid HKDF length");
    let mut out = [[0u8; 32]; 3];
    for (i, key) in out.iter_mut().enumerate() {
        key.copy_from_slice(&okm[i * 32..(i + 1) * 32]);
    }
    out
}

/// Constant-time comparison, for MACs, tags and the typed code.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system provides random numbers");
    bytes
}

/// An X25519 key pair for one pairing attempt.
pub struct KeyPair {
    secret: StaticSecret,
    pub public: [u8; 32],
}

impl KeyPair {
    pub fn generate() -> Self {
        Self::from_private(random())
    }

    /// Fixed keys are only for the test vectors.
    pub fn from_private(private: [u8; 32]) -> Self {
        let secret = StaticSecret::from(private);
        let public = PublicKey::from(&secret).to_bytes();
        Self { secret, public }
    }

    /// `None` for a low-order peer key, whose result would be predictable (all zeros).
    pub fn shared(&self, peer: &[u8; 32]) -> Option<[u8; 32]> {
        let shared = self.secret.diffie_hellman(&PublicKey::from(*peer));
        shared.was_contributory().then(|| shared.to_bytes())
    }
}

pub fn commitment(pc_public: &[u8; 32], pc_nonce: &Nonce) -> [u8; 32] {
    sha256(&[b"wristcue/v1/commit", pc_public, pc_nonce])
}

#[allow(clippy::too_many_arguments)]
pub fn transcript(
    sid: &Sid,
    watch_id: &WatchId,
    commit: &[u8; 32],
    watch_public: &[u8; 32],
    watch_nonce: &Nonce,
    pc_public: &[u8; 32],
    pc_nonce: &Nonce,
) -> [u8; 32] {
    sha256(&[b"wristcue/v1/transcript", sid, watch_id, commit, watch_public, watch_nonce, pc_public, pc_nonce])
}

/// Keys from one pairing: the code, the confirmation MACs, and the long-term pairing key.
#[derive(Clone)]
pub struct PairingKeys {
    pub sas: [u8; 32],
    pub confirm: [u8; 32],
    pub pair: [u8; 32],
}

pub fn pairing_keys(shared: &[u8; 32], transcript: &[u8; 32]) -> PairingKeys {
    let [sas, confirm, pair] = hkdf96(shared, transcript, &[b"wristcue/v1/pairing"]);
    PairingKeys { sas, confirm, pair }
}

/// The six-digit code: a short authentication string over the whole exchange, not a key.
/// The modulo bias of 2^64 mod 10^6 is negligible.
pub fn code(k_sas: &[u8; 32]) -> u32 {
    let mac = hmac(k_sas, &[b"wristcue/v1/code"]);
    let first = u64::from_be_bytes(mac[..8].try_into().unwrap());
    (first % 1_000_000) as u32
}

pub fn confirm_pc_mac(k_confirm: &[u8; 32], transcript: &[u8; 32], pc_id: &PcId) -> [u8; 32] {
    hmac(k_confirm, &[b"wristcue/v1/confirm/pc", transcript, pc_id])
}

pub fn confirm_watch_mac(k_confirm: &[u8; 32], transcript: &[u8; 32], pc_id: &PcId) -> [u8; 32] {
    hmac(k_confirm, &[b"wristcue/v1/confirm/watch", transcript, pc_id])
}

/// Keys for one connection, fresh because both nonces are.
#[derive(Clone)]
pub struct SessionKeys {
    pub auth: [u8; 32],
    /// Tags frames from the watch.
    pub cmd: [u8; 32],
    /// Tags frames from the PC; a separate key so a frame can't be reflected back.
    pub res: [u8; 32],
}

pub fn session_keys(k_pair: &[u8; 32], watch_nonce: &Nonce, pc_nonce: &Nonce, watch_id: &WatchId, pc_id: &PcId) -> SessionKeys {
    let salt = [watch_nonce.as_slice(), pc_nonce.as_slice()].concat();
    let [auth, cmd, res] = hkdf96(k_pair, &salt, &[b"wristcue/v1/session", watch_id, pc_id]);
    SessionKeys { auth, cmd, res }
}

pub fn auth_pc_mac(k_auth: &[u8; 32], sid: &Sid, watch_nonce: &Nonce, pc_nonce: &Nonce) -> [u8; 32] {
    hmac(k_auth, &[b"wristcue/v1/auth/pc", sid, watch_nonce, pc_nonce])
}

pub fn auth_watch_mac(k_auth: &[u8; 32], sid: &Sid, watch_nonce: &Nonce, pc_nonce: &Nonce) -> [u8; 32] {
    hmac(k_auth, &[b"wristcue/v1/auth/watch", sid, watch_nonce, pc_nonce])
}

/// HMAC over every byte of the frame before the tag, truncated to 16 bytes.
pub fn tag(key: &[u8; 32], body: &[u8]) -> [u8; TAG_LEN] {
    hmac(key, &[body])[..TAG_LEN].try_into().unwrap()
}

/// Appends the tag to `body`.
pub fn seal(key: &[u8; 32], mut body: Vec<u8>) -> Vec<u8> {
    let t = tag(key, &body);
    body.extend_from_slice(&t);
    body
}

/// Splits a tagged frame into its body if the tag is right.
pub fn open<'a>(key: &[u8; 32], frame: &'a [u8]) -> Option<&'a [u8]> {
    if frame.len() < TAG_LEN + 2 {
        return None;
    }
    let (body, t) = frame.split_at(frame.len() - TAG_LEN);
    ct_eq(&tag(key, body), t).then_some(body)
}
