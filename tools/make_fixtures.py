#!/usr/bin/env python3
"""Reference implementation of the Slidecue protocol and generator of the shared test
vectors in fixtures/protocol/vectors.json.

The Swift side (WristcueKit, CryptoKit/swift-crypto) and the Rust side (desktop/proto,
RustCrypto/dalek) must both reproduce every byte in that file. This script is a third,
independent implementation on Python's `cryptography` package, so a mistake shared by the
two real implementations is unlikely to slip through. docs/PROTOCOL.md describes the same
thing in prose; if they disagree, fix both.

Run from the repository root: `python3 tools/make_fixtures.py`. Inputs are fixed, so the
output only changes when the protocol does.
"""
import hashlib
import hmac
import json
import struct
from pathlib import Path

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

ROOT = Path(__file__).resolve().parent.parent
VERSION = 1

# Frame types
PAIR_HELLO, PAIR_COMMIT, PAIR_KEY, PAIR_REVEAL, PAIR_DONE, PAIR_CONFIRM, PAIR_FAIL, PAIR_RETRY = (
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08)
HELLO, CHALLENGE, AUTH, UNKNOWN, READY = 0x10, 0x11, 0x12, 0x13, 0x14
COMMAND, RESULT = 0x20, 0x21

# Commands
NEXT, PREVIOUS, KEY = 0x01, 0x02, 0x03
MOUSE_MOVE, MOUSE_BUTTON, SCROLL = 0x10, 0x11, 0x12
PING, BYE, LOG = 0x30, 0x31, 0x32

# Key codes for KEY
KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_ENTER, KEY_BACKSPACE = range(6)

# Info flags
FLAG_PAIRING_OPEN, FLAG_DIAGNOSTICS = 0x01, 0x02

TAG_LEN = 16


def sha256(*parts: bytes) -> bytes:
    return hashlib.sha256(b"".join(parts)).digest()


def mac(key: bytes, *parts: bytes) -> bytes:
    return hmac.new(key, b"".join(parts), hashlib.sha256).digest()


def hkdf(ikm: bytes, salt: bytes, info: bytes, length: int) -> bytes:
    return HKDF(algorithm=hashes.SHA256(), length=length, salt=salt, info=info).derive(ikm)


def x25519_public(private: bytes) -> bytes:
    return X25519PrivateKey.from_private_bytes(private).public_key().public_bytes_raw()


def x25519_shared(private: bytes, public: bytes) -> bytes:
    # cryptography refuses an all-zero result (low-order public key); the other
    # implementations must refuse it too.
    return X25519PrivateKey.from_private_bytes(private).exchange(X25519PublicKey.from_public_bytes(public))


def frame(kind: int, *parts: bytes) -> bytes:
    return bytes([VERSION, kind]) + b"".join(parts)


def name_field(name: str) -> bytes:
    raw = name.encode("utf-8")
    assert len(raw) <= 40, "names are at most 40 bytes of UTF-8"
    return bytes([len(raw)]) + raw


def tagged(key: bytes, body: bytes) -> bytes:
    """Frames with a trailing 16-byte tag: HMAC over every byte before it, truncated."""
    return body + mac(key, body)[:TAG_LEN]


def fragment(message: bytes, limit: int) -> list:
    """GATT values: one header byte (bit 7 = more follow, bits 0-6 = index) + a chunk."""
    chunk = limit - 1
    assert chunk >= 1
    pieces = [message[i:i + chunk] for i in range(0, len(message), chunk)] or [b""]
    assert len(pieces) <= 128
    out = []
    for i, piece in enumerate(pieces):
        more = 0x80 if i < len(pieces) - 1 else 0
        out.append(bytes([more | i]) + piece)
    return out


def info_value(pairing_open: bool, pc_id: bytes, name: str, diagnostics: bool = False) -> bytes:
    flags = (FLAG_PAIRING_OPEN if pairing_open else 0) | (FLAG_DIAGNOSTICS if diagnostics else 0)
    return bytes([VERSION, flags]) + pc_id + name_field(name)


