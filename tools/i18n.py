#!/usr/bin/env python3
"""Turkish translations for the launcher UI.

The .slint files write English with @tr("..."); Slint bundles
launcher/crates/ui/translations/tr/LC_MESSAGES/vesper.po (no msgctxt: the build uses
DefaultTranslationContext::None). Translations live in tools/i18n_tr.json (English -> Turkish).

    python3 tools/i18n.py            # regenerate the .po from the .slint sources + JSON
    python3 tools/i18n.py --check    # fail when a string has no Turkish translation (CI)
    python3 tools/i18n.py --missing  # print untranslated strings as JSON
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI = ROOT / "launcher/crates/ui/ui"
PO = ROOT / "launcher/crates/ui/translations/tr/LC_MESSAGES/vesper.po"
TABLE = ROOT / "tools/i18n_tr.json"
TR_RE = re.compile(r'@tr\(\s*"((?:[^"\\]|\\.)*)"')


def extract():
    seen = []
    for f in sorted(UI.glob("*.slint")):
        for m in TR_RE.finditer(f.read_text()):
            s = m.group(1)
            if s not in seen:
                seen.append(s)
    return seen


def po_escape(s):
    # Strings are kept exactly as written in Slint (already escaped for \" and \\).
    return s


def main():
    strings = extract()
    table = json.loads(TABLE.read_text()) if TABLE.exists() else {}
    missing = [s for s in strings if not table.get(s)]
    if "--missing" in sys.argv:
        print(json.dumps(missing, ensure_ascii=False, indent=1))
        return
    if "--check" in sys.argv:
        if missing:
            print("untranslated:", *missing, sep="\n  ")
            sys.exit(1)
        print(f"{len(strings)} strings, all translated")
        return
    lines = [
        'msgid ""',
        'msgstr ""',
        '"Content-Type: text/plain; charset=UTF-8\\n"',
        '"Language: tr\\n"',
        '"Plural-Forms: nplurals=2; plural=(n != 1);\\n"',
        "",
    ]
    for s in strings:
        tr = table.get(s, "")
        lines += [f'msgid "{po_escape(s)}"', f'msgstr "{po_escape(tr)}"', ""]
    PO.parent.mkdir(parents=True, exist_ok=True)
    PO.write_text("\n".join(lines))
    print(f"{PO}: {len(strings)} strings, {len(missing)} untranslated")


if __name__ == "__main__":
    main()
