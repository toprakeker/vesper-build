//! Headless mode for checks and automation:
//!
//! ```text
//! vesper --create-instance NAME [--mods slug,slug] [--launch] [--exit-after-title]
//!        [--offline PLAYER] [--delete-after] [--timeout SECS]
//! vesper --list-instances
//! vesper --detect-launchers
//! vesper --import-dry-run PATH [--offline]
//! ```
//!
//! `--import-dry-run` reads an instance of another launcher (or a launcher's data folder) and prints
//! what an import would bring over: counts and sizes only, nothing is written anywhere. `--offline`
//! skips the Modrinth lookup.
//!
//! Creates an instance with the default template (Fabric API + PolyCompose + Vesper jar + their
//! dependencies), optionally adds more Modrinth projects through the resolver, installs the game,
//! launches it with the Modrinth App login (or an offline name for CI), waits for the title screen,
//! closes the game and removes the instance. Output goes to stdout and to `<data>/logs/cli-*.log`.
//! Tokens never appear in either.

use crate::engine::{self, Engine};
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_core::install::{Step, overall_fraction, step_key};
use vesper_core::run::{GameEvent, Redactor};
use vesper_core::settings::Settings;
use vesper_mods::resolve::Request;

pub fn wants_cli(args: &[String]) -> bool {
    args.iter().any(|a| matches!(a.as_str(), "--create-instance" | "--list-instances" | "--version" | "--detect-launchers" | "--import-dry-run"))
}

fn value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

struct Out {
    file: Mutex<Option<std::fs::File>>,
}

impl Out {
    fn line(&self, s: &str) {
        println!("{s}");
        let _ = std::io::stdout().flush();
        if let Ok(mut f) = self.file.lock() {
            if let Some(f) = f.as_mut() {
                let _ = writeln!(f, "{s}");
            }
        }
    }
}

#[cfg(windows)]
fn attach_console() {
    // Release builds are GUI-subsystem; borrow the parent's console so stdout shows up there.
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    // SAFETY: plain Win32 call; failure (no parent console) is harmless.
    unsafe {
        AttachConsole(u32::MAX);
    }
}
#[cfg(not(windows))]
fn attach_console() {}

