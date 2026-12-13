//! Play: login (auto-refresh via the Modrinth App), first-launch picker, default content, game
//! install with progress, launch, live log, window behaviour, play time and the crash assistant.

use crate::app::{self, RunningGame, Shared, post, set_busy, ss, toast};
use crate::engine::{self, Engine};
use crate::i18n::t;
use crate::{AppWindow, Launcher, LogLine, tf};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vesper_auth::refresh::Stage;
use vesper_core::install::{Step, overall_fraction};
use vesper_core::run::{GameEvent, Redactor};
use vesper_core::settings::LaunchBehaviour;

pub fn level_of(line: &str) -> i32 {
    if line.contains("/ERROR]") || line.contains("/FATAL]") || line.starts_with("Exception") || line.starts_with("\tat ") || line.starts_with("Caused by") {
        2
    } else if line.contains("/WARN]") {
        1
    } else {
        0
    }
}

/// Rebuilds the visible log from the state (filter + level), newest 1500 lines.
pub fn push_log(app: &AppWindow, st: &app::State) {
    let l = app.global::<Launcher>();
    let q = l.get_log_filter().to_lowercase();
    let min = l.get_log_level();
    let lines: Vec<LogLine> = st
        .log
        .iter()
        .filter(|(_, lvl)| match min {
            1 => *lvl >= 1,
            2 => *lvl == 2,
            _ => true,
        })
        .filter(|(s, _)| q.is_empty() || s.to_lowercase().contains(&q))
        .rev()
        .take(1500)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|(s, lvl)| LogLine { text: ss(s), level: *lvl })
        .collect();
    l.set_log_lines(ModelRc::new(VecModel::from(lines)));
}

pub fn launcher_line(st: &mut app::State, s: String) {
    st.log.push((format!("[Vesper] {s}"), 3));
}

/// Entry point for the Play button (and Ctrl+Enter, and quick join).
pub fn play(app: &AppWindow, shared: &Shared, quick_join: Option<String>) {
    let weak = app.as_weak();
    let mut st = shared.borrow_mut();
    if st.game.is_some() || app.global::<Launcher>().get_busy() {
        return;
    }
    let Some(inst) = st.current().cloned() else { return };
    // First launch of this instance: show the picker first, continue afterwards.
    if !inst.config.onboarded {
        st.play_after_onboarding = true;
        st.quick_join_pending = quick_join;
        drop(st);
        crate::content::open_onboarding(app, shared);
        return;
    }
    let auto_refresh = st.engine.settings.auto_refresh_login;
    let engine = st.engine.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    st.cancel = Some(cancel.clone());
    st.log.clear();
    launcher_line(&mut st, tf!("Starting {}", "{} başlatılıyor", inst.config.name));
    if st.engine.settings.open_log_on_launch {
        app.global::<Launcher>().set_content_tab(5);
        app.set_page(2);
    }
    push_log(app, &st);
    drop(st);
    app.set_launching(true);
    app.set_launch_progress(0.02);
    set_busy(app, t("Preparing", "Hazırlanıyor"), t("Checking your login", "Giriş kontrol ediliyor"), 0.02, true);

    let shared_lines = shared.borrow().pending_lines.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = run_play(&weak2, engine, inst, auto_refresh, quick_join, cancel, shared_lines);
        post(&weak2, move |app| finished_preparing(app, result));
    });
}

struct Started {
    handle: vesper_core::run::GameHandle,
    instance_id: String,
    started: i64,
    cmd_display: String,
    signals: Arc<WindowSignals>,
}

/// What the game log has told us so far about its window (set from the log reader thread).
#[derive(Default)]
pub struct WindowSignals {
    /// LWJGL/OpenGL backend initialised: the window exists.
    pub window_line: AtomicBool,
    /// Later fallbacks: sound engine started, title screen reached.
    pub late_line: AtomicBool,
}

