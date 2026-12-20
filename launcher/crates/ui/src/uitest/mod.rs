//! `vesper --ui-test <dir>`: drives the REAL launcher (the same window, callbacks and Rust logic as a
//! normal start) with synthetic input events, headless, with Slint's software renderer.
//!
//! - Each configuration (window size, scale factor, language, network) runs in its own child
//!   process with a fresh sandbox home: no Modrinth App, no Microsoft account, nothing from the
//!   machine running it (`VESPER_HOME`, `HOME`, `APPDATA`... point into the sandbox).
//! - The network goes to a local mock (`mock.rs`) or is switched off (`VESPER_TEST_NET`).
//! - Steps click, type, press keys, scroll and drag through every page, dialog and state; after
//!   each step the frame is rendered, saved and checked (`probe.rs`): cut-off or overlapping text,
//!   controls outside the window, unnamed controls, WCAG AA contrast. A crawler clicks every
//!   control of the main pages and reports the ones that do nothing (dead controls). Keyboard
//!   steps check Tab focus, Escape and Enter.
//! - `report.md` + `report.json` in `<dir>`; exit code 1 when a check fails that is not in
//!   `uitest-baseline.txt` (known, accepted findings).
//!
//! Options: `--only <config>`, `--config <name>` (child mode), `--no-crawl`, `--shots png|jpg|none`.

mod align;
mod fixes;
mod mock;
mod probe;
mod qa;
mod scenario;

use crate::{AppWindow, Launcher};
use probe::{Finding, Frame, Rect};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, SharedString};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Net {
    Mock,
    Offline,
    ModrinthDown,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub name: &'static str,
    /// Physical pixels.
    pub w: u32,
    pub h: u32,
    pub scale: f32,
    pub lang: &'static str,
    pub net: Net,
    pub walk: Walk,
}

/// Which walk a configuration runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Walk {
    /// Every page and state.
    Full,
    /// The short no-network / service-down walk.
    Errors,
    /// State, refresh, input and install edge cases (`scenario::qa`), plus idle/memory probes.
    Qa,
    /// The QA walk with every answer of the mock delayed (slow network).
    QaSlow,
}

pub const CONFIGS: &[Config] = &[
    Config { name: "1280x800", w: 1280, h: 800, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::Full },
    Config { name: "1920x1080", w: 1920, h: 1080, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::Full },
    Config { name: "1920x1080@150", w: 1920, h: 1080, scale: 1.5, lang: "en", net: Net::Mock, walk: Walk::Full },
    Config { name: "1920x1080@200", w: 1920, h: 1080, scale: 2.0, lang: "en", net: Net::Mock, walk: Walk::Full },
    Config { name: "min-size", w: 0, h: 0, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::Full },
    Config { name: "1366x768@125-tr", w: 1366, h: 768, scale: 1.25, lang: "tr", net: Net::Mock, walk: Walk::Full },
    Config { name: "1280x800-tr", w: 1280, h: 800, scale: 1.0, lang: "tr", net: Net::Mock, walk: Walk::Full },
    Config { name: "offline", w: 1280, h: 800, scale: 1.0, lang: "en", net: Net::Offline, walk: Walk::Errors },
    Config { name: "modrinth-down", w: 1280, h: 800, scale: 1.0, lang: "en", net: Net::ModrinthDown, walk: Walk::Errors },
    // Deep QA walks (2026-12-20): small/large screens, both languages, slow network.
    Config { name: "qa-900x520-tr", w: 0, h: 0, scale: 1.0, lang: "tr", net: Net::Mock, walk: Walk::Qa },
    Config { name: "qa-1280x720", w: 1280, h: 720, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::Qa },
    Config { name: "qa-2560x1440", w: 2560, h: 1440, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::Qa },
    Config { name: "qa-2560x1440@200-tr", w: 2560, h: 1440, scale: 2.0, lang: "tr", net: Net::Mock, walk: Walk::Qa },
    Config { name: "qa-1920x1080@150-tr", w: 1920, h: 1080, scale: 1.5, lang: "tr", net: Net::Mock, walk: Walk::Qa },
    Config { name: "qa-slow", w: 1280, h: 800, scale: 1.0, lang: "en", net: Net::Mock, walk: Walk::QaSlow },
];

