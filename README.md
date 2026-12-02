# Slidecue

Change slides on your Windows or Ubuntu PC with your Apple Watch – directly over Bluetooth LE,
without the iPhone in between and without admin rights on the PC.

| Slides | Mouse pad | Pairing | PC |
|---|---|---|---|
| ![Slides](docs/screenshots/large-1-remote.png) | ![Mouse pad](docs/screenshots/large-2-mouse.png) | ![Pairing code](docs/screenshots/large-3-pairing-de.png) | ![PC window](docs/screenshots/pc-connected-de.png) |

- **Watch app** (watchOS 26+): a big *Next* button (also Double Tap and the Digital Crown),
  *Back*, and a mouse pad that works like a touchpad: drag, tap to click, tap-and-hold to
  drag, right-click button, crown to scroll. An optional third mode (switched on in the
  settings) has arrow keys around Enter, and Backspace. A tap on your wrist confirms each slide change.
- **PC program** (Windows 10/11, Ubuntu 24.04): one portable file, no installer, no service,
  no driver. It advertises a Bluetooth LE service, checks every command from the watch and
  turns it into Page Down/Up or pointer input (SendInput, the Wayland RemoteDesktop portal,
  or XTest). It tells you when something can't work – an adapter without the peripheral
  role, a presentation running as administrator, a missing Wayland permission.
- **Pairing**: the watch shows a six-digit code, you type it on the PC. The code confirms a
  fresh X25519 key exchange (with a commitment, so a man in the middle can't steer it);
  afterwards every command carries a counter and an HMAC tag, so nobody else can drive your
  PC. Details: [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Getting it

There is no store release. The watch app goes to TestFlight through GitHub Actions; the PC
program is an artifact of the *Desktop* workflow. Step by step (German):
[docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Repository

| Path | What |
|---|---|
| `WristcueWatch/`, `WristcueWidgets/`, `WristcuePhone/` | watch app, complication, iOS host app (SwiftUI, XcodeGen `project.yml`) |
| `WristcueKit/` | the watch's half of the protocol (Swift, CryptoKit) |
| `desktop/` | the PC program (Rust): `proto`, `ble` (WinRT / BlueZ), `input`, `app` (egui), `probe` |
| `fixtures/protocol/` | test vectors both sides must reproduce, from `tools/make_fixtures.py` |
| `docs/` | [design](docs/DESIGN.md), [protocol](docs/PROTOCOL.md), [research](docs/RESEARCH.md), deployment |

Status: built and tested in CI and on Linux; not yet tried on a real watch and PC. Bluetooth
behaviour on your adapter, the Wayland portal and how long watchOS keeps the link with the
wrist down can only be checked on the devices.
