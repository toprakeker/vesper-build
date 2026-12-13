#!/usr/bin/env python3
"""Regenerate design/generated/VesperTokens.kt without a Rust toolchain.

Mirror of `vesper_tokens::Tokens::to_kotlin` (launcher/crates/tokens). The Rust unit test
`committed_kotlin_is_up_to_date` stays the authority: if the two ever drift, CI fails.

Usage: python3 tools/gen_tokens_kotlin.py [tokens.json] [out.kt]
"""
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = "dev.toprak.vesper.design"


def fmt_num(v):
    v = float(v)
    if v == int(v) and abs(v) < 1e12:
        return str(int(v))
    s = f"{v:.4f}"
    return s.rstrip("0").rstrip(".")


def kf(v):
    return fmt_num(v) + "f"


def camel(k):
    out, up = "", False
    for c in k:
        if c == "-":
            up = True
        elif up:
            out += c.upper()
            up = False
        else:
            out += c
    return out


def pascal(k):
    c = camel(k)
    return c[:1].upper() + c[1:]


def argb(hexs):
    h = hexs.lstrip("#")
    a = h[6:8] if len(h) == 8 else "FF"
    return f"0x{a.upper()}{h[0:6].upper()}L"


def position(st, z, t):
    if t <= 0:
        return 0.0
    w = math.sqrt(st)
    if abs(z - 1.0) < 1e-9:
        return 1.0 - math.exp(-w * t) * (1.0 + w * t)
    if z < 1.0:
        wd = w * math.sqrt(1.0 - z * z)
        return 1.0 - math.exp(-z * w * t) * (math.cos(wd * t) + z / math.sqrt(1.0 - z * z) * math.sin(wd * t))
    s = math.sqrt(z * z - 1.0)
    r1 = -w * (z - s)
    r2 = -w * (z + s)
    c2 = r1 / (r2 - r1)
    c1 = -1.0 - c2
    return 1.0 + c1 * math.exp(r1 * t) + c2 * math.exp(r2 * t)


def settle_ms(st, z):
    last = 0
    for ms in range(0, 5001):
        if abs(1.0 - position(st, z, ms / 1000.0)) > 0.005:
            last = ms
    return min(last + 1, 5000)


def to_kotlin(t):
    s = []
    w = s.append
    w("// Generated from design/tokens.json by vesper-tokens. Do not edit.\n")
    w(f"package {PACKAGE}\n\n")
    w("/**\n")
    w(f" * Vesper design tokens, theme \"{t['name']}\" v{t['version']}.\n")
    w(" * Colours: ARGB longs for `Color(Long)`. Radius/space: dp. Font size: sp.\n")
    w(" * Tracking: em. Durations: ms. Easing: cubic-bezier control points.\n")
    w(" * Springs: `spring(dampingRatio, stiffness)` with mass 1.\n")
    w(" */\n")
    w("@Suppress(\"unused\")\nobject VesperTokens {\n")
    w(f"    const val THEME: String = \"{t['name']}\"\n")
    w(f"    const val VERSION: Int = {t['version']}\n\n")
    w("    object Colors {\n")
    for k, c in t["color"].items():
        w(f"        const val {camel(k)}: Long = {argb(c)}\n")
    w("    }\n\n    object Radius {\n")
    for k, v in t["radius"].items():
        w(f"        const val {camel(k)}: Float = {kf(v)}\n")
    w("    }\n\n    object Space {\n")
    for k, v in t["space"].items():
        w(f"        const val {camel(k)}: Float = {kf(v)}\n")
    w("    }\n\n    object Font {\n        object Family {\n")
    for k, v in t["font"]["family"].items():
        w(f"            const val {camel(k)}: String = \"{v.replace(chr(34), '')}\"\n")
    w("        }\n\n        object Weight {\n")
    for k, v in t["font"]["weight"].items():
        w(f"            const val {camel(k)}: Int = {int(v)}\n")
    w("        }\n\n        object Size {\n")
    for k, v in t["font"]["size"].items():
        w(f"            const val {camel(k)}: Float = {kf(v)}\n")
    w("        }\n\n        object Tracking {\n")
    for k, v in t["font"]["tracking"].items():
        w(f"            const val {camel(k)}: Float = {kf(v)}\n")
    w("        }\n    }\n\n    object Motion {\n        object Duration {\n")
    for k, v in t["motion"]["duration"].items():
        w(f"            const val {camel(k)}: Int = {int(v)}\n")
    w("        }\n\n        object Easing {\n")
    for k, e in t["motion"]["easing"].items():
        w(f"            val {camel(k)}: FloatArray = floatArrayOf({', '.join(kf(x) for x in e)})\n")
    w("        }\n\n        object Spring {\n")
    for i, (k, sp) in enumerate(t["motion"]["spring"].items()):
        if i:
            w("\n")
        st, z = float(sp["stiffness"]), float(sp["damping-ratio"])
        w(f"            object {pascal(k)} {{\n")
        w(f"                const val stiffness: Float = {kf(st)}\n")
        w(f"                const val dampingRatio: Float = {kf(z)}\n")
        w(f"                const val settleMillis: Int = {settle_ms(st, z)}\n")
        w("            }\n")
    w("        }\n    }\n")
    shadows = t.get("shadow") or {}
    if shadows:
        w("\n    object Shadow {\n")
        for i, (k, sh) in enumerate(shadows.items()):
            if i:
                w("\n")
            w(f"        object {pascal(k)} {{\n")
            w(f"            const val blur: Float = {kf(sh['blur'])}\n")
            w(f"            const val offsetY: Float = {kf(sh['y'])}\n")
            w(f"            const val color: Long = {argb(sh['color'])}\n")
            w("        }\n")
        w("    }\n")
    w("}\n")
    return "".join(s)


if __name__ == "__main__":
    src = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "design/tokens.json"
    out = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / "design/generated/VesperTokens.kt"
    text = to_kotlin(json.loads(src.read_text()))
    if out.name == "-":
        sys.stdout.write(text)
    else:
        out.write_text(text)
        print(out)
