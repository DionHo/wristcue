#!/usr/bin/env python3
"""Writes the German string catalogs (Localizable.xcstrings) from tools/translations_de.json.

UI strings are English in the Swift code; the JSON maps each English key to its German
text, per target folder. Run from the repository root after adding or changing a string:
`python3 tools/make_catalogs.py`. It also lists Text("…")-style literals in the Swift
sources that have no translation, so a new string isn't forgotten.
"""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Never translated: the app's name.
VERBATIM = {"Slidecue"}
# Calls whose first string literal is a localisation key.
CALLS = r'(?:Text|Label|Button|Toggle|Section|NavigationLink|navigationTitle|accessibilityLabel|NoticeView\([^)]*?title:|message:)'


def keys_in_sources(folder: Path) -> set:
    found = set()
    pattern = re.compile(CALLS + r'\(?\s*"((?:[^"\\]|\\.)*)"')
    for path in folder.rglob("*.swift"):
        text = path.read_text(encoding="utf-8")
        for match in pattern.finditer(text):
            key = match.group(1)
            if "\\(" in key:
                continue  # interpolated; listed by hand with %@ / %lld
            found.add(key)
        for match in re.finditer(r'return "((?:[^"\\]|\\.)+)"', text):
            found.add(match.group(1))
    return found


def main() -> None:
    translations = json.loads((ROOT / "tools" / "translations_de.json").read_text(encoding="utf-8"))
    for folder, table in translations.items():
        strings = {}
        for key in sorted(set(table) | VERBATIM):
            if key in VERBATIM:
                strings[key] = {"shouldTranslate": False}
                continue
            strings[key] = {"localizations": {"de": {"stringUnit": {"state": "translated", "value": table[key]}}}}
        catalog = {"sourceLanguage": "en", "strings": strings, "version": "1.0"}
        out = ROOT / folder / "Localizable.xcstrings"
        out.write_text(json.dumps(catalog, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        missing = sorted(k for k in keys_in_sources(ROOT / folder) if k not in table and k not in VERBATIM and k.strip())
        print(f"wrote {out.relative_to(ROOT)} ({len(table)} strings)")
        for key in missing:
            print(f"  missing German text: {key!r}")


if __name__ == "__main__":
    main()
