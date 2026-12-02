# wristcue

Slidecue: an Apple Watch app that changes slides (and moves the pointer) on a Windows or
Ubuntu PC over Bluetooth LE, plus the PC companion that runs without admin rights. The
owner has a Windows PC (main and development machine, target 1), an Ubuntu 24.04 work PC
(Wayland, target 2), an iPhone 17 Pro and an Apple Watch SE 3, and **no Mac**. The design
and every decision so far are in `docs/DESIGN.md`; read it before changing behaviour.

## Where things are

- `WristcueKit/` – Swift package without UI or Bluetooth: protocol constants, frames,
  pairing and session crypto. Tested on Linux and macOS against `fixtures/protocol/`.
- `WristcueWatch/` – the watch app (Bluetooth central, remote, mouse pad, pairing).
- `WristcueWidgets/` – complications; they only launch the app.
- `WristcuePhone/` – minimal iOS host app; it only exists to carry the watch app.
- `project.yml` – XcodeGen definition. The `.xcodeproj` and the `Info.plist` files are generated.
- `desktop/` – the PC companion, a Rust workspace: `proto` (frames, fragments, PC-side
  pairing and session; `watch-side` feature for tests), `ble` (peripheral: WinRT
  `GattServiceProvider` / BlueZ via bluer, one thread each), `input` (SendInput with the UIPI
  check / RemoteDesktop portal `Notify*` with restore token / XTest), `app` (binary
  `slidecue`: controller thread, egui window, tray via tray-icon with ksni on Linux,
  autostart, keyring), `probe` (`Slidecue-Probe.exe`, echoes over GATT for nRF Connect).
- `fixtures/protocol/` – test vectors both the Swift and the Rust tests must reproduce byte
  for byte, made by `tools/make_fixtures.py` (Python `cryptography`, a third implementation).
- `tools/make_icons.py` – draws all icons (app, tray, .ico). Needs Pillow.
- `docs/DESIGN.md` – design and decisions; `docs/PROTOCOL.md` – byte-level protocol;
  `docs/RESEARCH.md` – research with sources; `docs/DEPLOYMENT.md` (German) – TestFlight and
  the PC program for the owner.

## Building and checking

Nothing Apple-specific can be built locally without a Mac. GitHub Actions is the compiler:

