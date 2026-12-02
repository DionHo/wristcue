# Slidecue protocol (version 1)

Watch (Bluetooth LE central, WristcueKit) ↔ PC (peripheral, `desktop/proto`). Pinned by
`fixtures/protocol/vectors.json`, made by `tools/make_fixtures.py` (Python `cryptography`);
the Swift and Rust tests reproduce every byte. Change all three together.

Goal: nobody without a pairing can make the PC press keys or move the mouse. Nothing is
encrypted. Primitives: X25519, SHA-256, HMAC-SHA256, HKDF-SHA256 (CryptoKit /
swift-crypto, RustCrypto / dalek).

## GATT

| | UUID | Properties | Content |
|---|---|---|---|
| Service | `D5B8E34B-30D4-4B2F-ADD0-6EC11AEC7513` | primary, advertised | |
| Service (fallback) | `D5B8` (16-bit: `0000D5B8-0000-1000-8000-00805F9B34FB`) | primary, advertised | Windows only, instead of the above |
| info | `D5B8E34C-…` | read | version, flags, PC id, PC name |
| rx | `D5B8E34D-…` | write, write without response | frames from the watch |
| tx | `D5B8E34E-…` | notify | frames from the PC |

All characteristics are unprotected ("plain"): BLE bonding would make iOS and Windows show
pairing dialogs; authentication is done below. Windows advertises its own Bluetooth name and
a new random address on every start, so the watch recognises a PC by the PC id in `info`.

Some Windows drivers abort every connectable advertisement that carries a 128-bit service
UUID but start one with a 16-bit UUID (MediaTek MT7922, see `docs/RESEARCH.md`). The Windows
companion then registers the same characteristics under the fallback service `D5B8` instead;
it never offers both at once. `0xD5B8` is not assigned by the Bluetooth SIG (taken from the
first bytes of the long UUID, far from every assigned block), so the watch scans for both
service UUIDs and only accepts a peripheral that has all three characteristics and a valid
`info` value.

**info:** `01 | flags | pc_id (8) | name_len (1) | name (≤ 40 bytes UTF-8)`. Flags: bit 0 =
pairing open, bit 1 = diagnostics (the PC keeps a debug log and wants the watch's Log
commands). Readers ignore bits they don't know.

## Fragments

Every GATT value is `header (1) | piece`. Header bit 7 = more pieces follow, bits 0–6 =
index from 0. A value is at most the link's limit (watch: `maximumWriteValueLength(.withoutResponse)`,
told to the PC as `max_payload`; PC: also its own notification limit). An out-of-order piece
drops the partial frame. Frames are at most 512 bytes after joining.

## Frames

Byte 0 is the version (`01`), byte 1 the type. Integers are little-endian. `sid` is a
4-byte session tag chosen by the watch per connection and echoed in every PC frame, because
BlueZ notifies all subscribed centrals.

| Type | Name | Direction | Body after version and type |
|---|---|---|---|
| 01 | PairHello | W→P | sid (4), watch_id (8), max_payload (u16), name_len (1), name |
| 02 | PairCommit | P→W | sid, c (32) |
| 03 | PairKey | W→P | sid, pk_W (32), n_W (16) |
| 04 | PairReveal | P→W | sid, pk_PC (32), n_PC (16) |
| 05 | PairDone | W→P | sid, mac (32) |
| 06 | PairConfirm | P→W | sid, pc_id (8), name_len, name, mac (32) |
| 07 | PairFail | P→W | sid, reason (1): 1 wrong code, 2 timeout, 3 cancelled, 4 not open, 5 busy, 6 protocol error |
| 08 | PairRetry | P→W | sid, attempts_left (1) |
| 10 | Hello | W→P | sid, watch_id (8), max_payload (u16), n_W (16) |
| 11 | Challenge | P→W | sid, n_PC (16), mac (32) |
| 12 | Auth | W→P | sid, mac (32) |
| 13 | Unknown | P→W | sid |
| 14 | Ready | P→W | sid, tag (16) |
| 20 | Command | W→P | counter (u32), command (1+), tag (16) |
| 21 | Result | P→W | sid, counter (u32), status (1), tag (16) |

`tag` = the first 16 bytes of HMAC-SHA256(key, every byte of the frame before the tag), with
`k_cmd` for frames from the watch and `k_res` for frames from the PC.

## Pairing

The PC must have its pairing window open ("Pair watch", 120 s, flag in `info`).

