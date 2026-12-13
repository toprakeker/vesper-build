#!/usr/bin/env python3
"""Write the `Tokens` Slint global from design/tokens.json (port of `Tokens::to_slint`).

Only for quick local previews with the Python Slint package (tools/slint_preview.py); the real build
generates it in launcher/crates/ui/build.rs.
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_tokens_kotlin import fmt_num, position, settle_ms  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent


def cubic(p, u):
    a = 3 * (1 - u) * (1 - u) * u
    b = 3 * (1 - u) * u * u
    c = u * u * u
    return a * p[0] + b * p[2] + c, a * p[1] + b * p[3] + c


def fit_bezier(st, z):
    total = settle_ms(st, z) / 1000.0
    samples = [i / 48 for i in range(49)]

    def err(p):
        e = 0.0
        for u in samples:
            x, y = cubic(p, u)
            d = y - position(st, z, x * total)
            e += d * d
        return e

    def grid(lo, hi, step):
        n = round((hi - lo) / step)
        return [lo + i * step for i in range(n + 1)]

    best = ([0.2, 0.0, 0.0, 1.0], float("inf"))
    for x1 in grid(0.0, 0.6, 0.1):
        for y1 in grid(0.0, 2.0, 0.1):
            for x2 in grid(0.0, 1.0, 0.1):
                for y2 in grid(0.8, 1.6, 0.1):
                    e = err([x1, y1, x2, y2])
                    if e < best[1]:
                        best = ([x1, y1, x2, y2], e)
    c = best[0]
    for x1 in grid(max(c[0] - 0.1, 0.0), min(c[0] + 0.1, 1.0), 0.02):
        for y1 in grid(c[1] - 0.1, c[1] + 0.1, 0.02):
            for x2 in grid(max(c[2] - 0.1, 0.0), min(c[2] + 0.1, 1.0), 0.02):
                for y2 in grid(c[3] - 0.1, c[3] + 0.1, 0.02):
                    e = err([x1, y1, x2, y2])
                    if e < best[1]:
                        best = ([x1, y1, x2, y2], e)
    return [round(v * 100) / 100 for v in best[0]]


def col(h):
    return "#" + h.lstrip("#").lower()


def bez(e):
    return "cubic-bezier({})".format(", ".join(fmt_num(x) for x in e))


def to_slint(t):
    s = ["// Generated from design/tokens.json (tools/tokens_slint.py preview copy). Do not edit.",
         f"// Theme: {t['name']} (v{t['version']})", "export global Tokens {"]
    for k, v in t["color"].items():
        s.append(f"    out property <color> color-{k}: {col(v)};")
    for k, v in t["radius"].items():
        s.append(f"    out property <length> radius-{k}: {fmt_num(v)}px;")
    for k, v in t["space"].items():
        s.append(f"    out property <length> space-{k}: {fmt_num(v)}px;")
    for k, v in t["font"]["family"].items():
        s.append(f"    out property <string> font-family-{k}: \"{v}\";")
    for k, v in t["font"]["weight"].items():
        s.append(f"    out property <int> font-weight-{k}: {int(v)};")
    for k, v in t["font"]["size"].items():
        s.append(f"    out property <length> font-size-{k}: {fmt_num(v)}px;")
    for k, v in t["font"]["tracking"].items():
        s.append(f"    out property <float> font-tracking-{k}: {fmt_num(v)};")
    for k, v in t["motion"]["duration"].items():
        s.append(f"    out property <duration> duration-{k}: {int(v)}ms;")
    for k, e in t["motion"]["easing"].items():
        s.append(f"    out property <easing> easing-{k}: {bez(e)};")
    for k, sp in t["motion"]["spring"].items():
        st, z = float(sp["stiffness"]), float(sp["damping-ratio"])
        s.append(f"    out property <duration> spring-{k}-duration: {settle_ms(st, z)}ms;")
        s.append(f"    out property <easing> spring-{k}-easing: {bez(fit_bezier(st, z))};")
    for k, sh in (t.get("shadow") or {}).items():
        s.append(f"    out property <length> shadow-{k}-blur: {fmt_num(sh['blur'])}px;")
        s.append(f"    out property <length> shadow-{k}-y: {fmt_num(sh['y'])}px;")
        s.append(f"    out property <color> shadow-{k}-color: {col(sh['color'])};")
    s.append("}")
    return "\n".join(s) + "\n"


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(to_slint(json.loads((ROOT / "design/tokens.json").read_text())))
    print(out)