/// Lines that mean the game window has been created.
pub fn is_window_line(l: &str) -> bool {
    l.contains("Backend library: LWJGL") || l.contains("Created: ") && l.contains("textures/atlas/") || l.contains("GL Caps:")
}

/// Later lines: the window certainly exists by now.
pub fn is_late_line(l: &str) -> bool {
    l.contains("Sound engine started") || vesper_core::run::is_title_screen_line(l)
}

/// How long the launcher waits for the game window before applying the launch behaviour anyway.
pub const WINDOW_TIMEOUT: Duration = Duration::from_secs(120);

/// Decides whether the launcher may step back (minimise/close): the game window is up.
/// `visible_window` is the Windows EnumWindows check (always false elsewhere).
pub fn window_ready(visible_window: bool, signals: &WindowSignals, waited: Duration, on_windows: bool) -> bool {
    let window_line = signals.window_line.load(Ordering::Relaxed);
    let late = signals.late_line.load(Ordering::Relaxed);
    if waited >= WINDOW_TIMEOUT || late {
        return true;
    }
    if on_windows {
        // The window must actually be on screen; the log line alone can come a moment early.
        visible_window
    } else {
        // No window enumeration here: the backend line plus a short grace period.
        window_line && waited >= Duration::from_secs(2)
    }
}

fn progress(weak: &slint::Weak<AppWindow>, title: String, detail: String, fraction: f32) {
    post(weak, move |app| {
        set_busy(app, &title, &detail, fraction, true);
        app.set_launch_progress(fraction);
        app.set_status_text(app::ss(format!("{title} · {detail}")));
    });
}