// ---------------------------------------------------------------- platform

type Queue = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

struct Proxy(Queue);

impl slint::platform::EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, event: Box<dyn FnOnce() + Send>) -> Result<(), slint::EventLoopError> {
        self.0.lock().unwrap().push(event);
        Ok(())
    }
}

struct TestPlatform {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    queue: Queue,
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        Some(Box::new(Proxy(self.queue.clone())))
    }
}

// ---------------------------------------------------------------- driver

pub struct Ui {
    pub app: AppWindow,
    pub window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    queue: Queue,
    pub cfg: Config,
    pub out: PathBuf,
    pub home: PathBuf,
    pub mock: Option<mock::Mock>,
    pub findings: RefCell<Vec<Finding>>,
    pub shots: RefCell<Vec<String>>,
    pub log: RefCell<Vec<String>>,
    pub step: RefCell<String>,
    pointer: Cell<(f32, f32)>,
    po: std::collections::HashMap<String, String>,
    pub shot_format: String,
    pub crawl: bool,
    pub frame_events: RefCell<Vec<String>>,
}

pub fn ss(s: &str) -> SharedString {
    SharedString::from(s)
}

impl Ui {
    /// Phys size of the current window.
    pub fn phys(&self) -> (u32, u32) {
        let s = self.window.size();
        (s.width, s.height)
    }

    pub fn logical(&self) -> (f32, f32) {
        let (w, h) = self.phys();
        (w as f32 / self.cfg.scale, h as f32 / self.cfg.scale)
    }

    /// Advances the mock clock by `ms`, runs posted closures and timers; gives worker threads real time.
    pub fn pump(&self, ms: u64) {
        let ticks = (ms / 16).max(1);
        for _ in 0..ticks {
            self.clock.set(self.clock.get() + Duration::from_millis(16));
            self.drain();
            slint::platform::update_timers_and_animations();
            std::thread::sleep(Duration::from_micros(600));
        }
        self.drain();
    }

    fn drain(&self) {
        loop {
            let jobs: Vec<_> = std::mem::take(&mut *self.queue.lock().unwrap());
            if jobs.is_empty() {
                break;
            }
            for j in jobs {
                j();
            }
        }
    }