- `swift test --package-path WristcueKit` wherever a Swift toolchain exists. In a Linux
  session without one, Docker does it (start `dockerd` if it is not running):
  `docker run --rm -v "$PWD":/src -w /src swift:6.4-noble swift test --package-path WristcueKit`
  (mount the whole repo: the tests read `fixtures/`). On Linux the package pulls swift-crypto
  from GitHub; behind the session's proxy add `--network host -e HTTPS_PROXY -e
  GIT_SSL_CAINFO=/ca.crt -v /root/.ccr/ca-bundle.crt:/ca.crt:ro`.
- Before pushing app code, a free syntax check (syntax only, no types):
  `docker run --rm -v "$PWD":/src -w /src swift:6.4-noble bash -c 'for f in $(find WristcueWatch WristcueWidgets WristcuePhone -name "*.swift"); do swiftc -frontend -parse "$f" || exit 1; done'`
- Every push (outside `desktop/`) runs `.github/workflows/build.yml`: WristcueKit tests on
  Linux and macOS, simulator build, unsigned device archive, bundle and SDK checks, simulator
  screenshots, the artifact `Slidecue-unsigned-ipa`. A commit message containing
  `[screenshots]` makes CI commit fresh screenshots to `docs/screenshots/`; pull before the
  next push. `[deprecations]` lists deprecated APIs at the SDK versions.
- `.github/workflows/testflight.yml`: manual start (once on `main`), or a commit on a
  `claude/**` branch with `[testflight]` (upload) or `[testflight-check]` (signing only).
  Archives unsigned (no entitlements needed), signs with Apple's cloud-managed certificate
  during export. The owner allows runs whenever a build is ready (2026-11-29). Build number
  = UTC time `yymmddHHMM`. Runs on `xcode-27` (newest stable Xcode selected and logged).
- Desktop (Linux session; needs `libdbus-1-dev`): `cd desktop && cargo test --workspace`,
  `cargo clippy --workspace --all-targets -- -D warnings`, the same with
  `--target x86_64-pc-windows-msvc` for the Windows code (type check only, no linker).
  `.github/workflows/desktop.yml` builds `Slidecue.exe`, `Slidecue-Probe.exe` (windows-latest)
  and `Slidecue.AppImage` (ubuntu-22.04) as artifacts. The window can be checked headless:
  `Xvfb :97 &`, then `DISPLAY=:97 XDG_SESSION_TYPE=x11 SLIDECUE_DEMO=connected|pairing
  SLIDECUE_LANG=de LIBGL_ALWAYS_SOFTWARE=1 target/debug/slidecue` and `import -window root`
  (needs `libxkbcommon-x11-0`); without `SLIDECUE_DEMO` it shows the "no adapter" banner.
- Watch strings: English in code; German in `tools/translations_de.json`, then
  `python3 tools/make_catalogs.py` (lists strings without a translation).
- GitHub actions in use: `checkout@v7`, `upload-artifact@v7`, `download-artifact@v8` (all
  Node.js 24). Check newer majors with `git ls-remote --tags https://github.com/actions/<name>`.

A compile error on the Apple side costs a CI round trip (~5–10 min): keep changes small,
stay with APIs that exist on watchOS 26, run the syntax check, read the surrounding code
before editing. Swift language mode 5.

## State of things

- 2026-11-29: research, design and UI mockups agreed with the owner (shared as claude.ai
  artifacts; `docs/DESIGN.md` is the copy in the repository).
- Current versions: watch app 0.3.6 (TestFlight), PC app 0.2.2 (`Slidecue.exe` from the
  Desktop workflow artifacts), probe 0.2.2. `main` = `a571875` (fast-forwarded on the owner's
  request; `main` holds no other commits). Watch 0.2.3+ and PC 0.1.3+ belong together (old
  PC + new watch = double acceleration); the arrow keys need PC 0.2.0 (older: "too old").
- 2026-11-30, watch 0.3.0 / PC 0.2.0 (owner: "works as far as I can tell", incl. Ubuntu
  and the PC switch in 0.3.1; no drop log received yet): the owner reported
  frequent drops "for no apparent reason". Found and fixed one cause: the watch pinged only
  after 10 s without *sending*, and pointer moves get no answer, so ~25 s of mouse-pad use
  without a click ended the link as "no answer from PC"; it now also pings after 10 s
  without *hearing* from the PC. For the rest, debug logs: the PC setting "Debug log" writes
  `slidecue-debug.log` (config folder) with milliseconds (GATT session closed + Bluetooth
  error, failed notifications, frame gaps, commands, sleep pauses) and sets info flag bit 1;
  the watch then sends its own log lines (`Command::Log`, 4/s, backlog 150) into the same
  file. The watch log is persisted (Documents/diagnostics.log, 400 lines, shareable) and now
  records CBError codes (6 = link lost, 7 = PC closed), RSSI, ping times, scene phases and
  timer gaps (app suspended). Next step: owner sends a log of a drop.
- Watch 0.3.1: the watch connects only to the PC selected in its list (`current`, saved as
  `computers.selected`); other paired PCs are skipped (their peripheral ids for 120 s).
  Before, it took any paired PC that answered first, so with the owner's Windows PC
  "SIRIUS" and the Ubuntu PC both in range it jumped back to SIRIUS seconds after
  choosing Ubuntu, or whenever the Ubuntu link dropped. Ubuntu itself connected fine.
- 2026-12-02, watch 0.3.2 / PC 0.2.1: the arrow-key screen is off by default (watch
  setting "Arrow keys", `keys.enabled`; `RemoteMode.next(keysEnabled:)`). The owner reports a
  jittery pointer (always somewhat, worse lately). Analysis with ranked causes in
  `docs/RESEARCH.md` ("Pointer jitter"). Nothing measured yet, so no behaviour changed. Both
  debug logs now measure it every 5 s: on the PC, the gaps between moves and how often the
  pointer was not where our last move put it ("not yet moved" = stale `GetCursorPos`); on
  the watch, touch events per frame, late 30 Hz timer fires and "radio busy". Next: the owner
  sends a log; then likely a PC jitter buffer, per-touch sending, smoother gain, and an
  anti-replay window if "command refused: Replay" shows up.
- 2026-12-02, watch 0.3.3 / PC 0.2.2, after the owner's log from the Windows work PC
  "VWDEWOBCLWLSAN5" (findings in `docs/RESEARCH.md`, "Pointer jitter"): moves arrive on a
  ~60 ms beat (connection interval, most likely), 6–18 a second. Changes: PC "Smooth pointer"
  (on by default; `app/src/smooth.rs` spreads each move over 1.2 × the learnt gap, stepped
  every 8 ms, ~15.6 ms on Windows; flushed before clicks and scrolls); Windows logs the
  connection interval and asks for `ThroughputOptimized` (Windows 11 API; effect unknown);
  `PcSession` accepts each counter once within 64 below the highest (late ones logged);
  the watch's edge zone adds speed by elapsed time (it was per `flushMove` call, up to 2.5×
  too fast; may now feel slower, speeds unchanged) and holds back log lines until the mouse
  pad has rested 2 s, sending only the last 15 minutes after an app start. Owner: "feels
  much better". Log: the watch started at a 30 ms connection interval and moved to 40 ms
  after the PC's request (it stayed there; the earlier log had a ~60 ms beat); moves arrive
  with a 40 ms median gap, no late commands.
- Watch 0.3.4: the PC name at the top is a label only (`StatusLabel`); the owner hit the old
  link by accident. Holding the mode button opened Computers. Watch 0.3.5, on the owner's
  wish: the remote screens hide the navigation bar and their top pad reaches the top edge
  (`RemoteScreen`), the PC name inside it (touches pass through); a swipe left over the
  buttons opens Computers (`swipeLeftOpensComputers`, `openComputers` environment action from
  `RootView`; not on the mouse pad itself), `SwipeGuard` keeps the button under the finger
  from firing; the long press is gone. The crown press can't be used (watchOS leaves the app).
  Screenshots showed the clock stays with the bar hidden; 0.3.6 keeps `RemoteLayout.labelRoom`
  free above the centred pad content (the name touched the chevron on 40 mm) and shows the
  name compactly in the arrow keys' empty top-left cell (it ran across the Up key).
- Arrow-key mode (watch 0.3.0): third mode via the bottom-right switch (slides → mouse →
  keys), up/down/left/right around Enter, Backspace bottom left, Double Tap = Enter, crown =
  up/down. Protocol: `Key` command `03` (fixtures updated).
- Verified on the owner's Windows PC + watch (2026-11-29/30): pairing, slide changes, a
  link that stays up and reconnects (after the fixes below), the mouse pad with
  acceleration and edge motion. Screenshots of the watch (simulator demo mode) and of the
  PC window (headless demo mode) in `docs/screenshots/`.
- Windows advertising on the owner's PC (MediaTek MT7922 / AMD RZ616, driver 24.34.2.208,
  Windows 11 build 26200): the driver aborts every connectable advertisement with our
  128-bit service UUID (BluetoothError Success) but starts 16-bit ones; the unpackaged,
  non-admin GATT server itself is fine. Fix: fallback service UUID `D5B8` (16-bit, not
  SIG-assigned, `docs/PROTOCOL.md`); Windows tries 128-bit, then `D5B8`, then extended
  advertising, judging each after 3 s; the watch scans for both. The probe surveys all six
  variants (5 s each, `RESULT n/6` lines) and keeps the first that starts; on the owner's
  PC: 128-bit aborted, `D5B8` started, extended aborted, Heart Rate started, the two
  non-discoverable ones stay "created". Details in `docs/RESEARCH.md`.
- Link stability fixes (watch 0.2.2 / PC 0.1.2; owner: robust since): the watch restarts its
  scan every 10 s while searching and after a failed connect (CoreBluetooth reports a
  peripheral once per scan), retries at once when a PC is lost during setup, and ignores
  service changes of other apps' GATT services; the Windows backend never rebuilds the
  service while a watch is connected (subscribed and wrote within 30 s), goes back to the
  variant that worked first and resets its retry count after a success. "Copy details" in
  the PC window lists advertising status, subscriptions and hello/ready/bye (last 100 lines).
- Mouse pad (research in `docs/RESEARCH.md`, "Pointing on a small touch surface"; tuned with
  the owner over watch 0.2.3–0.2.8, constants in `TouchpadGesture`, `MousePadView.swift`):
  speed-dependent gain on the watch (1.6 → 9 between 40 and 600 pt/s, smooth step). Edge
  zone: 10 pt along the *display's* edges (global drag coordinates vs. `screenBounds`),
  usable by any touch that started on the pad; speed out across the edge from the depth in
  the band (35 → 65 units/s; a speed from the distance since entering failed on the right
  edge, where a fingertip's centre barely gets further); steering along the edge is a rubber
  band from the entry point (5.25 units/s per pt beyond 2 pt, max 26 pt); haptic click on
  entry; the watch's 30 Hz mouse timer integrates the edge velocity. Windows and X11 place
  the pointer absolutely (`PointerTrack` absorbs rounding; X11 checked on Xvfb), so the OS
  adds no acceleration; the Wayland portal stays relative (assumed unaccelerated,
  unverified). Wrist motion (gyroscope) researched and postponed by the owner.
- Ubuntu 24.04 (2026-11-30): pairing and a working link to the owner's Ubuntu PC (BlueZ
  peripheral, AppImage); details of the input side (RemoteDesktop portal with restore
  token, pointer acceleration there) not reported yet.
- Not yet tried on hardware: how long the link holds with the wrist down (frontmost state,
  mindfulness session), haptics while dimmed, the tray while the window is hidden, the
  elevation check (admin target window), autostart, the debug log on a real drop.
- Protocol: Python reference, Rust and Swift agree byte for byte (`fixtures/protocol`).
  Should be reviewed by someone else before real use.
- Double Tap presses Next (slides) and Enter (arrow keys); the mouse pad has none (the API
  needs a visible button and would clash with the touch area).
- TestFlight: secrets, bundle IDs and the App Store Connect record "Slidecue" are set up
  (`docs/DEPLOYMENT.md`, steps 1–3); uploads 0.2.0 to 0.3.1 succeeded via `[testflight]`
  commits on the `claude/…` branch.

## Conventions

- Code, comments, README and commit messages are in English; `docs/DEPLOYMENT.md` is in
  German. Talk to the owner in the language of their last message. UI strings are English in
  code, with German in the `Localizable.xcstrings` catalogs (keep them in step).
- Comments explain why, not what.
- Never commit signing material (`.p8`, `.p12`, profiles) or Apple ID details.
- A new target needs its bundle ID registered in the developer portal before the TestFlight
  workflow can sign it; tell the owner and add it to step 1 of `docs/DEPLOYMENT.md`.
- No third-party branding: the app is called **Slidecue**; no Apple or Microsoft trademark in
  its name. "wristcue" is the internal name (repo, targets, bundle IDs).
- Crypto only from established libraries (CryptoKit / swift-crypto, RustCrypto, dalek); no
  home-made primitives. Protocol changes need new fixtures and matching changes on both sides.
- Work on the `claude/…` branch; merge to `main` only when the owner asks.
