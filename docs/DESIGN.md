# Slidecue design

Agreed with the owner on 2026-11-29 (design doc and UI mockups were shared as claude.ai
artifacts; this file is the copy in the repository). Byte-level details: `PROTOCOL.md`;
research and sources: `RESEARCH.md`.

## Goal and decisions

Slidecue turns the Apple Watch SE 3 into a presentation remote for Windows (target 1) and
Ubuntu 24.04 (target 2): the watch talks directly over Bluetooth LE to a small PC program
that needs no admin rights and turns commands into key presses or pointer input.

| Topic | Decision |
|---|---|
| Transport | BLE directly: PC = peripheral (GATT server), watch = central. No iPhone relay, no Wi-Fi. watchOS cannot advertise, so the roles can't be swapped. |
| Advertising on Windows | 128-bit service UUID first; if the driver keeps aborting, the same service under the 16-bit fallback UUID `D5B8`, then extended advertising. The watch scans for both UUIDs (found on the owner's MediaTek MT7922, 2026-11-29). |
| PC targets | Windows 10 (1703+) / 11; Ubuntu 24.04 Wayland, X11 too. macOS later; the BLE and input layers are traits so a backend can be added. |
| PC app | Rust, egui + tray-icon, one portable file (`Slidecue.exe`, `Slidecue.AppImage`); no installer, service or driver. |
| Watch app | watchOS 26+, SwiftUI, Swift 5 mode; minimal iOS host app only so TestFlight accepts the package. |
| Controls | Slides: big Next (tap, Double Tap, crown forward), small Back (crown backward), crown with detents (on by default). Mouse pad like a Windows touchpad: drag moves, tap clicks, tap-then-hold-and-move drags, two taps double-click, right click only by button, crown scrolls. To make up for its size: pointer acceleration computed on the watch (the PC places the pointer absolutely on Windows and X11, so the system adds none), and a RubberEdge-style edge zone where a resting finger keeps the pointer moving (`docs/RESEARCH.md`). Moves reach the PC once per radio connection interval (~60 ms measured), so the PC spreads each one evenly until the next is expected ("Smooth pointer", on by default, ~60 ms delay). Wrist motion (gyroscope) considered and postponed. Arrow keys (off by default, switched on in the watch settings): up, down, left, right around Enter, Backspace bottom left (Double Tap = Enter, crown = up/down). The button at the bottom right steps through slides → mouse pad (→ arrow keys) → slides. |
| Diagnostics | The watch keeps its link log in a file (Computers › Diagnostics, shareable). The PC's "Debug log" setting writes `slidecue-debug.log` next to its settings (Bluetooth events with milliseconds: GATT session status with the Bluetooth error, failed notifications, gaps, commands) and sets an info flag; the watch then sends its own lines there, so one file shows both sides. |
| Extras in v1 | Complication that launches the app. Start/End, black screen and timer later. |
| Staying connected | App stays frontmost (also dimmed) – the owner sets "Return to Clock › Slidecue › After 1 hour" – plus an optional "mindfulness" extended runtime session (up to 1 h). |
| Pairing | n:m: the PC lists watches, the watch lists PCs. Six-digit code shown on the watch, typed on the PC; the watch stores the pairing automatically after the PC's confirmation. The watch connects only to the PC selected in its list (kept across launches); other paired PCs in range are left alone until the user picks one (until watch 0.3.0 it took whichever paired PC answered first, so it jumped between PCs). |
| Name | "Slidecue" on watch, iPhone and App Store Connect; internal name wristcue, bundle ID `io.github.dionho.wristcue`. |
| TestFlight | Unsigned archive (no App Group needed); runs allowed whenever a build is ready. |

Non-goals: public App Store release, encrypting commands (only forgery protection), free
choice of keys from the watch (the PC only executes a fixed list).

## Architecture

```
wristcue/
├─ project.yml          XcodeGen; .xcodeproj not committed
├─ WristcueKit/         Swift package: protocol, crypto; tests on Linux and macOS
├─ WristcueWatch/       watch app: Bluetooth/ (RemoteCentral, keychain, diagnostics), Views/
├─ WristcueWidgets/     complication
├─ WristcuePhone/       iOS host app
├─ desktop/             Rust workspace
│  ├─ proto/            frames, fragments, pairing and session state machines; no I/O
│  ├─ ble/              BLE peripheral: WinRT GattServiceProvider / BlueZ (bluer)
│  ├─ input/            SendInput / XTest / RemoteDesktop portal
│  ├─ app/              controller thread, egui window, tray, autostart, key store
│  └─ probe/            Slidecue-Probe.exe: checks the adapter and echoes over GATT
├─ fixtures/protocol/   shared test vectors (tools/make_fixtures.py)
└─ docs/
```

On the PC, a BLE backend thread delivers writes to the controller thread, which runs the
protocol and calls the input backend; the window only reads a shared state and sends
commands, so the remote keeps working while the window is hidden in the tray.

## Pairing sequence

```mermaid
sequenceDiagram
    actor U as You
    participant W as Watch
    participant P as PC
    U->>P: Pair watch (window open 2 min)
    U->>W: Pair computer, choose the PC
    W->>P: PairHello (sid, watch id, name)
    P->>W: PairCommit c = SHA-256(pk_PC ‖ n_PC)
    W->>P: PairKey (pk_W, n_W)
    P->>W: PairReveal (pk_PC, n_PC)
    Note over W,P: Watch checks c. Both: X25519 → HKDF(salt = transcript) → k_sas, k_confirm, k_pair
    W->>U: shows code 482 913
    U->>P: types 482 913 (3 attempts)
    P->>W: PairConfirm (PC id, name, MAC)
    W->>P: PairDone (MAC)
    Note over W,P: both store k_pair under the other's id
```

## Security and residual risks

| Threat | Protection | What remains |
|---|---|---|
| Someone else sends commands | 16-byte tag under the session key | – |
| Recording and replaying | fresh nonces per session, strictly rising counter | – |
| Man in the middle while pairing | commitment + six-digit code; pairing only while the PC's window is open | 1 in 10⁶ per pairing |
| Fake pairing on the watch | the watch only learns of the PC's acceptance via PairConfirm | an attacker in the middle can make the watch believe it paired while the PC refused; the PC stays safe |
| Eavesdropping | none | listeners see when slides change and how the pointer moves |
| Fake PC with the same UUID, jamming | the challenge fails; the watch shows it | jamming can't be prevented |
| Keys on the PC | credential store in the user's context | malware in the same account could read them, but could send keys anyway |
| Lost watch | watch passcode; unpair on the PC | – |

The mouse pad makes a forgery worth more than turning pages (a click can do anything), so
every frame is tagged, pointer movement included. The protocol should be reviewed by someone
else before relying on it.

## Watch app

| Screen | Content |
|---|---|
| Welcome | "No computer paired yet", Pair computer |
| Pairing | PCs with an open pairing window (picked automatically if only one), then the code, attempts left, result |
| Slides | big Next up to the top edge (navigation bar hidden) with the PC name inside as a label (green/yellow/red dot; it was a button and got hit by accident), Back, mode switch (to the mouse pad) |
| Mouse pad | touch area up to the top edge with the PC name, right click, mode switch (to the arrow keys if on, else slides) |
| Arrow keys | up, down, left, right around Enter, Backspace, mode switch (back to slides) |

Computers opens with a swipe left over the buttons of these screens (not on the mouse pad
itself, where a swipe moves the pointer); the button under the finger does not fire then.
The crown press can't be used (watchOS always leaves the app), a long press on the mode
button was the owner's second choice.
| Computers | paired PCs (switch, swipe to forget), pair another, settings (crown, arrow keys, keep awake), tips, diagnostics |

The link exists while the app is active or inactive (wrist down, dimmed); in the background
the app sends Bye and disconnects. Haptics: a click when the PC confirms Next/Back or a key,
a "retry" buzz when no result arrives within 1.5 s, "failure" when the PC reports a problem.

## PC app

One window (status, banners, paired watches, pairing, recent activity, settings) plus a tray
icon (grey waiting, green connected, red problem). Closing keeps it in the tray. Autostart
via `HKCU\…\Run` or `~/.config/autostart`. Settings and the watch list in
`%APPDATA%\Slidecue` / `~/.config/slidecue`; keys in the Credential Manager / Secret Service,
otherwise a 0600 file.

| System | Keys and pointer | Note |
|---|---|---|
| Windows | SendInput with scan codes | elevated foreground windows ignore injected input; checked first and reported |
| Ubuntu 24.04 Wayland | RemoteDesktop portal (`Notify*`) | permission asked once, restore token stored |
| Ubuntu X11 | XTest | no permission needed |

## Error messages

| Situation | Message |
|---|---|
| Adapter without peripheral role | "This Bluetooth adapter does not support the peripheral role." + USB BT 5 hint |
| No adapter / Bluetooth off | "No Bluetooth adapter found." / "Bluetooth is switched off." |
| Advertising blocked by policy | "Bluetooth advertising is blocked by policy on this PC. Ask your IT." |
| bluetoothd not running | "The Bluetooth service (bluetoothd) is not running." |
| Elevated target window | "Target window runs as administrator – key presses are blocked." (PC and watch) |
| Wayland permission missing | "Portal permission missing – keys not allowed under Wayland." + Request permission |
| Wrong code | "Wrong code – n attempts left", after three "Pairing cancelled" |
| Watch unknown to the PC | "The computer no longer knows this watch." (watch) |