    /// Pumps until `cond` holds (real time `secs` at most). Records a failure on timeout.
    pub fn wait(&self, what: &str, secs: f32, cond: impl Fn(&Ui) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed().as_secs_f32() < secs {
            self.pump(48);
            if cond(self) {
                self.pump(400);
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.fail("timeout", format!("waited {secs} s for: {what}"));
        false
    }

    pub fn settle(&self) {
        self.pump(900);
    }

    pub fn fail(&self, check: &'static str, what: String) {
        self.note("fail", check, what);
    }

    pub fn note(&self, severity: &'static str, check: &'static str, what: String) {
        eprintln!("[{}] {severity} {check}: {what}", self.cfg.name);
        self.findings.borrow_mut().push(Finding { severity, check, step: self.step.borrow().clone(), what, rect: String::new() });
    }

    pub fn l(&self) -> Launcher<'_> {
        self.app.global::<Launcher>()
    }

    /// The UI string for an English source string (Turkish from the bundled .po when the run is Turkish).
    pub fn tr(&self, en: &str) -> String {
        if self.cfg.lang == "tr"
            && let Some(t) = self.po.get(en)
            && !t.is_empty()
        {
            return t.clone();
        }
        en.to_string()
    }

    /// The item tree as it is on screen. Renders first: `if`/`for` sub-trees are only brought up to
    /// date when the window is drawn.
    pub fn tree(&self) -> probe::Tree {
        let _ = self.render();
        probe::walk(&self.app)
    }

    /// Finds an uncovered visible element whose accessible label matches (exact, either language;
    /// a leading `~` means "contains"). Returns the last match in paint order (the topmost).
    pub fn find(&self, label: &str) -> Option<Rect> {
        self.find_in(&self.tree(), label)
    }

    fn find_in(&self, t: &probe::Tree, label: &str) -> Option<Rect> {
        let (contains, raw) = match label.strip_prefix('~') {
            Some(r) => (true, r),
            None => (false, label),
        };
        // Both languages: the launcher may not run in the language the configuration asked for.
        let wants = [raw.to_string(), self.po.get(raw).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| raw.to_string())];
        let sc = probe::scrim(t);
        let hits: Vec<usize> = t
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                !n.label.is_empty()
                    && n.vis.area() > 1.0
                    && n.opacity > 0.5
                    && !probe::covered(t, sc, *i)
                    && wants.iter().any(|w| if contains { w.split("{}").filter(|s| !s.is_empty()).all(|part| n.label.contains(part)) } else { n.label == *w })
            })
            .map(|(i, _)| i)
            .collect();
        // With a dialog or popup open, its own controls win over same-named ones in the title bar.
        let modal = sc.and_then(|s| t.nodes[s].parent);
        let in_modal = hits.iter().rev().find(|&&i| t.nodes[i].popup || modal.is_some_and(|m| probe::is_ancestor(t, m, i)));
        in_modal.or(hits.last()).map(|&i| t.nodes[i].vis)
    }

    /// Clicks a control with this label below the title bar (page tabs share names with the
    /// top-bar navigation, e.g. "Mods").
    pub fn click_in_page(&self, label: &str) -> bool {
        let t = self.tree();
        let bar = 90.0;
        let sc = probe::scrim(&t);
        let want = [label.to_string(), self.tr(label), self.po.get(label).cloned().unwrap_or_default()];
        let hit = t
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.rect.y > bar && n.vis.area() > 1.0 && !probe::covered(&t, sc, *i) && n.is_control() && want.iter().any(|w| !w.is_empty() && n.label == *w))
            .map(|(_, n)| n.vis)
            .next_back();
        match hit {
            Some(r) => {
                let (x, y) = r.center();
                self.click_xy(x, y);
                true
            }
            None => {
                self.fail("missing-control", format!("no visible in-page control \"{label}\""));
                false
            }
        }
    }

    #[allow(dead_code)]
    pub fn has(&self, label: &str) -> bool {
        self.find(label).is_some()
    }

    fn dispatch(&self, e: WindowEvent) {
        self.app.window().dispatch_event(e);
    }

    pub fn move_to(&self, x: f32, y: f32) {
        self.pointer.set((x, y));
        self.dispatch(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
    }

    pub fn click_xy(&self, x: f32, y: f32) {
        self.move_to(x, y);
        self.pump(32);
        let p = LogicalPosition::new(x, y);
        self.dispatch(WindowEvent::PointerPressed { position: p, button: PointerEventButton::Left });
        self.pump(48);
        self.dispatch(WindowEvent::PointerReleased { position: p, button: PointerEventButton::Left });
        self.pump(32);
    }

    /// Clicks the control with this label; records a failure when it is not on screen.
    pub fn click(&self, label: &str) -> bool {
        match self.find(label) {
            Some(r) => {
                let (x, y) = r.center();
                self.click_xy(x, y);
                self.log.borrow_mut().push(format!("click {label}"));
                true
            }
            None => {
                self.fail("missing-control", format!("no visible control \"{label}\" ({})", self.tr(label.trim_start_matches('~'))));
                false
            }
        }
    }

    /// x of the settings sidebar (for scrolling it).
    pub fn cfg_side_x(&self) -> f32 {
        let (w, _) = self.logical();
        (w * 0.04).max(40.0) + 110.0
    }

    /// Clicks the remove (trash) button of a content row.
    pub fn click_remove(&self, title: &str) -> bool {
        let label = self.po.get("Remove {}").filter(|t| !t.is_empty()).map(|t| t.replace("{}", title));
        if let Some(r) = self.find(&format!("Remove {title}")).or_else(|| label.and_then(|l| self.find(&l))) {
            let (x, y) = r.center();
            self.click_xy(x, y);
            true
        } else {
            self.fail("missing-control", format!("no remove button for {title}"));
            false
        }
    }

    pub fn hover(&self, label: &str) -> bool {
        match self.find(label) {
            Some(r) => {
                let (x, y) = r.center();
                self.move_to(x, y);
                self.pump(400);
                true
            }
            None => false,
        }
    }

    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        self.move_to(from.0, from.1);
        let p = LogicalPosition::new(from.0, from.1);
        self.dispatch(WindowEvent::PointerPressed { position: p, button: PointerEventButton::Left });
        for i in 1..=12 {
            let f = i as f32 / 12.0;
            self.move_to(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            self.pump(16);
        }
        self.dispatch(WindowEvent::PointerReleased { position: LogicalPosition::new(to.0, to.1), button: PointerEventButton::Left });
        self.pump(100);
    }

    pub fn scroll_at(&self, x: f32, y: f32, dy: f32) {
        self.move_to(x, y);
        self.dispatch(WindowEvent::PointerScrolled { position: LogicalPosition::new(x, y), delta_x: 0.0, delta_y: dy });
        self.pump(300);
    }

    pub fn key(&self, k: slint::platform::Key) {
        let t: SharedString = k.into();
        self.dispatch(WindowEvent::KeyPressed { text: t.clone() });
        self.dispatch(WindowEvent::KeyReleased { text: t });
        self.pump(64);
    }

    pub fn chord(&self, modifier: slint::platform::Key, ch: &str) {
        let m: SharedString = modifier.into();
        self.dispatch(WindowEvent::KeyPressed { text: m.clone() });
        self.dispatch(WindowEvent::KeyPressed { text: ss(ch) });
        self.dispatch(WindowEvent::KeyReleased { text: ss(ch) });
        self.dispatch(WindowEvent::KeyReleased { text: m });
        self.pump(64);
    }

    pub fn type_text(&self, s: &str) {
        for c in s.chars() {
            let t = SharedString::from(c.to_string().as_str());
            self.dispatch(WindowEvent::KeyPressed { text: t.clone() });
            self.dispatch(WindowEvent::KeyReleased { text: t });
        }
        self.pump(64);
    }

    /// Empties the focused text field (End, then Backspace per character).
    pub fn clear_field(&self, len: usize) {
        self.key(slint::platform::Key::End);
        for _ in 0..len {
            let t: SharedString = slint::platform::Key::Backspace.into();
            self.dispatch(WindowEvent::KeyPressed { text: t.clone() });
            self.dispatch(WindowEvent::KeyReleased { text: t });
        }
        self.pump(64);
    }

    pub fn resize_logical(&self, w: f32, h: f32) {
        let s = self.cfg.scale;
        self.window.set_size(slint::PhysicalSize::new((w * s).round() as u32, (h * s).round() as u32));
        self.pump(700);
    }

    pub fn render(&self) -> Vec<slint::Rgb8Pixel> {
        let (w, h) = self.phys();
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        buf
    }

    /// Renders, saves and checks the current state.
    pub fn snap(&self, name: &str) {
        *self.step.borrow_mut() = name.to_string();
        self.pump(200);
        let buf = self.render();
        let (w, h) = self.phys();
        let t = self.tree();
        let frame = Frame { px: &buf, w: w as usize, h: h as usize, scale: self.cfg.scale };
        let mut found = probe::check(&t, &frame, name);
        found.extend(align::check(&t, &frame, name));
        let fails = found.iter().filter(|f| f.severity == "fail").count();
        if fails > 0 {
            eprintln!("[{}] {name}: {fails} failing checks", self.cfg.name);
        }
        self.findings.borrow_mut().extend(found);
        self.save(name, &buf, w, h);
        self.shots.borrow_mut().push(name.to_string());
    }

    pub fn save(&self, name: &str, buf: &[slint::Rgb8Pixel], w: u32, h: u32) {
        if self.shot_format == "none" {
            return;
        }
        let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let Some(img) = image::RgbImage::from_raw(w, h, bytes) else { return };
        let dir = self.out.join("shots");
        let _ = std::fs::create_dir_all(&dir);
        let r = if self.shot_format == "png" {
            img.save(dir.join(format!("{name}.png")))
        } else {
            let f = std::fs::File::create(dir.join(format!("{name}.jpg")));
            match f {
                Ok(f) => {
                    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 82);
                    enc.encode_image(&img)
                }
                Err(e) => Err(image::ImageError::IoError(e)),
            }
        };
        if let Err(e) = r {
            eprintln!("save {name}: {e}");
        }
    }

    /// Everything the dead-control crawler compares before/after a click.
    pub fn state_key(&self) -> String {
        let l = self.l();
        format!(
            "p{} s{} b{} r{} o{} i{} m{} d{} busy{} tab{} sel{} n{} t{} {} {} {}",
            self.app.get_page(),
            self.app.get_settings_section(),
            l.get_browser_open(),
            l.get_review_open(),
            l.get_onboarding_open(),
            l.get_import_open(),
            l.get_msa_open(),
            l.get_dialog(),
            l.get_busy(),
            l.get_content_tab(),
            l.get_selected(),
            slint::Model::row_count(&l.get_instances()),
            self.app.get_toast_visible(),
            self.app.get_version_menu_open(),
            crate::system::side_effects().len(),
            self.frame_events.borrow().len(),
        )
    }
}

