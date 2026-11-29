#!/usr/bin/env python3
"""Draws Slidecue's icons: the iOS and watchOS app icons, the Windows .ico and the tray
icons of the PC app. Run from the repository root: `python3 tools/make_icons.py`.

Drawn in code rather than kept as design files so that a change is reviewable and the
icons can be regenerated without design tools. Needs Pillow.
"""
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
AMBER = (255, 179, 64)
INK = (22, 24, 29)
STATE = {
    "idle": (138, 145, 158),
    "connected": (31, 138, 62),
    "error": (180, 35, 24),
}


def app_icon(size: int, background=AMBER, alpha: bool = False) -> Image.Image:
    """A slide frame with a "next" chevron. App Store icons must not have alpha."""
    scale = 4  # draw large, then downsample for smooth edges
    s = size * scale
    mode = "RGBA" if alpha else "RGB"
    img = Image.new(mode, (s, s), background + ((255,) if alpha else ()))
    d = ImageDraw.Draw(img)
    stroke = round(s * 0.055)
    # Slide frame, kept inside the watch's circular mask.
    left, top, right, bottom = s * 0.22, s * 0.28, s * 0.78, s * 0.68
    d.rounded_rectangle((left, top, right, bottom), radius=s * 0.06, outline=INK, width=stroke)
    # Stand of the screen.
    d.line((s * 0.5, bottom, s * 0.5, s * 0.77), fill=INK, width=stroke)
    d.line((s * 0.38, s * 0.77, s * 0.62, s * 0.77), fill=INK, width=stroke)
    # Chevron.
    cx, cy, h = s * 0.515, (top + bottom) / 2, s * 0.11
    d.line((cx - h * 0.55, cy - h, cx + h * 0.45, cy, cx - h * 0.55, cy + h), fill=INK, width=stroke, joint="curve")
    for x, y in ((cx - h * 0.55, cy - h), (cx - h * 0.55, cy + h), (cx + h * 0.45, cy)):
        r = stroke / 2
        d.ellipse((x - r, y - r, x + r, y + r), fill=INK)
    return img.resize((size, size), Image.LANCZOS)


def tray_icon(size: int, state: str) -> Image.Image:
    """Rounded square in the state's colour with the chevron, readable at 16 px."""
    scale = 8
    s = size * scale
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((0, 0, s - 1, s - 1), radius=s * 0.22, fill=STATE[state] + (255,))
    stroke = round(s * 0.14)
    cx, cy, h = s * 0.53, s * 0.5, s * 0.24
    d.line((cx - h * 0.55, cy - h, cx + h * 0.45, cy, cx - h * 0.55, cy + h), fill=(255, 255, 255, 255), width=stroke, joint="curve")
    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    for folder in ("WristcuePhone", "WristcueWatch"):
        out = ROOT / folder / "Assets.xcassets" / "AppIcon.appiconset" / "AppIcon.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        app_icon(1024).save(out)
        print("wrote", out.relative_to(ROOT))

    assets = ROOT / "desktop" / "app" / "assets"
    assets.mkdir(parents=True, exist_ok=True)
    big = app_icon(256, alpha=True)
    big.save(assets / "icon-256.png")
    big.save(assets / "slidecue.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    # Raw RGBA keeps the app free of an image decoder: tray-icon and the window icon
    # take pixels directly.
    for state in STATE:
        tray_icon(32, state).save(assets / f"tray-{state}.png")
        (assets / f"tray-{state}.rgba").write_bytes(tray_icon(32, state).tobytes())
    (assets / "window-64.rgba").write_bytes(app_icon(64, alpha=True).tobytes())
    print("wrote", assets.relative_to(ROOT))


if __name__ == "__main__":
    main()
