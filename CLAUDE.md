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
  artifacts; `docs/DESIGN.md` is the copy in the repository). Everything below is built and
  green in CI; nothing has run on the owner's watch or PCs yet.
- Watch app 0.2.8: pairing, session, slides, mouse pad, computers/settings, tips,
  diagnostics, complication; screenshots from the simulator's demo mode in `docs/screenshots/`.
- PC app: pairing UI, sessions, input on all three backends, tray, autostart, key store.
  Screenshots of the window (demo mode) in `docs/screenshots/pc-*.png`.
- Protocol: Python reference, Rust and Swift agree byte for byte (`fixtures/protocol`).
  Should be reviewed by someone else before real use.
- Windows advertising on the owner's PC (MediaTek MT7922 / AMD RZ616, driver 24.34.2.208,
  Windows 11 build 26200), found with the probe on 2026-11-29: peripheral role yes, the
  unpackaged GATT server registers without admin rights, plain non-connectable advertising
  starts, but every connectable advertisement with our 128-bit service UUID aborts at once
  (BluetoothError Success). Microsoft's LE Explorer (Heart Rate) works, and so do our
  characteristics under the 16-bit Heart Rate UUID: the driver refuses the 128-bit UUID, not
  the unpackaged process. Fix (watch 0.2.1, PC 0.1.1): fallback service UUID `D5B8` (16-bit,
  not SIG-assigned); Windows tries 128-bit, then `D5B8`, then extended advertising, judging
  each after 3 s; the watch scans for both. The probe now surveys all six variants (5 s
  each, `RESULT n/6` lines) and keeps the first that starts. Probe 0.1.1 on the owner's PC:
  128-bit aborted, `D5B8` started, extended (128-bit) aborted, Heart Rate started, the two
  non-discoverable ones stay "created"; the 16-bit starts log Aborted and Started in the same
  instant.
- First real use (2026-11-29, watch 0.2.1 + PC 0.1.1 on Windows): pairing works, slides
  change, but the link dropped now and then and once did not come back. Fixes in watch 0.2.2
  / PC 0.1.2 (not yet confirmed): the watch restarts its scan every 10 s while searching and
  after a failed connect (CoreBluetooth reports a peripheral once per scan, so a failed
  attempt left it stuck), retries at once when a PC is lost during setup, and ignores
  service changes of other apps' GATT services; the Windows backend no longer rebuilds the
  service while a watch is connected (subscribed and wrote within 30 s), goes back to the
  variant that worked first and resets its retry count after a success. "Copy details" now
  also lists subscriptions, hello/ready/bye (last 100 lines). Owner: the link is robust with
  these versions.
- Mouse pad (watch 0.2.3 / PC 0.1.3, owner's choice after the research in `docs/RESEARCH.md`):
  speed-dependent gain on the watch (1.6 → 9 between 40 and 600 pt/s) and a RubberEdge edge
  zone (armed only for a finger coming from the middle; speed from the distance to the entry
  point; haptic click on entry). Windows and X11
  now place the pointer absolutely (`PointerTrack` absorbs rounding), so the OS adds no
  acceleration; the Wayland portal stays relative (assumed unaccelerated, unverified).
  Watch 0.2.3 and PC 0.1.3 belong together (old PC + new watch = double acceleration).
  Gyroscope pointer postponed. Owner's first try: edge zone far too wide (reached almost to
  the middle) and edge motion far too fast (~30 % would do) → watch 0.2.4: band 6 pt inside
  the pad (plus everything outside), 21 units/s per pt. Merged to `main` at 88930d3 (0.2.3).
  Owner's next call → watch 0.2.5: the zone is measured from the *display's* edges (18 pt,
  global coordinates vs. `screenBounds`), so it lies mostly outside the pad; any touch that
  starts on the pad may use it (no more "armed only from the middle"). Owner: "much
  better" → watch 0.2.6: band 10 pt, edge speed halved to 10.5 units/s per pt (merged to
  `main` at 964a703). Then: the left edge worked, the right edge only steered (pointer did
  not go on to the right): a fingertip's centre barely gets further once inside the right
  band, and the speed came from the distance since entering. Watch 0.2.7: speed out across
  the edge from the depth in the band (35 → 65 units/s), steering along the edge stays
  rubber-band (10.5 per pt beyond 2 pt). Owner: "much better, the same on all edges" →
  watch 0.2.8: steering along the edge halved to 5.25 units/s per pt.
- Unverified until tried on hardware: watch ↔ Windows/BlueZ peripheral in practice, how long
  the link holds with the wrist down (frontmost state, mindfulness session), haptics while
  dimmed, the RemoteDesktop portal on GNOME 46 (input-only session), the tray while the
  window is hidden, SendInput into PowerPoint, the elevation check.
- Double Tap works on the Next button only; the mouse pad has no Double Tap (the API needs a
  visible button and would clash with the touch area).
- TestFlight: the first run stopped at the missing secrets (expected). On 2026-11-29 the
  owner set the four secrets, registered the three bundle IDs and created the App Store
  Connect record "Slidecue" (`docs/DEPLOYMENT.md`, steps 1–3); first upload attempted with
  version 0.2.0.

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