fn run_play(
    weak: &slint::Weak<AppWindow>,
    engine: Engine,
    mut inst: vesper_core::instance::Instance,
    auto_refresh: bool,
    quick_join: Option<String>,
    cancel: Arc<AtomicBool>,
    lines: Arc<Mutex<Vec<String>>>,
) -> Result<Started, String> {
    // 1. Login
    let account = engine::account_for_play(auto_refresh, &|stage| {
        let detail = match stage {
            Stage::ClosingRunningApp => t("Restarting the Modrinth App to renew your login", "Girişi yenilemek için Modrinth App yeniden başlatılıyor").to_string(),
            Stage::StartingApp => t("Opening the Modrinth App minimised to renew your login", "Girişi yenilemek için Modrinth App küçültülmüş açılıyor").to_string(),
            Stage::Waiting { waited_secs } => tf!("Waiting for the Modrinth App to renew the login ({} s)", "Modrinth App'in girişi yenilemesi bekleniyor ({} sn)", waited_secs),
            Stage::ClosingApp => t("Login renewed, closing the Modrinth App", "Giriş yenilendi, Modrinth App kapatılıyor").to_string(),
        };
        progress(weak, t("Refreshing login", "Giriş yenileniyor").into(), detail, 0.02);
    })?;
    let token_copy = vesper_core::secret::AccessToken::new(account.access_token.expose().to_owned());
    let username = account.username.clone();
    if cancel.load(Ordering::Relaxed) {
        return Err(t("Cancelled", "İptal edildi").into());
    }

    // 2. Default content on the first Play.
    if !Engine::template_done(&inst) {
        progress(weak, t("Setting up the instance", "Profil hazırlanıyor").into(), t("Resolving Fabric API, PolyCompose and Vesper", "Fabric API, PolyCompose ve Vesper çözümleniyor").into(), 0.03);
        let (plan, notes) = engine.template_plan(&inst, &[])?;
        for n in notes {
            lines.lock().map(|mut l| l.push(format!("[Vesper] {n}"))).ok();
        }
        if !plan.ok() {
            return Err(plan.conflicts.join("\n"));
        }
        let w = weak.clone();
        engine.apply_plan(&inst, &plan, &cancel, &move |p| {
            progress(&w, t("Installing mods", "Modlar kuruluyor").into(), tf!("{} of {} files", "{} / {} dosya", p.done_files, p.total_files), 0.03 + 0.05 * p.fraction());
        })?;
        Engine::mark_template_done(&inst);
    }
    // Existing instances: bring the Vesper client jar up to the launcher's version.
    if let Some(note) = Engine::ensure_client_current(&inst) {
        lines.lock().map(|mut l| l.push(format!("[Vesper] {note}"))).ok();
    }

    // 3. Game files + Java
    let w = weak.clone();
    let last = Mutex::new(0u32);
    let prepared = engine.prepare(&mut inst, &cancel, &move |step, p| {
        let f = 0.08 + 0.9 * overall_fraction(step, &p);
        let pct = (f * 1000.0) as u32;
        if let Ok(mut l) = last.lock() {
            if pct == *l {
                return;
            }
            *l = pct;
        }
        let title = match step {
            Step::Metadata => t("Checking versions", "Sürümler kontrol ediliyor"),
            Step::Game => t("Downloading Minecraft", "Minecraft indiriliyor"),
            Step::Assets => t("Downloading assets", "Oyun dosyaları indiriliyor"),
            Step::Java => t("Downloading Java", "Java indiriliyor"),
        };
        progress(&w, title.into(), tf!("{} of {} files", "{} / {} dosya", p.done_files, p.total_files), f);
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err(t("Cancelled", "İptal edildi").into());
    }

    // 4. Pre-launch hook
    let env: Vec<(String, String)> = inst.config.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    if !inst.config.pre_launch.trim().is_empty() {
        progress(weak, t("Running the pre-launch command", "Başlatma öncesi komut çalışıyor").into(), inst.config.pre_launch.clone(), 0.99);
        match vesper_core::run::run_hook(&inst.config.pre_launch, &inst.dirs.game(), &env, Duration::from_secs(60)) {
            Ok(0) => {}
            Ok(code) => return Err(tf!("The pre-launch command failed (exit {})", "Başlatma öncesi komut başarısız (çıkış {})", code)),
            Err(e) => return Err(e.to_string()),
        }
    }

    // 5. Launch
    let cmd = engine.launch_command(&inst, &prepared, account.into_launch_auth(), quick_join)?;
    let cmd_display = cmd.to_string();
    let mut command = cmd.to_command();
    command.envs(env);
    let log_path = engine::game_log_path(&engine.dirs, &inst);
    let home = directories::BaseDirs::new().map(|b| b.home_dir().display().to_string()).unwrap_or_default();
    let redactor = Redactor::new(Some(&token_copy)).hide(&home, "~");
    let _ = username;
    let wk = weak.clone();
    let sink_lines = lines.clone();
    let signals = Arc::new(WindowSignals::default());
    let sig = signals.clone();
    let handle = vesper_core::run::spawn(command, &log_path, redactor, Arc::new(move |e| match e {
        GameEvent::Line(l) => {
            if is_window_line(&l) {
                sig.window_line.store(true, Ordering::Relaxed);
            }
            if is_late_line(&l) {
                sig.late_line.store(true, Ordering::Relaxed);
            }
            if let Ok(mut v) = sink_lines.lock() {
                v.push(l);
            }
        }
        GameEvent::TitleScreen => post(&wk, |app| {
            app.global::<Launcher>().set_game_status(ss(t("Minecraft is running", "Minecraft çalışıyor")));
        }),
        GameEvent::Exited { code, killed } => post(&wk, move |app| {
            crate::SHARED.with(|s| {
                if let Some(shared) = s.borrow().clone() {
                    game_exited(app, &shared, code, killed);
                }
            })
        }),
    }))
    .map_err(|e| e.to_string())?;
    Ok(Started { handle, instance_id: inst.id.clone(), started: vesper_core::now_unix(), cmd_display, signals })
}

fn finished_preparing(app: &AppWindow, result: Result<Started, String>) {
    crate::load_account_async(app, true);
    crate::SHARED.with(|s| {
        let Some(shared) = s.borrow().clone() else { return };
        let mut st = shared.borrow_mut();
        st.cancel = None;
        match result {
            Ok(started) => {
                launcher_line(&mut st, started.cmd_display.clone());
                let pid = started.handle.pid;
                let signals = started.signals.clone();
                st.game = Some(RunningGame { handle: started.handle, instance_id: started.instance_id, started: started.started });
                st.reload_instances();
                app::push_instances(app, &st);
                let l = app.global::<Launcher>();
                l.set_game_running(true);
                l.set_game_status(ss(t("Minecraft is starting", "Minecraft açılıyor")));
                push_log(app, &st);
                start_log_pump(app);
                let behaviour = st.engine.settings.launch_behaviour;
                drop(st);
                // Stay visible with progress until the game window is really there; only then
                // minimise/close (pressing Play must never make everything disappear).
                set_busy(app, t("Starting Minecraft", "Minecraft açılıyor"), t("Waiting for the game window", "Oyun penceresi bekleniyor"), 0.99, false);
                app.set_launching(true);
                app.set_launch_progress(0.99);
                wait_for_window(app, pid, signals, behaviour);
            }
            Err(e) => {
                crate::app::clear_busy(app);
                launcher_line(&mut st, e.clone());
                push_log(app, &st);
                toast(app, 1, t("Could not start the game", "Oyun başlatılamadı"), &e);
            }
        }
    });
}

thread_local! {
    static WINDOW_TIMER: slint::Timer = slint::Timer::default();
}

/// Polls (400 ms) for the game window, then applies the launch behaviour once.
fn wait_for_window(app: &AppWindow, pid: u32, signals: Arc<WindowSignals>, behaviour: LaunchBehaviour) {
    let weak = app.as_weak();
    let since = std::time::Instant::now();
    WINDOW_TIMER.with(|tm| {
        tm.start(slint::TimerMode::Repeated, Duration::from_millis(400), move || {
            let Some(app) = weak.upgrade() else { return };
            let running = crate::SHARED.with(|s| s.borrow().as_ref().is_some_and(|sh| sh.borrow().game.is_some()));
            if !running {
                WINDOW_TIMER.with(|t| t.stop());
                return;
            }
            let waited = since.elapsed();
            let visible = cfg!(windows) && crate::system::process_has_visible_window(pid);
            if !window_ready(visible, &signals, waited, cfg!(windows)) {
                let secs = waited.as_secs();
                app.global::<Launcher>().set_busy_detail(ss(tf!("Waiting for the game window ({} s)", "Oyun penceresi bekleniyor ({} sn)", secs)));
                return;
            }
            WINDOW_TIMER.with(|t| t.stop());
            crate::app::clear_busy(&app);
            app.global::<Launcher>().set_game_status(ss(t("Minecraft is running", "Minecraft çalışıyor")));
            match behaviour {
                LaunchBehaviour::KeepOpen => {}
                LaunchBehaviour::Minimise => app.window().set_minimized(true),
                LaunchBehaviour::Close => {
                    let _ = slint::quit_event_loop();
                }
            }
        })
    });
}

/// Moves streamed game lines into the state every 250 ms (one UI update per batch).
fn start_log_pump(app: &AppWindow) {
    let weak = app.as_weak();
    crate::app::LOG_TIMER.with(|tm| {
        tm.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
            let Some(app) = weak.upgrade() else { return };
            crate::SHARED.with(|s| {
                let Some(shared) = s.borrow().clone() else { return };
                let mut st = shared.borrow_mut();
                let new: Vec<String> = st.pending_lines.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
                if new.is_empty() {
                    return;
                }
                for l in new {
                    let lvl = level_of(&l);
                    st.log.push((l, lvl));
                }
                let over = st.log.len().saturating_sub(20_000);
                if over > 0 {
                    st.log.drain(..over);
                }
                if app.global::<Launcher>().get_content_tab() == 5 && app.get_page() == 2 {
                    push_log(&app, &st);
                }
            });
        })
    });
}