fn parse_po(src: &str) -> std::collections::HashMap<String, String> {
    let mut m = std::collections::HashMap::new();
    let mut id: Option<String> = None;
    let mut cur = String::new();
    let mut in_str = false;
    let unq = |s: &str| -> String {
        let s = s.trim();
        let s = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
        s.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\")
    };
    for line in src.lines() {
        if let Some(r) = line.strip_prefix("msgid ") {
            if in_str && let Some(i) = id.take() {
                m.insert(i, std::mem::take(&mut cur));
            }
            id = Some(unq(r));
            in_str = false;
        } else if let Some(r) = line.strip_prefix("msgstr ") {
            cur = unq(r);
            in_str = true;
        } else if line.starts_with('"') {
            if in_str {
                cur.push_str(&unq(line));
            } else if let Some(i) = id.as_mut() {
                i.push_str(&unq(line));
            }
        } else if line.trim().is_empty() && in_str {
            if let Some(i) = id.take() {
                m.insert(i, std::mem::take(&mut cur));
            }
            in_str = false;
        }
    }
    if in_str && let Some(i) = id.take() {
        m.insert(i, cur);
    }
    m
}

// ---------------------------------------------------------------- child: one configuration

#[allow(unsafe_code)]
fn sandbox_env(home: &Path, cfg: &Config, mock: Option<&str>) {
    let sub = |s: &str| {
        let p = home.join(s);
        let _ = std::fs::create_dir_all(&p);
        p
    };
    // SAFETY: single-threaded at this point (no worker threads or UI yet).
    unsafe {
        std::env::set_var("VESPER_HOME", sub("vesper"));
        std::env::set_var("HOME", sub("user"));
        std::env::set_var("USERPROFILE", sub("user"));
        std::env::set_var("APPDATA", sub("user/AppData/Roaming"));
        std::env::set_var("LOCALAPPDATA", sub("user/AppData/Local"));
        std::env::set_var("XDG_CONFIG_HOME", sub("user/.config"));
        std::env::set_var("XDG_DATA_HOME", sub("user/.local/share"));
        std::env::set_var("XDG_CACHE_HOME", sub("user/.cache"));
        std::env::set_var("VESPER_SECRET_STORE", "file");
        let locale = if cfg.lang == "tr" { "tr_TR.UTF-8" } else { "en_US.UTF-8" };
        std::env::set_var("LANG", locale);
        std::env::set_var("LC_ALL", locale);
        std::env::set_var("VESPER_TEST_LANG", cfg.lang);
        match cfg.net {
            Net::Offline => std::env::set_var("VESPER_TEST_NET", "offline"),
            _ => std::env::set_var("VESPER_TEST_NET", mock.unwrap_or("offline")),
        }
    }
}

