# Research (2026-11-29)

What the design rests on, with sources. "Unverified" marks what only a test on real
hardware can settle. Some sites were not reachable from the research session; their facts
come from search excerpts and are marked as such.

## Existing products

| App | PC side | Transport | Notes |
|---|---|---|---|
| [Deck – Presentation Remote](https://github.com/douinc/deck) | Mac | watch → iPhone (WatchConnectivity) → Mac (MultipeerConnectivity) | Double Tap, wrist flick (own motion detection), "no going back" mode |
| [SilentSlide](https://apps.apple.com/lt/app/silentslide/id6757140491) (excerpt) | Mac | via iPhone | haptic per slide, timer nudges, blackout for Q&A |
| [Ctrl](https://apps.apple.com/us/app/ctrl-a-remote-for-your-watch/id986081293) (excerpt) | Mac | BLE | stale |
| [Alora](https://alora.watch/) | Mac, Windows | unknown | 2020-era |
| [SlideLynk](https://slidelynk.com/support) | Win, Mac, Linux | phone over Wi-Fi, QR pairing | watch only through the phone |
| [PPTControl](https://pptcontrol.app/) | Win, Mac | Wi-Fi or BLE through the iPhone | watch needs the iPhone |
| [Wrist-Remote-for-Windows](https://github.com/SashaCX75/Wrist-Remote-for-Windows) | Windows | Amazfit watch → unpackaged .NET app with WinRT GATT server | proof that unpackaged GattServiceProvider works |

No product does watch → Windows/Linux over BLE directly without admin rights. Name check:
"Wristcue" is used by a Wear OS gesture controller in beta ([wristcue.app](https://wristcue.app/)),
hence the app name Slidecue. Taken in the App Store (excerpts): Wrist Clicker, WristDeck,
Deck – Presentation Remote, Ctrl, Alora, SilentSlide, SlideLynk, PPTControl, Gesmote, Next
Slide Please, Slides Remote, Clicker – Presentation Remote, Slideshow Remote, PowerPoint Remote.

## watchOS

- CoreBluetooth on watchOS is central-only; `CBPeripheralManager` cannot advertise
  ([Apple](https://developer.apple.com/documentation/corebluetooth/cbperipheralmanager),
  [forum 716929](https://developer.apple.com/forums/thread/716929)).
- Connections only in the foreground or background sessions
  ([WWDC21 10005](https://developer.apple.com/videos/play/wwdc2021/10005/)); the watchOS 9
  background mode has a small budget ([WWDC22 10135](https://developer.apple.com/videos/play/wwdc2022/10135/));
  a report of drops after ~3 min outside the foreground ([forum 844843](https://developer.apple.com/forums/thread/844843)).
  The frontmost (inactive, dimmed) state counts as foreground; pokit-watch holds its BLE link
  there in practice. Uploads with `bluetooth-central` work (pokit-watch, 2026-11).
- "Return to Clock": default 2 min, per app up to 1 hour; frontmost at most 1 hour since
  watchOS 8 ([Apple](https://developer.apple.com/tutorials/data/documentation/watchos-apps/designing-your-app-for-the-always-on-state.md)).
  Pressing the crown or covering the screen backgrounds the app at once.
- Extended runtime sessions: mindfulness = frontmost, 1 h; documented to keep talking to a
  Bluetooth device; only `WKBackgroundModes`, no entitlement
  ([Apple](https://developer.apple.com/documentation/watchkit/using-extended-runtime-sessions.md)).
  Forum reports are mixed. Unverified on SE 3.
- Double Tap: `.handGestureShortcut(.primaryAction)`, watchOS 11+, one per screen, SE 3
  supported, not with the wrist down ([Apple](https://developer.apple.com/documentation/watchos-apps/enabling-double-tap.md),
  [support, excerpt](https://support.apple.com/en-us/108413)). No API for wrist flick.
- Haptics while dimmed: documentation contradicts itself. Unverified.
- watch-only archives still can't be exported for App Store Connect ([forum 817223](https://developer.apple.com/forums/thread/817223)).
- CryptoKit: Curve25519, HMAC (watchOS 6), HKDF (watchOS 7); no PAKE. Keychain needs no entitlement.
- Export compliance: authentication-only crypto → `ITSAppUsesNonExemptEncryption = NO`.

## Windows BLE peripheral

- WinRT APIs work from Win32 ([FAQ](https://github.com/MicrosoftDocs/windows-dev-docs/blob/docs/hub/apps/develop/devices-sensors/bluetooth-dev-faq.yml));
  Bluetooth is not in the list of APIs needing package identity
  ([list](https://github.com/MicrosoftDocs/windows-dev-docs/blob/docs/hub/apps/desktop/modernize/winrt-api-desktop-app-support.md)).
  Unpackaged without admin: likely, unverified on the owner's adapter (that's what the probe checks).
- `IsPeripheralRoleSupported` depends on the adapter; no list of adapters that fail.
- Only a connectable, discoverable provider puts the service UUID into the advertisement; the
  name is the PC's Bluetooth name; no API to disconnect a client
  ([gatt-server.md](https://github.com/MicrosoftDocs/windows-dev-docs/blob/docs/hub/apps/develop/devices-sensors/gatt-server.md),
  [GattServiceProvider](https://github.com/MicrosoftDocs/winrt-api/blob/docs/windows.devices.bluetooth.genericattributeprofile/gattserviceprovider.md)).
- MDM can block advertising (`Bluetooth/AllowAdvertising`), relevant on managed PCs.
- Measured on the owner's PC (2026-11-29; MediaTek MT7922 / AMD RZ616, driver 24.34.2.208,
  Windows 11 build 26200), with `Slidecue-Probe.exe`: peripheral role reported, the unpackaged
  GATT server registers without admin rights, plain non-connectable advertising
  (`BluetoothLEAdvertisementPublisher`) starts. Every connectable, discoverable provider with
  our 128-bit service UUID goes to Aborted at once (BluetoothError Success); not discoverable
  it stays Created. The same characteristics under the 16-bit Heart Rate UUID start, and so
  does Microsoft's Bluetooth LE Explorer (Heart Rate). So the unpackaged process is fine and
  the driver refuses the longer advertisement. Not verified why: a guess is the 31-byte
  legacy packet, since nRF Connect also listed an unknown 128-bit service
  (`3E1D50CD-7E3E-427D-8E1C-B78AA87FE624`, origin not found) on this PC. Consequence: the
  16-bit fallback service UUID (`docs/PROTOCOL.md`). Probe 0.1.1 confirmed it: the fallback
  `D5B8` starts; extended advertising (1M secondary PHY) with the 128-bit UUID aborts too.
- Crates: btleplug and bluest are central-only; ble-peripheral-rust ignores advertising UUIDs
  on Windows; bluster has no Windows backend; blew is AGPL without Windows; SimpleBLE is BUSL.
  Hence own thin backends on `windows` 0.62 and `bluer` 0.17.

## Linux

- Ubuntu 22.04/24.04 D-Bus policy for `org.bluez` lets every local user register GATT
  applications and advertisements; no `--experimental` needed
  ([bluetooth.conf](https://github.com/bluez/bluez/blob/master/src/bluetooth.conf)).
- Wayland input: RemoteDesktop portal with `persist_mode` and `restore_token`; GNOME 45+
  (Ubuntu 24.04) and KDE 6.1+; not wlroots; Ubuntu 22.04 Wayland can't inject → Xorg session
  ([portal spec](https://github.com/flatpak/xdg-desktop-portal/blob/main/data/org.freedesktop.portal.RemoteDesktop.xml),
  [GNOME NEWS](https://github.com/GNOME/xdg-desktop-portal-gnome/blob/main/NEWS)).
  An input-only session on GNOME 46 is unverified.
- X11: XTest needs no privileges. uinput needs root or a udev rule.

## Key injection on Windows

- UIPI: SendInput into an elevated window fails silently
  ([SendInput](https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/winuser/nf-winuser-sendinput.md));
  detectable via `OpenProcessToken` + `TokenElevation` of the foreground process.
- Presenter clickers send Page Up/Down; PowerPoint, Impress and PDF viewers accept them
  ([PowerPoint shortcuts](https://support.microsoft.com/en-us/topic/use-keyboard-shortcuts-to-deliver-powerpoint-presentations-1524ffce-bd2a-45f4-9a7f-f18b992b93a0)).
  Page keys need `KEYEVENTF_EXTENDEDKEY`.

## Pairing

- A short authentication string with a commitment (Vaudenay, MANA/SAS-AKA; ZRTP uses the
  same idea, [RFC 6189](https://www.rfc-editor.org/rfc/rfc6189)) needs only X25519, SHA-256,
  HKDF and HMAC. Without the commitment an attacker could grind keys until the short code
  matches ([CVE-2016-6271](https://github.com/gteissier/cve-2016-6271)).
- SPAKE2/CPace would need curve arithmetic CryptoKit doesn't expose; Noise forbids
  low-entropy PSKs ([spec](https://github.com/noiseprotocol/noise_spec/blob/master/noise.md)).
- Truncated HMAC tags of 16 bytes: RFC 2104 §5 asks for at least 80 bits.

## Desktop GUI

egui/eframe 0.37 (glow) + tray-icon 0.27 (ksni on Linux, no GTK): one Rust binary without a
WebView. Tauri 2 would mean a second language and a 70+ MB AppImage; Slint was the runner-up.
