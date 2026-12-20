//! Headless mode for checks and automation:
//!
//! ```text
//! vesper --create-instance NAME [--mods slug,slug] [--launch] [--exit-after-title]
//!        [--offline PLAYER] [--delete-after] [--timeout SECS]
//! vesper --list-instances
//! vesper --detect-launchers
//! vesper --import-dry-run PATH [--offline]
//! vesper --import PATH (--into INSTANCE | --name NEW) [--with-worlds] [--with-screenshots]
//!        [--with-mod-data] [--all] [--link|--copy] [--no-vesper] [--yes]
//! vesper --instance INSTANCE [--launch] [--exit-after-title] [--offline PLAYER] [--timeout SECS]
//! vesper --list-accounts
//! vesper --msa-selftest [--save]
//! ```
//!
//! `--msa-selftest` runs Vesper's Microsoft sign-in against the real Microsoft/Xbox/Mojang endpoints
//! (device code: open the printed URL, enter the code) and prints the profile it gets; tokens are
//! only printed as lengths. It needs a client id (build-time `VESPER_MSA_CLIENT_ID` or
//! `msa_client_id` in settings.json) and refuses to run without one. `--save` keeps the account.
//!
//! `--import` without `--yes` prints the plan only. `--into` merges into an existing instance (by
//! folder id or unique name) after zipping it to `<data>/backups/` (rules: `vesper_import::merge`);
//! `--name` makes a new one. Both add the Vesper client mod and what it needs, deduped against the
//! imported jars. `--instance` launches an existing instance (client jar refreshed first) and
//! never deletes it.
//!
//! `--import-dry-run` reads an instance of another launcher (or a launcher's data folder) and prints
//! what an import would bring over: counts and sizes only, nothing is written anywhere. `--offline`
//! skips the Modrinth lookup.
//!
//! Creates an instance with the default template (Fabric API + PolyCompose + Vesper jar + their
//! dependencies), optionally adds more Modrinth projects through the resolver, installs the game,
//! launches it with the selected Microsoft account (or an offline name for CI), waits for the title screen,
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
    args.iter().any(|a| matches!(a.as_str(), "--create-instance" | "--list-instances" | "--version" | "--detect-launchers" | "--import-dry-run" | "--import" | "--instance" | "--msa-selftest" | "--list-accounts"))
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

    if args.iter().any(|a| a == "--list-accounts") {
        let reg = vesper_auth::accounts::Registry::load(&dirs.root);
        for e in &reg.accounts {
            let id = e.id();
            out.line(&format!(
                "ACCOUNT {id}\t{}\t{:?}{}{}",
                if e.name.is_empty() { "-" } else { &e.name },
                e.source,
                if reg.active.as_deref() == Some(id.as_str()) { "\tactive" } else { "" },
                if e.needs_sign_in { "\tneeds-sign-in" } else { "" }
            ));
        }
        return 0;
    }
    if args.iter().any(|a| a == "--msa-selftest") {
        return msa_selftest(&out, &engine, args.iter().any(|a| a == "--save"));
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

    if let Some(src) = value(args, "--import") {
        return import_cmd(&out, &engine, &settings, std::path::Path::new(&src), args);
    }
    if let Some(id) = value(args, "--instance") {
        let started = Instant::now();
        let timeout = Duration::from_secs(value(args, "--timeout").and_then(|v| v.parse().ok()).unwrap_or(900));
        let mut inst = match find_instance(&engine, &id) {
            Ok(i) => i,
            Err(e) => {
                out.line(&format!("FAIL {e}"));
                return 2;
            }
        };
        out.line(&format!("STEP instance {} ({}) at {}", inst.id, inst.config.name, inst.dirs.root.display()));
        if let Some(note) = Engine::ensure_client_current(&inst) {
            out.line(&format!("NOTE {note}"));
        }
        report_mods(&out, &inst);
        if !args.iter().any(|a| a == "--launch") {
            return 0;
        }
        let code = launch_and_wait(&out, &engine, &settings, &mut inst, args, started, timeout).unwrap_or_else(|e| {
            out.line(&format!("FAIL {e}"));
            1
        });
        out.line(&format!("DONE code {code} in {:.1}s", started.elapsed().as_secs_f32()));
        return code;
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
        launch_and_wait(&out, &engine, &settings, &mut inst, args, started, timeout)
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

/// Vesper's Microsoft sign-in against the real endpoints, for manual checks once the app id is
/// registered and approved. Prints lengths and flags only, never tokens.
fn msa_selftest(out: &Out, engine: &Engine, save: bool) -> i32 {
    let client = match engine::msa_client(&engine.settings) {
        Ok(c) => c,
        Err(e) => {
            out.line(&format!("MSA_NOT_CONFIGURED {e}"));
            out.line("HINT build with VESPER_MSA_CLIENT_ID=<Vesper's own Entra app id>, or set msa_client_id in settings.json");
            return 2;
        }
    };
    out.line(&format!("STEP client id {}", client.client_id.as_str()));
    let dc = match client.request_code() {
        Ok(d) => d,
        Err(e) => {
            out.line(&format!("FAIL devicecode {e:?} :: {}", engine::msa_message(&e)));
            return 1;
        }
    };
    out.line(&format!("CODE {} at {} (expires in {} s, polling every {} s)", dc.user_code, dc.open_url(), dc.expires_in, dc.interval));
    let cancel = AtomicBool::new(false);
    let r = client.finish_sign_in(&dc, &cancel, &vesper_auth::msa::real_sleep, &vesper_core::now_unix, &|s| {
        if !matches!(s, vesper_auth::msa::Stage::WaitingForUser { .. }) {
            out.line(&format!("STAGE {s:?}"));
        }
    });
    match r {
        Ok(signed) => {
            let s = &signed.session;
            out.line(&format!(
                "PROFILE {} {} owns_game={} xuid={} skin={} mc_token_len={} valid_min={} refresh_len={}",
                s.profile.name,
                s.profile.id,
                s.owns_game,
                s.xuid.is_some(),
                s.profile.skin_url.is_some(),
                s.access_token.len(),
                (s.expires_at - vesper_core::now_unix()) / 60,
                signed.refresh_token.len()
            ));
            if save {
                let store = engine::secret_store(&engine.dirs.root);
                match vesper_auth::accounts::save_sign_in(&engine.dirs.root, store.as_ref(), &signed, vesper_core::now_unix()) {
                    Ok(e) => out.line(&format!("SAVED {} (secrets in {})", e.name, store.name())),
                    Err(e) => {
                        out.line(&format!("FAIL save {e:?}"));
                        return 1;
                    }
                }
            }
            out.line("DONE code 0");
            0
        }
        Err(e) => {
            out.line(&format!("FAIL {e:?} :: {}", engine::msa_message(&e)));
            1
        }
    }
}

/// Installs the game for `inst`, launches it (the selected account or `--offline NAME`), waits for the
/// title screen; with `--exit-after-title` closes it 3 s later. 0 = title screen reached.
fn launch_and_wait(out: &Out, engine: &Engine, _settings: &Settings, inst: &mut vesper_core::instance::Instance, args: &[String], started: Instant, timeout: Duration) -> Result<i32, String> {
    let cancel = AtomicBool::new(false);
    let last = Mutex::new((Step::Metadata, 0u32));
    let prepared = engine.prepare(inst, &cancel, &|step, p| {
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
            let acc = engine::account_for_play(engine, &|s| out.line(&format!("LOGIN {s}")))?;
            out.line(&format!("STEP account {} (login valid {} min)", acc.username, (acc.expires_at - vesper_core::now_unix()) / 60));
            let t = vesper_core::secret::AccessToken::new(acc.access_token.expose().to_owned());
            (acc.into_launch_auth(), Some(t))
        }
    };
    let cmd = engine.launch_command(inst, &prepared, auth, None)?;
    out.line(&format!("STEP launch {cmd}"));
    let (tx, rx) = mpsc::channel::<GameEvent>();
    let tx = Mutex::new(tx);
    let game_log = engine::game_log_path(&engine.dirs, inst);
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
                // Mixin's "Error loading class" probes for optional mods are noise; game paths contain "Vesper".
                let noise = l.contains("Error loading class") || l.contains("Roaming") || l.contains("\\Vesper");
                let vesper = l.contains("]: Vesper") || l.contains("VesperConfig") || l.contains("First run") || l.contains("[harness]");
                if !noise && (l.contains("ERROR") || l.contains("Exception") || l.contains("Loading Minecraft") || (l.contains("Loading ") && l.contains(" mods")) || vesper) {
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
}

/// An instance by folder id, else by its unique display name.
fn find_instance(engine: &Engine, key: &str) -> Result<vesper_core::instance::Instance, String> {
    let store = engine.store();
    if let Ok(i) = store.load(key) {
        return Ok(i);
    }
    let by_name: Vec<_> = store.list().into_iter().filter(|i| i.config.name.eq_ignore_ascii_case(key)).collect();
    match by_name.len() {
        1 => Ok(by_name.into_iter().next().expect("one")),
        0 => Err(format!("no instance with id or name \"{key}\"")),
        _ => Err(format!(
            "{} instances are named \"{key}\" ({}); pass the folder id",
            by_name.len(),
            by_name.iter().map(|i| i.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// `MODS enabled N disabled N vesper-jars N` + one line per Vesper jar.
fn report_mods(out: &Out, inst: &vesper_core::instance::Instance) {
    let names: Vec<String> = std::fs::read_dir(inst.dirs.mods())
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    let enabled = names.iter().filter(|n| n.to_lowercase().ends_with(".jar")).count();
    let disabled = names.iter().filter(|n| n.to_lowercase().ends_with(".jar.disabled")).count();
    let vesper: Vec<&String> = names.iter().filter(|n| n.to_lowercase().starts_with("vesper-") && n.to_lowercase().ends_with(".jar")).collect();
    let m = vesper_mods::manifest::Manifest::load(&inst.dirs.manifest_file());
    let managed = m.entries.iter().filter(|e| e.kind == vesper_mods::ContentKind::Mod && e.source == vesper_mods::manifest::Source::Modrinth).count();
    out.line(&format!("MODS enabled {enabled} disabled {disabled} managed {managed} vesper-jars {}", vesper.len()));
    for v in vesper {
        out.line(&format!("  VESPER {v}"));
    }
}

/// `--import SRC (--into INSTANCE | --name NEW) [--with-worlds] [--with-screenshots] [--with-mod-data]
/// [--all] [--link|--copy] [--no-vesper] [--yes]`: a full import without the window. `--into`
/// merges into an existing instance after zipping it to `<data>/backups/`. Without `--yes` it only
/// prints the plan (what would be copied, the template step) and writes nothing.
fn import_cmd(out: &Out, engine: &Engine, settings: &Settings, path: &std::path::Path, args: &[String]) -> i32 {
    use vesper_import::scan::{self, Category};
    let started = Instant::now();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let found = vesper_import::detect::detect_path(path);
    let Some(src) = found.first().cloned() else {
        out.line(&format!("FAIL nothing to import in {}", path.display()));
        return 1;
    };
    out.line(&format!(
        "SOURCE {} · {} (folder {}) · Minecraft {} · {} {} · memory {:?} MB · jvm {:?}",
        src.launcher.label(),
        src.name,
        src.game_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        src.game_version.as_deref().unwrap_or("?"),
        src.loader.label(),
        src.loader_version.as_deref().unwrap_or(""),
        src.memory_mb,
        src.jvm_args
    ));
    if let Some(u) = src.unsupported() {
        out.line(&format!("FAIL settings only ({u:?})"));
        return 1;
    }
    let cancel = AtomicBool::new(false);
    let mut plan = match scan::scan(&src, &cancel) {
        Ok(p) => p,
        Err(e) => {
            out.line(&format!("FAIL scan: {e}"));
            return 1;
        }
    };
    if !flag("--offline-lookup") {
        scan::identify(&mut plan, &engine.api());
    }
    let mut cats: std::collections::HashSet<Category> = vesper_import::run::ImportOptions::defaults(&plan).categories;
    let all = flag("--all");
    for (f, c) in [("--with-worlds", Category::Saves), ("--with-screenshots", Category::Screenshots), ("--with-mod-data", Category::ModData)] {
        if (all || flag(f)) && plan.has(c) {
            cats.insert(c);
        }
    }
    let mut picked: Vec<Category> = cats.iter().copied().collect();
    picked.sort();
    for c in &picked {
        let t = plan.totals(*c);
        out.line(&format!("ITEM {c:?} entries {} files {} size {:.1} MB", t.entries, t.files, t.size as f64 / 1_048_576.0));
    }
    for i in plan.items.iter().filter(|i| i.category == Category::ModData) {
        out.line(&format!("  MODDATA {} ({:.1} MB)", i.dest, i.size as f64 / 1_048_576.0));
    }
    let m = plan.mod_counts();
    out.line(&format!(
        "MODS jars {} · on Modrinth {} · local {} · disabled {} · skipped {} (prestige {})",
        m.total, m.identified, m.local, m.disabled, m.skipped, m.prestige
    ));
    for x in &plan.mods {
        out.line(&format!("  MOD {:?}{} {} [{}]", x.state, if x.disabled { " disabled" } else { "" }, x.file_name, x.mod_id.as_deref().unwrap_or("?")));
    }
    let link = flag("--link") && !flag("--copy");
    out.line(&format!("TOTAL copy {:.1} MB", plan.copy_bytes(&cats, link) as f64 / 1_048_576.0));
    if !flag("--yes") {
        out.line("DONE plan only (add --yes to import)");
        return 0;
    }
    let last = Mutex::new(0u64);
    let progress = |done: u64, total: u64, _f: &str| {
        let pct = if total == 0 { 100 } else { done * 100 / total };
        if let Ok(mut l) = last.lock() {
            if pct >= *l + 5 {
                *l = pct;
                out.line(&format!("PROGRESS {pct}% {:.0}/{:.0} MB", done as f64 / 1_048_576.0, total as f64 / 1_048_576.0));
            }
        }
    };
    let mut inst = if let Some(into) = value(args, "--into") {
        if link {
            out.line("FAIL --link is for new instances only");
            return 2;
        }
        let mut inst = match find_instance(engine, &into) {
            Ok(i) => i,
            Err(e) => {
                out.line(&format!("FAIL {e}"));
                return 2;
            }
        };
        out.line(&format!("STEP target {} ({}) at {}", inst.id, inst.config.name, inst.dirs.root.display()));
        let backup_dir = engine.dirs.root.join("backups");
        // Named after the source's folder ("Midnight"): Modrinth App display names are often just a version.
        let src_label = src.game_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| src.name.clone());
        let prefix = format!("{}-before-{}", vesper_core::paths::sanitize(&inst.config.name), vesper_core::paths::sanitize(&src_label).to_lowercase());
        match vesper_import::merge::backup_zip(&inst.dirs.root, &backup_dir, &prefix) {
            Ok(z) => out.line(&format!("STEP backup {} ({:.1} MB)", z.display(), std::fs::metadata(&z).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0)),
            Err(e) => {
                out.line(&format!("FAIL backup: {e}"));
                return 1;
            }
        }
        match vesper_import::merge::import_into(&plan, &cats, &mut inst, &cancel, &progress) {
            Ok(r) => {
                out.line(&format!(
                    "MERGED {} files {:.1} MB · mods managed {} local {} (disabled {}) · replaced {} · kept {} {:?} · servers added {} · renamed {} · identical {} · overwritten {} · memory {} MB · jvm {:?}",
                    r.files,
                    r.bytes as f64 / 1_048_576.0,
                    r.mods_managed,
                    r.mods_local,
                    r.mods_disabled,
                    r.mods_replaced.len(),
                    r.mods_kept.len(),
                    r.mods_kept,
                    r.servers_added,
                    r.renamed.len(),
                    r.identical,
                    r.overwritten,
                    r.memory_mb,
                    r.jvm_args
                ));
                for n in &r.mods_replaced {
                    out.line(&format!("  REPLACED {n}"));
                }
                for n in &r.renamed {
                    out.line(&format!("  RENAMED {n}"));
                }
                if let Some(b) = &r.backup {
                    out.line(&format!("  REPLACED FILES KEPT IN {}", b.display()));
                }
            }
            Err(e) => {
                out.line(&format!("FAIL merge: {e} (the backup zip has the instance as it was)"));
                return 1;
            }
        }
        inst
    } else {
        let name = value(args, "--name").unwrap_or_else(|| src.name.clone());
        let opts = vesper_import::run::ImportOptions {
            name: name.clone(),
            categories: cats.clone(),
            link,
            vesper_client: !flag("--no-vesper") && vesper_import::run::vesper_client_fits(&src, vesper_core::instance::DEFAULT_GAME_VERSION) && engine::embedded_client().is_some(),
        };
        match vesper_import::run::import_instance(&plan, &opts, &engine.store(), engine.new_config(&name), &cancel, &progress) {
            Ok(r) => {
                out.line(&format!("IMPORTED {} files {:.1} MB into {} · linked {:?}", r.files, r.bytes as f64 / 1_048_576.0, r.instance.id, r.linked));
                r.instance
            }
            Err(e) => {
                out.line(&format!("FAIL import: {e}"));
                return 1;
            }
        }
    };
    // Vesper client + whatever it needs, deduped against the imported jars.
    if !flag("--no-vesper") {
        if inst.config.vesper_client || value(args, "--into").is_some() {
            inst.config.vesper_client = true;
            let _ = inst.save();
            if let Some(note) = Engine::ensure_client_current(&inst) {
                out.line(&format!("NOTE {note}"));
            }
            match engine.template_plan(&inst, &[]) {
                Ok((plan, notes)) => {
                    for n in notes {
                        out.line(&format!("NOTE {n}"));
                    }
                    for c in &plan.conflicts {
                        out.line(&format!("CONFLICT {c}"));
                    }
                    for p in &plan.installs {
                        out.line(&format!("PLAN {} {}", p.title(), p.version.version_number));
                    }
                    if plan.ok() {
                        match engine.apply_plan(&inst, &plan, &cancel, &|_| {}) {
                            Ok(rep) => {
                                for i in &rep.installed {
                                    out.line(&format!("INSTALLED {i}"));
                                }
                                Engine::mark_template_done(&inst);
                            }
                            Err(e) => out.line(&format!("WARN template: {e}")),
                        }
                    }
                }
                Err(e) => out.line(&format!("WARN template: {e}")),
            }
        }
    }
    let _ = settings;
    report_mods(out, &inst);
    out.line(&format!("DONE code 0 in {:.1}s", started.elapsed().as_secs_f32()));
    0
}
