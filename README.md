# Slidecue

Change slides on your Windows or Ubuntu PC with your Apple Watch – directly over Bluetooth LE,
without the iPhone in between and without admin rights on the PC.

- **Watch app** (watchOS 26+): a big *Next* button (also Double Tap and the Digital Crown),
  *Previous*, and a mouse-pad mode with click, right click, drag and scroll.
- **PC program** (Windows 10/11, Ubuntu 24.04): one portable file, no installer, no service,
  no driver. It advertises a Bluetooth LE service, checks every command from the watch and
  turns it into key presses or mouse input.
- **Pairing**: the watch shows a six-digit code, you type it on the PC. The code confirms a
  fresh X25519 key exchange; afterwards every command is authenticated with a counter and an
  HMAC, so nobody else can drive your PC.

Status: work in progress, see `docs/DESIGN.md`. Installation: `docs/DEPLOYMENT.md` (German).