def pairing_vectors() -> dict:
    sid = bytes.fromhex("a1b2c3d4")
    watch_id = bytes.fromhex("0102030405060708")
    watch_name = "Dions Apple Watch"
    max_payload = 182
    watch_private = bytes(range(0x40, 0x60))
    watch_nonce = bytes.fromhex("11" * 16)
    pc_private = bytes(range(0x80, 0xa0))
    pc_nonce = bytes.fromhex("22" * 16)
    pc_id = bytes.fromhex("f1f2f3f4f5f6f7f8")
    pc_name = "DESKTOP-DION"

    watch_public = x25519_public(watch_private)
    pc_public = x25519_public(pc_private)
    commit = sha256(b"wristcue/v1/commit", pc_public, pc_nonce)
    transcript = sha256(b"wristcue/v1/transcript", sid, watch_id, commit, watch_public, watch_nonce, pc_public, pc_nonce)
    shared = x25519_shared(watch_private, pc_public)
    assert shared == x25519_shared(pc_private, watch_public)
    okm = hkdf(shared, transcript, b"wristcue/v1/pairing", 96)
    k_sas, k_confirm, k_pair = okm[:32], okm[32:64], okm[64:]
    code = struct.unpack(">Q", mac(k_sas, b"wristcue/v1/code")[:8])[0] % 1_000_000

    frames = {
        "pair_hello": frame(PAIR_HELLO, sid, watch_id, struct.pack("<H", max_payload), name_field(watch_name)),
        "pair_commit": frame(PAIR_COMMIT, sid, commit),
        "pair_key": frame(PAIR_KEY, sid, watch_public, watch_nonce),
        "pair_reveal": frame(PAIR_REVEAL, sid, pc_public, pc_nonce),
        "pair_retry": frame(PAIR_RETRY, sid, bytes([2])),
        "pair_confirm": frame(PAIR_CONFIRM, sid, pc_id, name_field(pc_name),
                              mac(k_confirm, b"wristcue/v1/confirm/pc", transcript, pc_id)),
        "pair_done": frame(PAIR_DONE, sid, mac(k_confirm, b"wristcue/v1/confirm/watch", transcript, pc_id)),
        "pair_fail": frame(PAIR_FAIL, sid, bytes([1])),
    }
    return {
        "inputs": {
            "sid": sid.hex(), "watch_id": watch_id.hex(), "watch_name": watch_name, "max_payload": max_payload,
            "watch_private": watch_private.hex(), "watch_nonce": watch_nonce.hex(),
            "pc_private": pc_private.hex(), "pc_nonce": pc_nonce.hex(),
            "pc_id": pc_id.hex(), "pc_name": pc_name,
            "retry_attempts_left": 2, "fail_reason": 1,
        },
        "watch_public": watch_public.hex(),
        "pc_public": pc_public.hex(),
        "commit": commit.hex(),
        "transcript": transcript.hex(),
        "shared": shared.hex(),
        "k_sas": k_sas.hex(),
        "k_confirm": k_confirm.hex(),
        "k_pair": k_pair.hex(),
        "code": f"{code:06d}",
        "frames": {k: v.hex() for k, v in frames.items()},
    }


