# Vesper launcher

Native Rust + Slint. No web view. Windows x64, macOS arm64, Linux x64.

```
launcher/
  crates/core    vesper-core   paths per OS, platform names, Mojang rules, version manifest + version JSON,
                               Fabric profile merge, Java runtime manifest lookup, metadata HTTP client
                               (ureq, trait-based), launch command builder, redacting AccessToken
  crates/auth    vesper-auth   Microsoft device-code sign-in (msa/), secure token store (store.rs),
                               account list + silent refresh (accounts.rs); read-only Modrinth App reader
                               + auto-refresh via the Modrinth App
  crates/mods    vesper-mods   Modrinth API, dependency resolver, install/uninstall/updates, fabric.mod.json
                               checks, .mrpack, onboarding presets (see docs/LAUNCHER-PHASE2.md)
  crates/tokens  vesper-tokens design/tokens.json -> Slint global + Kotlin object, spring maths
  crates/ui      vesper        the app: src/ (Rust: account, mods state, screenshots), ui/ (Slint)
```

## UI (OneClient-style, see design/references/LAUNCHER-STYLE-NOTES.md)

```
crates/ui/ui/
  app.slint      shell: per-instance artwork backdrop (cross-fades), top bar, page transitions, toast
  home.slint     Home: poster hero + Play + instance selector, news panel, instance shelf
  instances.slint / content.slint / settings.slint / browser.slint   Instances, Mods (+ log), Settings, Modrinth browser
  state.slint    Launcher global (state + callbacks shared with Rust), Theme
  account.slint  Accounts page (switcher) + Microsoft sign-in dialog
  widgets.slint  Glass panel, Play/secondary/icon buttons, chips, toggle, skeleton, avatar, nav link
  icons.slint    Lucide line icons as path data (tools/gen_icons.py) + our star mark
  data.slint     structs shared with Rust
  art/           our own generated voxel key art (+ blurred copies for frosted glass)
  fonts/         Poppins (display) + Inter (UI), SIL OFL
```

Pages slide and cross-fade on the critically damped `page` spring; buttons and cards use the
`hover`/`playful`/`press` springs from the tokens.

## Build and verify

GitHub Actions only (`.github/workflows/build.yml`): tests, release builds for all three OSes, packaging,
and on Linux `vesper --screenshot` renders every page and state at 1280x800 and 1920x1080 with the
software renderer (artifact `vesper-screenshots`). Do not build on the Pi.

```
gh run download <run-id> -R toprakeker/vesper -n vesper-screenshots -D /tmp/shots
```

Fast UI loop without a Rust build (Python Slint, compile check + Xvfb snapshots):

```
python3 -m venv .venv && .venv/bin/pip install slint
.venv/bin/python tools/slint_preview.py /tmp/prev --check
env -u WAYLAND_DISPLAY SLINT_BACKEND=winit-software xvfb-run -s "-screen 0 1920x1080x24" \
  .venv/bin/python tools/slint_preview.py /tmp/prev home mods
```

Locally on a desktop: `cargo run -p vesper`. Headless screenshots: `vesper --screenshot <dir>`.

### UI test (`vesper --ui-test <dir>`, `crates/ui/src/uitest`)

Drives the real window (same callbacks and Rust logic as a normal start) with synthetic pointer, key,
wheel and drag events through every page, dialog and state, as a fresh user (sandbox home: no Modrinth
App, no Microsoft account; the network goes to a local mock of Modrinth/Mojang/Microsoft/GitHub, or is
off). Nine configurations: 1280x800, 1920x1080, 1920x1080 at 150 % and 200 %, the minimum window size,
1366x768 at 125 % in Turkish, 1280x800 in Turkish, offline, Modrinth down. After every step the frame is
rendered and checked: text cut off / overlapping / clipped by its container, controls outside the window
or overlapping, unnamed controls, WCAG AA contrast (text colour against the rendered background), small
targets; a crawler clicks every control and reports the ones without a visible effect; keyboard steps
check Tab focus + focus ring, Escape and Enter. `report.md` / `report.json` + a screenshot per state.
Exit code 1 on a failing check that is not in `launcher/uitest-baseline.txt` (accepted findings).
CI job `ui-test` runs it on every push (artifact `vesper-ui-test`). On the build PC:
`tools/uitest-remote.sh <name> [--only 1280x800,min-size] [--no-crawl]`.

Linux build deps: `libfontconfig1-dev` (or a pkg-config shim pointing at `libfontconfig.so.1`, see
`tools/remote-build.sh`). Tests use recorded fixtures in `crates/core/tests/fixtures` and never touch the network.
