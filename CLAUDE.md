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
- `desktop/` – the PC companion (Rust workspace, see below).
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
- GitHub actions in use: `checkout@v7`, `upload-artifact@v7`, `download-artifact@v8` (all
  Node.js 24). Check newer majors with `git ls-remote --tags https://github.com/actions/<name>`.

A compile error on the Apple side costs a CI round trip (~5–10 min): keep changes small,
stay with APIs that exist on watchOS 26, run the syntax check, read the surrounding code
before editing. Swift language mode 5.

## State of things

- 2026-11-29: repository created; research, design and UI mockups agreed with the owner
  (design doc and mockups were shared as claude.ai artifacts; `docs/DESIGN.md` is the copy
  in the repo). First milestone: a "Hello" watch app through the whole pipeline.
- Owner's to-dos before the first TestFlight run: set the four secrets in this repository,
  register the three bundle IDs, create the App Store Connect record "Slidecue"
  (`docs/DEPLOYMENT.md`, steps 1–3).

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