/// Called on the UI thread when the game process ends.
pub fn game_exited(app: &AppWindow, shared: &Shared, code: Option<i32>, killed: bool) {
    let mut st = shared.borrow_mut();
    let Some(game) = st.game.take() else { return };
    let ended = vesper_core::now_unix();
    let _ = st.engine.store().record_session(&game.instance_id, game.started, ended);
    // Drain the last lines.
    let new: Vec<String> = st.pending_lines.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    for l in new {
        let lvl = level_of(&l);
        st.log.push((l, lvl));
    }
    crate::app::LOG_TIMER.with(|tm| tm.stop());
    WINDOW_TIMER.with(|tm| tm.stop());
    crate::app::clear_busy(app);
    let l = app.global::<Launcher>();
    l.set_game_running(false);
    let inst = st.instances.iter().find(|i| i.id == game.instance_id).cloned();
    if let Some(inst) = &inst {
        if !inst.config.post_exit.trim().is_empty() {
            let env: Vec<(String, String)> = inst.config.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let cmd = inst.config.post_exit.clone();
            let dir = inst.dirs.game();
            std::thread::spawn(move || {
                let _ = vesper_core::run::run_hook(&cmd, &dir, &env, Duration::from_secs(60));
            });
        }
    }
    let crashed = !killed && code.is_some_and(|c| c != 0);
    launcher_line(&mut st, tf!("Game exited (code {})", "Oyun kapandı (kod {})", code.map(|c| c.to_string()).unwrap_or("?".into())));
    st.reload_instances();
    app::push_instances(app, &st);
    push_log(app, &st);
    if st.engine.settings.reopen_on_exit || crashed {
        app.window().set_minimized(false);
        let _ = app.show();
    }
    if crashed {
        let since = game.started;
        let report = inst.as_ref().and_then(|i| vesper_core::crash::newest_report(&i.dirs.crash_reports(), since));
        let text = report
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_else(|| st.log.iter().rev().take(400).rev().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join("\n"));
        let summary = vesper_core::crash::analyze(&text);
        let culprit_title = summary.culprit.as_ref().map(|id| {
            st.manifest
                .entries
                .iter()
                .find(|e| e.file_name.to_lowercase().contains(id.as_str()) || e.title.to_lowercase().replace(' ', "") == id.replace(['-', '_'], ""))
                .map(|e| format!("{} ({id})", e.title))
                .unwrap_or_else(|| id.clone())
        });
        st.crash_report = report;
        st.crash_culprit = summary.culprit.clone();
        l.set_dialog_title(ss(tf!("Minecraft crashed (exit code {})", "Minecraft çöktü (çıkış kodu {})", code.unwrap_or(-1))));
        l.set_dialog_body(ss(if summary.headline.is_empty() { t("No crash report was written.", "Çökme raporu yazılmadı.").to_string() } else { summary.headline.clone() }));
        l.set_crash_culprit(ss(culprit_title.unwrap_or_default()));
        l.set_crash_evidence(ss(&summary.evidence));
        let tail: Vec<String> = st.log.iter().filter(|(_, lvl)| *lvl != 3).rev().take(12).map(|(s, _)| s.clone()).collect::<Vec<_>>().into_iter().rev().collect();
        l.set_crash_tail(app::strings(tail));
        l.set_dialog_list(app::strings(Vec::new()));
        l.set_dialog(3);
        st.dialog = None;
    } else if !killed {
        toast(app, 0, t("Thanks for playing", "Oynadığın için teşekkürler"), &tf!("Session saved to {}'s play time.", "Oturum {} oyun süresine eklendi.", inst.map(|i| i.config.name).unwrap_or_default()));
    }
}