```
c   = SHA256("wristcue/v1/commit" ‖ pk_PC ‖ n_PC)
T   = SHA256("wristcue/v1/transcript" ‖ sid ‖ watch_id ‖ c ‖ pk_W ‖ n_W ‖ pk_PC ‖ n_PC)
z   = X25519(own secret, peer public)            -- an all-zero result is refused
k_sas ‖ k_confirm ‖ k_pair = HKDF-SHA256(ikm = z, salt = T, info = "wristcue/v1/pairing", 96 bytes)
code = big-endian u64 of HMAC(k_sas, "wristcue/v1/code")[0..8] mod 1 000 000   (six digits)
PairConfirm.mac = HMAC(k_confirm, "wristcue/v1/confirm/pc"    ‖ T ‖ pc_id)
PairDone.mac    = HMAC(k_confirm, "wristcue/v1/confirm/watch" ‖ T ‖ pc_id)
```

1. W→P PairHello. The PC answers PairFail(not open / busy) or starts:
2. P→W PairCommit with a fresh key pair and nonce.
3. W→P PairKey with the watch's fresh key pair and nonce.
4. P→W PairReveal. The watch checks `c`, then shows the code.
5. The user types the code on the PC; constant-time comparison. Wrong: PairRetry (3 attempts
   against the same code), then PairFail(wrong code).
6. P→W PairConfirm, W→P PairDone. The watch stores `k_pair` under `pc_id` (keychain) when the
   confirmation MAC checks; the PC stores it under `watch_id` (Credential Manager / Secret
   Service) when PairDone checks.

The PC commits before it sees the watch's key, so someone in the middle cannot steer the
codes on both sides to match except by chance (10⁻⁶ per pairing). Typing attempts don't help
an attacker, who doesn't type. Residual risk: such an attacker can make the *watch* believe
a pairing succeeded while the PC refused it; the PC stays safe (accepted by the owner).

## Session

```
k_auth ‖ k_cmd ‖ k_res = HKDF-SHA256(ikm = k_pair, salt = n_W ‖ n_PC,
                                     info = "wristcue/v1/session" ‖ watch_id ‖ pc_id, 96 bytes)
Challenge.mac = HMAC(k_auth, "wristcue/v1/auth/pc"    ‖ sid ‖ n_W ‖ n_PC)
Auth.mac      = HMAC(k_auth, "wristcue/v1/auth/watch" ‖ sid ‖ n_W ‖ n_PC)
```

Hello → Challenge (or Unknown if the PC has no key for `watch_id`) → Auth → Ready. Both
nonces are fresh, so session keys are new for every connection. Commands carry a counter
that starts at 1 and rises with every command. The PC accepts each counter once: above the
highest seen, or up to 63 below it if not seen before (an anti-replay window as in IPsec,
RFC 4303 §3.4.3; pointer moves go without response and can overtake commands that wait for
one, and Windows may hand writes over on several threads). Older or repeated counters are
refused as replays, as are frames before Auth.

| Command | Bytes | Effect |
|---|---|---|
| Next | `01` | Page Down (or Right) |
| Previous | `02` | Page Up (or Left) |
| Key | `03`, key (0 up, 1 down, 2 left, 3 right, 4 Enter, 5 Backspace) | that key, pressed and released (arrow-key mode) |
| MouseMove | `10`, dx (i16), dy (i16) | relative pointer movement, scaled by the PC's speed setting |
| MouseButton | `11`, button (0 left, 1 right), action (0 click, 1 down, 2 up) | click, or hold for dragging |
| Scroll | `12`, steps (i8, positive = up) | wheel |
| Ping | `30` | keep-alive, answered with a Result |
| Bye | `31` | ends the session, no Result |
| Log | `32`, text (1–400 bytes UTF-8) | a diagnostics line for the PC's debug log, no Result; sent only while the info flag asks for it |

Result status: 0 ok, 1 blocked (Windows: elevated foreground window), 2 permission missing
(Wayland portal), 3 input unavailable, 4 unsupported command, 5 failed. MouseMove gets a
Result only on errors, at most once a second. Key and Log were added in watch 0.3.0 / PC
0.2.0 without a new version byte: an older PC answers Key with "unsupported" and never sets
the diagnostics flag, so it never gets Log.

Timing: the watch pings after 10 s without sending and after 10 s without hearing from the PC
(pointer moves get no answer), and restarts the link after 25 s without a frame from the PC;
the PC forgets a session after 30 s without a frame.
