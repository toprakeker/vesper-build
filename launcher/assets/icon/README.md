# Vesper app icon

The evening star from the wordmark (four points, concave sides) on a navy tile with an electric-blue glow.
Colours from `design/tokens.json` (`bg-deep`, `dusk`, `accent`, `text`). Our own drawing.

Regenerate everything here with `python3 launcher/assets/icon/make_icons.py` (needs `resvg-py`, `pillow`,
`numpy`).

| File | Use |
|---|---|
| `vesper.svg` | master (full-bleed tile), Linux `hicolor/scalable` |
| `vesper-small.svg` | 16-32 px master: bigger, heavier star, no halo, so it stays crisp at 16 px |
| `vesper-macos.svg` | macOS grid: 824 px tile on a 1024 canvas with a drop shadow |
| `png/vesper-<n>.png` | 16 ... 1024; `vesper-256.png` is the runtime window/taskbar icon (Slint `Window.icon`) |
| `vesper.ico` | embedded into `Vesper.exe` by `crates/ui/build.rs` (16/24/32/48/64 as DIB, 128/256 as PNG) |
| `vesper.icns` | macOS `.app` bundle (`CFBundleIconFile`) |
| `hicolor/` | Linux icon theme layout, used by the AppImage |

The in-game client gets the 512 px PNG as `client/src/main/resources/assets/vesper/icon.png`.