pub fn kill_game(shared: &Shared) {
    if let Some(g) = shared.borrow().game.as_ref() {
        g.handle.kill();
    }
}

/// Loads the newest game log of the selected instance into the viewer (when no game runs).
pub fn load_last_log(app: &AppWindow, shared: &Shared) {
    let mut st = shared.borrow_mut();
    if st.game.is_some() {
        push_log(app, &st);
        return;
    }
    let Some(inst) = st.current().cloned() else { return };
    let prefix = format!("{}-", vesper_core::paths::sanitize(&inst.id));
    let newest = std::fs::read_dir(st.dirs().logs())
        .ok()
        .and_then(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
                .map(|e| e.path())
        })
        .or_else(|| Some(inst.dirs.logs().join("latest.log")).filter(|p| p.is_file()));
    if let Some(p) = newest {
        if st.log.is_empty() || st.log.iter().all(|(_, l)| *l == 3) {
            st.log = vesper_core::run::tail(&p, 20_000).into_iter().map(|l| { let lvl = level_of(&l); (l, lvl) }).collect();
        }
        app.global::<Launcher>().set_log_source(ss(p.display().to_string()));
    }
    push_log(app, &st);
}

/// Uploads the (redacted) log to mclo.gs and copies the link.
pub fn upload_log(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let home = directories::BaseDirs::new().map(|b| b.home_dir().display().to_string()).unwrap_or_default();
    let redactor = Redactor::new(None).hide(&home, "~");
    let text: String = st.log.iter().rev().take(25_000).rev().map(|(s, _)| redactor.apply(s)).collect::<Vec<_>>().join("\n");
    if text.trim().is_empty() {
        toast(app, 1, t("Nothing to share", "Paylaşılacak bir şey yok"), t("The log is empty.", "Günlük boş."));
        return;
    }
    let http = st.engine.http.clone();
    drop(st);
    set_busy(app, t("Uploading the log", "Günlük yükleniyor"), "mclo.gs", 0.0, false);
    app::spawn(
        &app.as_weak(),
        move || {
            let body = http.post_form("https://api.mclo.gs/1/log", &[("content", &text)]).map_err(|e| e.to_string())?;
            let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
            v.get("url").and_then(|u| u.as_str()).map(str::to_owned).ok_or_else(|| v.get("error").map(|e| e.to_string()).unwrap_or_default())
        },
        |app, r: Result<String, String>| {
            app::clear_busy(app);
            match r {
                Ok(url) => {
                    let _ = crate::system::copy_text(&url);
                    let _ = crate::system::open_url(&url);
                    toast(app, 0, t("Log shared", "Günlük paylaşıldı"), &tf!("Link copied: {}", "Bağlantı kopyalandı: {}", url));
                }
                Err(e) => toast(app, 1, t("Upload failed", "Yükleme başarısız"), &e),
            }
        },
    );
}

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn launcher_waits_for_the_window() {
        let s = WindowSignals::default();
        let secs = Duration::from_secs;
        assert!(!window_ready(false, &s, secs(5), true), "nothing yet");
        assert!(window_ready(true, &s, secs(5), true), "Windows: visible javaw window");
        s.window_line.store(true, Ordering::Relaxed);
        assert!(!window_ready(false, &s, secs(5), true), "Windows: log line alone is not enough");
        assert!(!window_ready(false, &s, secs(1), false), "elsewhere: short grace after the line");
        assert!(window_ready(false, &s, secs(3), false));
        let late = WindowSignals::default();
        late.late_line.store(true, Ordering::Relaxed);
        assert!(window_ready(false, &late, secs(1), true), "sound engine / title screen fallback");
        assert!(window_ready(false, &WindowSignals::default(), WINDOW_TIMEOUT, true), "timeout");
        assert!(is_window_line("[12:01:44] [Render thread/INFO]: Backend library: LWJGL version 3.3.3-snapshot"));
        assert!(is_late_line("[12:01:46] [Render thread/INFO]: Sound engine started"));
        assert!(!is_window_line("[12:01:40] [main/INFO]: Loading Minecraft 1.21.11"));
    }
}