fn run_child(out: &Path, cfg: Config, shots: &str, crawl: bool) -> Result<(), Box<dyn std::error::Error>> {
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out)?;
    let home = out.join("home");
    let mock = if cfg.net == Net::Offline { None } else { Some(mock::Mock::start()) };
    if let Some(m) = &mock
        && cfg.net == Net::ModrinthDown
    {
        m.state.modrinth_down.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(m) = &mock
        && matches!(cfg.walk, Walk::Qa | Walk::QaSlow)
    {
        // Set before the launcher starts: its quiet start-up update check sees a newer release.
        m.state.update_available.store(true, std::sync::atomic::Ordering::Relaxed);
        if cfg.walk == Walk::QaSlow {
            m.state.delay_ms.store(700, std::sync::atomic::Ordering::Relaxed);
        }
    }
    sandbox_env(&home, &cfg, mock.as_ref().map(|m| m.base.as_str()));
    crate::system::record_side_effects();

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    let queue: Queue = Arc::default();
    slint::platform::set_platform(Box::new(TestPlatform { window: window.clone(), clock: clock.clone(), queue: queue.clone() }))
        .map_err(|e| format!("set_platform: {e:?}"))?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: cfg.scale });

    let app = AppWindow::new()?;
    // Physical size: the configured screen, or the window's own minimum size.
    let (pw, ph) = if cfg.w == 0 {
        let wi = i_slint_core::window::WindowInner::from_pub(app.window());
        let c = wi.component();
        let h = vtable::VRc::borrow_pin(&c).as_ref().layout_info(i_slint_core::layout::Orientation::Horizontal);
        let v = vtable::VRc::borrow_pin(&c).as_ref().layout_info(i_slint_core::layout::Orientation::Vertical);
        ((h.min * cfg.scale).ceil() as u32, (v.min * cfg.scale).ceil() as u32)
    } else {
        (cfg.w, cfg.h)
    };
    window.set_size(slint::PhysicalSize::new(pw, ph));
    app.set_launcher_version(env!("CARGO_PKG_VERSION").into());
    let frame_events: Rc<RefCell<Vec<String>>> = Rc::default();
    {
        let fe = frame_events.clone();
        app.on_minimize_window(move || fe.borrow_mut().push("minimize".into()));
        let fe = frame_events.clone();
        app.on_toggle_maximize_window(move || fe.borrow_mut().push("maximize".into()));
        let fe = frame_events.clone();
        app.on_close_window(move || fe.borrow_mut().push("close".into()));
    }
    crate::callbacks::setup(&app)?;
    app.show()?;

    let ui = Ui {
        app,
        window,
        clock,
        queue,
        cfg,
        out: out.to_path_buf(),
        home,
        mock,
        findings: RefCell::default(),
        shots: RefCell::default(),
        log: RefCell::default(),
        step: RefCell::new("start".into()),
        pointer: Cell::new((0.0, 0.0)),
        po: parse_po(include_str!("../../translations/tr/LC_MESSAGES/vesper.po")),
        shot_format: shots.to_string(),
        crawl,
        frame_events: RefCell::default(),
    };
    // Window-control clicks land in `frame_events` (the real ones need a desktop window).
    let fe2 = frame_events.clone();
    let started = Instant::now();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match cfg.walk {
            Walk::Full => scenario::full(&ui, &fe2),
            Walk::Errors => scenario::errors(&ui),
            Walk::Qa | Walk::QaSlow => qa::run(&ui),
        }
    }));
    if let Err(p) = result {
        let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        ui.fail("panic", format!("scenario panicked: {msg}"));
    }
    let findings: Vec<_> = ui.findings.borrow().iter().map(|f| f.json()).collect();
    let report = serde_json::json!({
        "config": cfg.name,
        "size": [pw, ph],
        "scale": cfg.scale,
        "lang": cfg.lang,
        "seconds": started.elapsed().as_secs(),
        "shots": *ui.shots.borrow(),
        "findings": findings,
        "side_effects": crate::system::side_effects(),
        "window_controls": *frame_events.borrow(),
        "requests": ui.mock.as_ref().map(|m| m.state.requests.lock().unwrap().len()).unwrap_or(0),
    });
    std::fs::write(out.join("report.json"), serde_json::to_vec_pretty(&report)?)?;
    let _ = std::fs::remove_dir_all(out.join("home"));
    ui.app.hide()?;
    Ok(())
}

