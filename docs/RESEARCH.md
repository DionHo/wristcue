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

## Pointing on a small touch surface (2026-11-29)

The mouse pad uses a constant gain on the watch (`TouchpadGesture.gain` 2.5, times the PC's
speed setting). Ways to make up for the small surface, with how established they are. Most
sources could only be read as abstracts or summaries in this session (the network policy
blocks the paper hosts); details marked as such are unverified.

- **Pointer acceleration** (gain rises with finger speed) is the default on Windows and
  macOS. Casiez et al. 2008 measured only 3.3 % faster pointing than constant gain on a
  desktop, and its effect on clutching was not shown there; RubberEdge (below) reports that
  an acceleration function does reduce clutching
  ([Casiez et al. 2008](https://Www.Gwern.net/doc/design/2008-casiez.pdf),
  [libpointing](https://github.com/INRIA/libpointing)). Important here: Windows applies the
  pointer speed and "Enhance pointer precision" to *relative* `SendInput` motion
  ([MOUSEINPUT remarks](https://msdn.microsoft.com/en-us/windows/desktop/ms646273(v=vs.85).aspx)),
  so the pad is already accelerated on Windows but probably not through the Wayland portal
  (unverified). A curve of our own needs absolute injection on Windows to avoid double
  acceleration.
- **Edge motion** (pointer keeps moving while the finger rests at the edge): Synaptics' X
  driver had it, by default only while dragging (`EdgeMotionUseAlways` off), and removed it
  in 2012; libinput has an open request
  ([man page](https://manpages.ubuntu.com/manpages/trusty/man4/synaptics.4.html),
  [removal](https://lists.freedesktop.org/archives/xorg-devel/2012-May/030890.html),
  [libinput #131](https://gitlab.freedesktop.org/libinput/libinput/issues/131)).
  The research form is **RubberEdge** (Casiez et al., UIST 2007): position control inside,
  rate control in an elastic ring around it, without jumps at the transition; 20 % faster
  than position control alone on a laptop-sized pad when there is much clutching
  ([arXiv](https://arxiv.org/pdf/0804.0556), [HAL](https://hal.archives-ouvertes.fr/hal-00269408)).
- **Absolute jump + relative fine tuning** (ARC-Pad, UIST 2009): a tap puts the pointer at the
  matching spot of the screen, sliding fine-tunes; faster than relative alone without losing
  accuracy ([abstract](https://hci.cs.umanitoba.ca/publications/details/arc-pad-absoluterelative-cursor-positioning-for-large-displays-with-a-mobil)).
  Clashes with tap = click here, and absolute motion through the RemoteDesktop portal needs a
  screen-cast stream.
- **Wrist motion (air mouse)**: the usual pointer of presentation remotes (Logitech Spotlight:
  accelerometer + gyroscope; [product page](https://logitech.com/product/spotlight-presentation-remote)),
  of watch mouse apps ([WearMouse](https://github.com/ginkage/wearmouse), Mobile Mouse) and of
  research: Twist, Point, and Tap (MUC 2018) maps forearm movement and wrist rotation to
  relative pointer motion with taps for clicks, fewer errors than Watchpoint at similar speed
  ([paper](https://muc2018.mensch-und-computer.de/conftool/2018/index.php/Abbasov-373__a-page=downloadPaper&ismobile=false&filename=Abbasov-373__a.pdf&form_id=373&form_version=final.pdf));
  WatchMI only takes motion while the screen is touched, to filter unwanted movement
  ([paper](https://make.kaist.ac.kr/files/2016/Yeo_Watchmi_MHCI16.pdf)). Siddhpuria et al.
  (CHI 2018) found touch-based techniques better than rotation gestures for 2D pointing with
  a phone or watch ([paper](https://www.cs.virginia.edu/~bjc8c/class/cs6501-f18/papers/siddhpuria18pointing.pdf)),
  so wrist motion suits coarse moves and the pad suits fine ones. Core Motion on watchOS: device
  motion works, gyro availability has been reported inconsistent; check on the SE 3
  ([CMMotionManager](https://developer.apple.com/documentation/coremotion/cmmotionmanager),
  [forum](https://developer.apple.com/forums/thread/711751)).
- **Inertia** (a flick keeps the pointer gliding until the finger touches again) is standard
  for scrolling; for the pointer itself no established default was found.

## Pointer jitter (2026-12-02)

The owner reports an uneven, jittery pointer on the mouse pad, always somewhat, more so in
the latest tests.

**Measured** (owner's Windows work PC, watch 0.3.2 / PC 0.2.1, 2026-12-02): moves reach the
PC on a ~60 ms beat (median gap 56–59 ms, 90 % ≤ 61 ms, many 0–1 ms apart, the longest 120,
180 or 240 ms), 6–18 a second; most watch frames carry 3+ touch events and the watch often
finds the radio busy at its 30 Hz tick, its timer is never late. So cause 1 below is it, and
the beat is most likely the connection interval (pings 69–194 ms fit). Cause 2 did not occur
(0 resyncs). Cause 4 occurred: 13 refused commands in 30 s during a long upload of watch
log lines, 2 otherwise. Also found: the edge zone added its speed per call of `flushMove`,
which also runs whenever the radio is ready again, so edge motion ran up to 2.5 times too
fast (461 frames in 6 s without a touch). Done in PC 0.2.2 / watch 0.3.3: smoothing on the
PC (`app/src/smooth.rs`), a request for a shorter connection interval with the actual
interval in the log (Windows 11 API, effect unknown), the replay window, the edge speed by
elapsed time, no log upload during mouse use.

The analysis before the measurement: Watch 0.3.2 / PC 0.2.1 add measurements to the
debug logs: the PC's gaps between pointer moves and how often the pointer was not where our
last move put it; the watch's touch events per frame, late timer fires and "radio busy".
Possible causes along the path, most likely first:

1. **Nothing evens out timing.** Touch events (about 60 Hz, main thread) are summed and sent
   by a 30 Hz timer that is not in step with them. A frame then carries one, two or three
   touch events' worth of movement even when the finger moves steadily. Each frame waits for
   the next connection event of the radio link. The interval is chosen by the watch (as the
   central) and is not visible to the app. Apple's guidelines require at least 15 ms
   ([Silicon Labs summary](https://docs.silabs.com/bluetooth/8.3.0/mobile-apps-suitable-connection-parameters),
   [Apple QA1931](https://developer.apple.com/library/archive/qa/qa1931/_index.html)); 30 ms
   is often quoted as Apple's default (unverified). The PC then applies each move the moment
   it arrives. Every irregularity on the way shows up directly as uneven pointer steps, and
   30 updates a second are visible steps on a 60–144 Hz screen.
   Fix: a short jitter buffer on the PC that plays the received movement out evenly at a
   higher rate (costs about one frame, ~30 ms, of latency). On the watch, send per touch
   event instead of a fixed timer.
2. **Windows: stale pointer position (unverified).** `pointer_move` reads `GetCursorPos`
   and places the pointer absolutely. When two moves arrive within a millisecond (one
   connection event), the second read may still return the position before the first move.
   There are indirect reports that the cursor position lags injected input
   ([Wine](https://www.winehq.org/pipermail/wine-devel/2006-November/052654.html),
   [Blender](https://developer.blender.org/rBa3a9459050a96e75138b3441c069898f211f179c));
   no Microsoft statement was found. `PointerTrack` then starts from the old position, and
   the previous step is lost. The PC log's "× not yet moved" counts exactly this case.
   Fix: keep going from our own position in that case.
3. **Noisy gain.** The gain (1.6 → 9) follows a speed estimated mostly from the latest
   touch interval (weight 0.6). Uneven touch timestamps make it jump in the middle range by
   roughly ±25 % per event. A sample with a large dx also gets a large gain, which amplifies
   the noise. Fix: smooth the speed over a fixed time (e.g. 50–80 ms) rather than per event.
4. **Commands out of order.** The session accepts only rising counters (`Replay`
   otherwise). Movement goes without response, everything else (clicks, scroll, pings,
   diagnostics lines) with response. CoreBluetooth sends only one write with response at a
   time and queues the rest, while writes without response may overtake them (not
   documented). Windows raises `WriteRequested` on thread-pool threads, possibly in
   parallel. A frame that loses the race is refused: a lost move, or a lost click/press.
   The PC log shows these as "command refused: Replay". Fix if seen: an anti-replay window
   (accept each counter once within the last 64, as in IPsec, RFC 4303 §3.4.3).
5. **Edge zone inside the pad.** The 10 pt band runs along the display's edges, and the pad
   ends 4 pt from them, so the outer 6 pt on the left and right of the pad belong to the
   band. A stroke near the sides switches edge motion on and off (felt as a click each
   time).
6. **More traffic in the latest tests.** With the debug log on, the watch sends 4 log lines
   a second with response, plus a ping every 10 s. This takes radio time from movement
   ("radio busy" counts it) and makes item 4 more likely.
7. **Ubuntu/Wayland:** the portal moves relatively; whether GNOME accelerates that is
   unknown. X11 queries the pointer after each move on the same connection, so item 2
   should not occur there.