def session_vectors(k_pair: bytes) -> dict:
    sid = bytes.fromhex("0badcafe")
    watch_id = bytes.fromhex("0102030405060708")
    pc_id = bytes.fromhex("f1f2f3f4f5f6f7f8")
    max_payload = 182
    watch_nonce = bytes.fromhex("33" * 16)
    pc_nonce = bytes.fromhex("44" * 16)

    okm = hkdf(k_pair, watch_nonce + pc_nonce, b"wristcue/v1/session" + watch_id + pc_id, 96)
    k_auth, k_cmd, k_res = okm[:32], okm[32:64], okm[64:]

    frames = {
        "hello": frame(HELLO, sid, watch_id, struct.pack("<H", max_payload), watch_nonce),
        "challenge": frame(CHALLENGE, sid, pc_nonce, mac(k_auth, b"wristcue/v1/auth/pc", sid, watch_nonce, pc_nonce)),
        "auth": frame(AUTH, sid, mac(k_auth, b"wristcue/v1/auth/watch", sid, watch_nonce, pc_nonce)),
        "ready": tagged(k_res, frame(READY, sid)),
        "unknown": frame(UNKNOWN, sid),
    }

    def command(counter: int, cmd: int, args: bytes = b"") -> bytes:
        return tagged(k_cmd, frame(COMMAND, struct.pack("<I", counter), bytes([cmd]), args))

    commands = [
        ("next", 1, NEXT, b"", {}),
        ("previous", 2, PREVIOUS, b"", {}),
        ("mouse_move", 3, MOUSE_MOVE, struct.pack("<hh", -12, 340), {"dx": -12, "dy": 340}),
        ("mouse_button", 4, MOUSE_BUTTON, bytes([0, 1]), {"button": 0, "action": 1}),
        ("mouse_button", 5, MOUSE_BUTTON, bytes([1, 0]), {"button": 1, "action": 0}),
        ("scroll", 6, SCROLL, struct.pack("<b", -3), {"steps": -3}),
        ("ping", 7, PING, b"", {}),
        ("bye", 8, BYE, b"", {}),
        ("key", 9, KEY, bytes([KEY_ENTER]), {"key": KEY_ENTER}),
        ("key", 10, KEY, bytes([KEY_UP]), {"key": KEY_UP}),
        ("log", 11, LOG, "12:03:15.250 disconnected: Zeitüberschreitung (6)".encode(), {"text": "12:03:15.250 disconnected: Zeitüberschreitung (6)"}),
    ]
    results = [(1, 0), (2, 1), (7, 2)]
    return {
        "inputs": {
            "k_pair": k_pair.hex(), "sid": sid.hex(), "watch_id": watch_id.hex(), "pc_id": pc_id.hex(),
            "max_payload": max_payload, "watch_nonce": watch_nonce.hex(), "pc_nonce": pc_nonce.hex(),
        },
        "k_auth": k_auth.hex(),
        "k_cmd": k_cmd.hex(),
        "k_res": k_res.hex(),
        "frames": {k: v.hex() for k, v in frames.items()},
        "commands": [
            {"name": name, "counter": counter, "args": args_json, "frame": command(counter, cmd, args).hex()}
            for name, counter, cmd, args, args_json in commands
        ],
        "results": [
            {"counter": counter, "status": status,
             "frame": tagged(k_res, frame(RESULT, sid, struct.pack("<I", counter), bytes([status]))).hex()}
            for counter, status in results
        ],
    }


def main() -> None:
    pairing = pairing_vectors()
    session = session_vectors(bytes.fromhex(pairing["k_pair"]))
    long_message = bytes.fromhex(pairing["frames"]["pair_confirm"])
    vectors = {
        "note": "Made by tools/make_fixtures.py with Python's cryptography package. Hex strings; "
                "integers in frames are little-endian. See docs/PROTOCOL.md.",
        "version": VERSION,
        "info": {
            "pairing_open": True, "pc_id": "f1f2f3f4f5f6f7f8", "name": "DESKTOP-DION",
            "value": info_value(True, bytes.fromhex("f1f2f3f4f5f6f7f8"), "DESKTOP-DION").hex(),
        },
        "info_diagnostics": {
            "pairing_open": False, "diagnostics": True, "pc_id": "f1f2f3f4f5f6f7f8", "name": "DESKTOP-DION",
            "value": info_value(False, bytes.fromhex("f1f2f3f4f5f6f7f8"), "DESKTOP-DION", diagnostics=True).hex(),
        },
        "fragments": [
            {"message": long_message.hex(), "limit": limit, "fragments": [f.hex() for f in fragment(long_message, limit)]}
            for limit in (20, 64, 182)
        ],
        "pairing": pairing,
        "session": session,
    }
    out = ROOT / "fixtures" / "protocol" / "vectors.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(vectors, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print("wrote", out.relative_to(ROOT), "· code", pairing["code"])


if __name__ == "__main__":
    main()