// ---------------------------------------------------------------- parent: all configurations + report

fn baseline(dir: &Path) -> Vec<String> {
    let mut v = Vec::new();
    for p in [dir.join("uitest-baseline.txt"), PathBuf::from("uitest-baseline.txt")] {
        if let Ok(s) = std::fs::read_to_string(p) {
            v.extend(s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from));
        }
    }
    v
}

pub fn run(args: &[String]) -> i32 {
    let i = args.iter().position(|a| a == "--ui-test").unwrap_or(0);
    let dir = args.get(i + 1).filter(|a| !a.starts_with("--")).map(PathBuf::from).unwrap_or_else(|| "ui-test".into());
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|j| args.get(j + 1)).cloned();
    let shots = opt("--shots").unwrap_or_else(|| "jpg".into());
    let crawl = !args.iter().any(|a| a == "--no-crawl");
    if let Some(name) = opt("--config") {
        let Some(cfg) = CONFIGS.iter().find(|c| c.name == name).copied() else {
            eprintln!("unknown config {name}");
            return 2;
        };
        return match run_child(&dir.join(cfg.name), cfg, &shots, crawl) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("ui-test {name}: {e}");
                3
            }
        };
    }
    let only: Vec<String> = opt("--only").map(|s| s.split(',').map(String::from).collect()).unwrap_or_default();
    let base = baseline(&dir);
    let exe = std::env::current_exe().expect("current exe");
    let _ = std::fs::create_dir_all(&dir);
    let mut md = String::from("# Vesper launcher UI test\n\nReal input events (pointer, keys, scroll, drag) on the real window, headless (software renderer).\n\n");
    let mut all = Vec::new();
    let mut failing = 0usize;
    let mut crashed = Vec::new();
    for cfg in CONFIGS.iter().filter(|c| only.is_empty() || only.iter().any(|o| o == c.name)) {
        eprintln!("== {} ==", cfg.name);
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(["--ui-test", &dir.display().to_string(), "--config", cfg.name, "--shots", &shots]);
        if !crawl {
            cmd.arg("--no-crawl");
        }
        let status = cmd.status();
        let ok = status.as_ref().is_ok_and(|s| s.success());
        let rep: serde_json::Value = std::fs::read(dir.join(cfg.name).join("report.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !ok || rep.is_null() {
            crashed.push(cfg.name.to_string());
        }
        let findings = rep["findings"].as_array().cloned().unwrap_or_default();
        let mut by: std::collections::BTreeMap<String, usize> = Default::default();
        let mut new_fails = Vec::new();
        for f in &findings {
            let sev = f["severity"].as_str().unwrap_or("");
            *by.entry(format!("{sev}/{}", f["check"].as_str().unwrap_or(""))).or_default() += 1;
            if sev == "fail" {
                let key = format!("{} | {}", f["check"].as_str().unwrap_or(""), f["what"].as_str().unwrap_or(""));
                if !base.iter().any(|b| key.contains(b.as_str())) {
                    new_fails.push(format!("{} @ {}", key, f["step"].as_str().unwrap_or("")));
                }
            }
        }
        failing += new_fails.len();
        md.push_str(&format!(
            "## {} ({}x{} @ {}x, {})\n\n{} states, {} s. Findings: {}\n\n",
            cfg.name,
            rep["size"][0],
            rep["size"][1],
            cfg.scale,
            cfg.lang,
            rep["shots"].as_array().map(|a| a.len()).unwrap_or(0),
            rep["seconds"],
            if by.is_empty() { "none".to_string() } else { by.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ") }
        ));
        for f in new_fails.iter().take(200) {
            md.push_str(&format!("- FAIL {f}\n"));
        }
        if !new_fails.is_empty() {
            md.push('\n');
        }
        all.push(rep);
    }
    if !crashed.is_empty() {
        md.push_str(&format!("\n**Runs that crashed or wrote no report: {}**\n", crashed.join(", ")));
    }
    md.push_str(&format!("\nNew failing checks (not in uitest-baseline.txt): {failing}\n"));
    let _ = std::fs::write(dir.join("report.md"), &md);
    let _ = std::fs::write(dir.join("report.json"), serde_json::to_vec_pretty(&serde_json::Value::Array(all)).unwrap_or_default());
    println!("{md}");
    if failing > 0 || !crashed.is_empty() { 1 } else { 0 }
}