pub fn run(args: &[String]) -> i32 {
    attach_console();
    let dirs = match vesper_core::paths::VesperDirs::discover() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let settings = Settings::load(&dirs);
    let dirs = settings.apply_dirs(dirs);
    let _ = std::fs::create_dir_all(dirs.logs());
    let log_path = dirs.logs().join(format!("cli-{}.log", vesper_core::now_unix()));
    let out = Arc::new(Out { file: Mutex::new(std::fs::File::create(&log_path).ok()) });
    out.line(&format!("vesper {} cli · data {} · log {}", env!("CARGO_PKG_VERSION"), dirs.root.display(), log_path.display()));
    let engine = Engine::new(dirs.clone(), settings.clone());

    if args.iter().any(|a| a == "--version") {
        return 0;
    }
    if args.iter().any(|a| a == "--list-instances") {
        for i in engine.store().list() {
            out.line(&format!("{}\t{} {}\t{}", i.id, i.config.loader.label(), i.config.game_version, i.dirs.root.display()));
        }
        return 0;
    }

    if args.iter().any(|a| a == "--detect-launchers") {
        for l in vesper_import::detect::detect_all(&vesper_import::detect::Locations::current()) {
            out.line(&format!("LAUNCHER {} instances {} at {}", l.kind.label(), l.instances.len(), l.root.display()));
            for s in &l.instances {
                out.line(&format!(
                    "  INSTANCE {} · {} {} · {} mods{}",
                    s.name,
                    s.loader.label(),
                    s.game_version.as_deref().unwrap_or("?"),
                    s.mod_count(),
                    s.unsupported().map(|u| format!(" · settings only ({u:?})")).unwrap_or_default()
                ));
            }
        }
        return 0;
    }
    if let Some(path) = value(args, "--import-dry-run") {
        return import_dry_run(&out, &engine, std::path::Path::new(&path), args.iter().any(|a| a == "--offline"));
    }

    let Some(name) = value(args, "--create-instance") else { return 2 };
    let started = Instant::now();
    let timeout = Duration::from_secs(value(args, "--timeout").and_then(|v| v.parse().ok()).unwrap_or(900));
    let delete_after = args.iter().any(|a| a == "--delete-after");
    let store = engine.store();
    let mut inst = match store.create(engine.new_config(&name)) {
        Ok(i) => i,
        Err(e) => {
            out.line(&format!("FAIL create instance: {e}"));
            return 1;
        }
    };
    out.line(&format!("STEP instance {} at {}", inst.id, inst.dirs.root.display()));
    let code = (|| -> Result<i32, String> {
        let cancel = AtomicBool::new(false);
        // Template + extra mods through the resolver.
        let extra: Vec<Request> = value(args, "--mods")
            .map(|m| m.split(',').filter(|s| !s.trim().is_empty()).map(|s| Request::project(s.trim())).collect())
            .unwrap_or_default();
        let (plan, notes) = engine.template_plan(&inst, &extra)?;
        for n in notes {
            out.line(&format!("NOTE {n}"));
        }
        for c in &plan.conflicts {
            out.line(&format!("CONFLICT {c}"));
        }
        for w in &plan.warnings {
            out.line(&format!("WARN {w}"));
        }
        for p in &plan.installs {
            out.line(&format!(
                "PLAN {} {} ({}){}",
                p.title(),
                p.version.version_number,
                if p.explicit { "explicit" } else { "dependency" },
                if p.required_by.is_empty() { String::new() } else { format!(" for {}", p.required_by.join(", ")) }
            ));
        }
        if !plan.ok() {
            return Err("resolver refused the plan".into());
        }
        let report = engine.apply_plan(&inst, &plan, &cancel, &|_| {})?;
        for i in &report.installed {
            out.line(&format!("INSTALLED {i}"));
        }
        for w in &report.warnings {
            out.line(&format!("WARN {w}"));
        }
        Engine::mark_template_done(&inst);
        if let Some(note) = Engine::ensure_client_current(&inst) {
            out.line(&format!("NOTE {note}"));
        }
        out.line(&format!("STEP content ready in {:.1}s", started.elapsed().as_secs_f32()));

        if !args.iter().any(|a| a == "--launch") {
            return Ok(0);
        }
        let last = Mutex::new((Step::Metadata, 0u32));
        let prepared = engine.prepare(&mut inst, &cancel, &|step, p| {
            let pct = (overall_fraction(step, &p) * 100.0) as u32;
            if let Ok(mut l) = last.lock() {
                if l.0 != step || pct >= l.1 + 10 {
                    *l = (step, pct);
                    out.line(&format!("PROGRESS {pct}% {} {}/{}", step_key(step), p.done_files, p.total_files));
                }
            }
        })?;
        out.line(&format!("STEP game installed ({}), java {}", prepared.version.id, prepared.java.display()));

        let (auth, token_for_redaction) = match value(args, "--offline") {
            Some(player) => {
                out.line(&format!("STEP offline account {player}"));
                (engine::offline_auth(&player), None)
            }
            None => {
                let acc = engine::account_for_play(settings.auto_refresh_login, &|s| out.line(&format!("LOGIN {s:?}")))?;
                out.line(&format!("STEP account {} (login valid {} min)", acc.username, (acc.expires_at - vesper_core::now_unix()) / 60));
                let t = vesper_core::secret::AccessToken::new(acc.access_token.expose().to_owned());
                (acc.into_launch_auth(), Some(t))
            }
        };
        let cmd = engine.launch_command(&inst, &prepared, auth, None)?;
        out.line(&format!("STEP launch {cmd}"));
        let (tx, rx) = mpsc::channel::<GameEvent>();
        let tx = Mutex::new(tx);
        let game_log = engine::game_log_path(&engine.dirs, &inst);
        let redactor = Redactor::new(token_for_redaction.as_ref());
        let handle = vesper_core::run::spawn(cmd.to_command(), &game_log, redactor, Arc::new(move |e| {
            if let Ok(t) = tx.lock() {
                let _ = t.send(e);
            }
        }))
        .map_err(|e| e.to_string())?;
        out.line(&format!("STEP game pid {} log {}", handle.pid, game_log.display()));
        let exit_after_title = args.iter().any(|a| a == "--exit-after-title");
        let mut tail: Vec<String> = Vec::new();
        let mut title_at = None;
        loop {
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                handle.kill();
                out.line("FAIL timeout waiting for the title screen");
                for l in &tail {
                    out.line(&format!("  | {l}"));
                }
                return Ok(1);
            }
            match rx.recv_timeout(left.min(Duration::from_secs(5))) {
                Ok(GameEvent::Line(l)) => {
                    if l.contains("ERROR") || l.contains("Exception") || l.contains("Loading Minecraft") || l.contains("Fabric Loader") {
                        out.line(&format!("GAME {l}"));
                    }
                    tail.push(l);
                    if tail.len() > 40 {
                        tail.remove(0);
                    }
                }
                Ok(GameEvent::TitleScreen) => {
                    title_at = Some(started.elapsed());
                    out.line(&format!("TITLE_SCREEN_REACHED after {:.1}s", started.elapsed().as_secs_f32()));
                    if exit_after_title {
                        std::thread::sleep(Duration::from_secs(3));
                        handle.kill();
                    }
                }
                Ok(GameEvent::Exited { code, killed }) => {
                    out.line(&format!("STEP game exited code {code:?} killed {killed}"));
                    if title_at.is_some() {
                        return Ok(0);
                    }
                    out.line("FAIL the game exited before the title screen; last lines:");
                    for l in &tail {
                        out.line(&format!("  | {l}"));
                    }
                    let crash = vesper_core::crash::newest_report(&inst.dirs.crash_reports(), vesper_core::now_unix() - 3600)
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .unwrap_or_else(|| tail.join("\n"));
                    let summary = vesper_core::crash::analyze(&crash);
                    out.line(&format!("CRASH {} · culprit {:?} · {}", summary.headline, summary.culprit, summary.evidence));
                    return Ok(1);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(1),
            }
        }
    })();
    let code = match code {
        Ok(c) => c,
        Err(e) => {
            out.line(&format!("FAIL {e}"));
            1
        }
    };
    if delete_after {
        // The game may still hold files for a moment after it exits.
        for _ in 0..10 {
            if store.delete(&inst.id).is_ok() {
                out.line(&format!("STEP instance {} deleted", inst.id));
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    out.line(&format!("DONE code {code} in {:.1}s", started.elapsed().as_secs_f32()));
    code
}

/// `--import-dry-run PATH`: what an import would do, as counts. Reads only.
fn import_dry_run(out: &Out, engine: &Engine, path: &std::path::Path, offline: bool) -> i32 {
    use vesper_import::scan::{self, Category, ModState, SkipReason};
    let found = vesper_import::detect::detect_path(path);
    if found.is_empty() {
        out.line(&format!("FAIL nothing to import in {}", path.display()));
        return 1;
    }
    if found.len() > 1 {
        out.line(&format!("NOTE {} instances here; dry-running the first. Point at one instance folder to pick another.", found.len()));
    }
    let src = &found[0];
    out.line(&format!(
        "SOURCE {} · {} (folder {}) · Minecraft {} · {} {}",
        src.launcher.label(),
        src.name,
        src.game_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        src.game_version.as_deref().unwrap_or("?"),
        src.loader.label(),
        src.loader_version.as_deref().unwrap_or("")
    ));
    match src.unsupported() {
        Some(u) => out.line(&format!("MODE settings only ({u:?})")),
        None => out.line("MODE full import possible"),
    }
    let started = Instant::now();
    let mut plan = match scan::scan(src, &AtomicBool::new(false)) {
        Ok(p) => p,
        Err(e) => {
            out.line(&format!("FAIL scan: {e}"));
            return 1;
        }
    };
    if !offline {
        scan::identify(&mut plan, &engine.api());
    }
    for c in Category::ALL {
        if plan.has(c) {
            let t = plan.totals(c);
            out.line(&format!(
                "ITEM {c:?} entries {} files {} size {:.1} MB{}",
                t.entries,
                t.files,
                t.size as f64 / 1_048_576.0,
                if c.default_on() { " (picked by default)" } else { " (opt-in)" }
            ));
        }
    }
    let m = plan.mod_counts();
    let dup = plan.mods.iter().filter(|x| x.state == ModState::Skipped(SkipReason::DuplicateDisabled)).count();
    out.line(&format!(
        "MODS jars {} · on Modrinth {} ({} as dependencies) · local {} · disabled {} · skipped {} (prestige {}, duplicate disabled {}) · {:.1} MB",
        m.total,
        m.identified,
        m.dependencies,
        m.local,
        m.disabled,
        m.skipped,
        m.prestige,
        dup,
        m.bytes as f64 / 1_048_576.0
    ));
    for w in &plan.warnings {
        match w {
            vesper_import::scan::Warning::OtherGameVersion(list) => out.line(&format!("WARN {} mods are built for another Minecraft version", list.len())),
            vesper_import::scan::Warning::DuplicateProject { .. } => out.line("WARN a Modrinth project appears twice; the extra copy stays local"),
            vesper_import::scan::Warning::SecretsSkipped(n) => out.line(&format!("WARN {n} files that may hold logins would be left out")),
            vesper_import::scan::Warning::LookupFailed(e) => out.line(&format!("WARN Modrinth lookup failed: {e}")),
            vesper_import::scan::Warning::LinkFailed(d) => out.line(&format!("WARN link failed: {d}")),
        }
    }
    let defaults = vesper_import::run::ImportOptions::defaults(&plan);
    let all: std::collections::HashSet<Category> = Category::ALL.into_iter().collect();
    out.line(&format!(
        "TOTAL default picks copy {:.1} MB · everything {:.1} MB · everything linked {:.1} MB",
        plan.copy_bytes(&defaults.categories, false) as f64 / 1_048_576.0,
        plan.copy_bytes(&all, false) as f64 / 1_048_576.0,
        plan.copy_bytes(&all, true) as f64 / 1_048_576.0
    ));
    out.line(&format!("DONE code 0 in {:.1}s (dry run: nothing written)", started.elapsed().as_secs_f32()));
    0
}
