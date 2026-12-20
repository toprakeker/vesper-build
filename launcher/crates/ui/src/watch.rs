//! Watches the selected instance's `mods/`, `resourcepacks/` and `shaderpacks/` folders, so jars
//! dropped in, removed or renamed from outside (Explorer, another tool) show up without a restart.
//!
//! - `notify` (ReadDirectoryChangesW / inotify / FSEvents), non-recursive, one watcher at a time for
//!   the selected instance (re-armed when the selection changes).
//! - Events are debounced (500 ms of quiet), then the changed files must keep the same size and
//!   modification time for a moment (a copy in progress is not read half-written; `.part` downloads
//!   are ignored).
//! - A folder fingerprint (names, sizes, mtimes) decides whether anything really changed; the
//!   launcher's own toggles/removals update it first ([`note_own_change`]), and while the launcher
//!   itself is busy (installs, launch preparation) the refresh waits until it is done.
//! - Window focus is the fallback (network drives, missed events): [`on_focus`] compares the
//!   fingerprint and refreshes when it differs.

use crate::{AppWindow, Launcher};
use notify::{EventKind, RecursiveMode, Watcher};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub const DEBOUNCE: Duration = Duration::from_millis(500);
/// How long a changed file must keep its size before it is read.
const STABLE_FOR: Duration = Duration::from_millis(300);
/// Give up waiting for a file that keeps growing (it is read on the next event or focus).
const STABLE_MAX: Duration = Duration::from_secs(30);
/// While the launcher is busy, look again this often.
const BUSY_RETRY: Duration = Duration::from_millis(400);

const FOLDERS: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];

/// Names + sizes + mtimes of the content files in the watched folders.
pub type Fingerprint = Vec<(String, u64, Option<SystemTime>)>;

struct Active {
    instance_id: String,
    game: PathBuf,
    _watcher: Option<notify::RecommendedWatcher>,
    fingerprint: Arc<Mutex<Fingerprint>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
    static RETRY: slint::Timer = slint::Timer::default();
}

/// Files that are content (or turned-off content). Temporary download names are not.
pub fn is_content_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let base = n.strip_suffix(".disabled").unwrap_or(&n);
    !n.ends_with(".part") && !n.starts_with('.') && (base.ends_with(".jar") || base.ends_with(".zip"))
}

pub fn fingerprint(game: &Path) -> Fingerprint {
    let mut v = Vec::new();
    for f in FOLDERS {
        let Ok(rd) = std::fs::read_dir(game.join(f)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_content_name(&name) {
                continue;
            }
            let md = e.metadata().ok();
            v.push((format!("{f}/{name}"), md.as_ref().map(|m| m.len()).unwrap_or(0), md.and_then(|m| m.modified().ok())));
        }
    }
    v.sort();
    v
}

/// Waits until none of `paths` changes size or mtime for [`STABLE_FOR`] (files still being copied).
pub fn wait_stable(paths: &[PathBuf], max: Duration) -> bool {
    let stat = |p: &PathBuf| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
    let start = Instant::now();
    let mut last: Vec<_> = paths.iter().map(stat).collect();
    loop {
        std::thread::sleep(STABLE_FOR);
        let now: Vec<_> = paths.iter().map(stat).collect();
        if now == last {
            return true;
        }
        if start.elapsed() >= max {
            return false;
        }
        last = now;
    }
}

/// Watches the selected instance (call at start and whenever the selection changes).
pub fn watch_current(app: &AppWindow) {
    let (id, game) = {
        let st = crate::UiShared.borrow();
        match st.current() {
            Some(i) => (i.id.clone(), i.dirs.game()),
            None => {
                ACTIVE.with(|a| *a.borrow_mut() = None);
                return;
            }
        }
    };
    if ACTIVE.with(|a| a.borrow().as_ref().is_some_and(|x| x.instance_id == id && x.game == game)) {
        return;
    }
    let fingerprint = Arc::new(Mutex::new(fingerprint(&game)));
    let (tx, rx) = channel::<PathBuf>();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        for p in ev.paths {
            let _ = tx.send(p);
        }
    })
    .ok()
    .and_then(|mut w| {
        let mut any = false;
        for f in FOLDERS {
            let dir = game.join(f);
            // The folders Minecraft would create anyway; watching needs them to exist.
            let _ = std::fs::create_dir_all(&dir);
            any |= w.watch(&dir, RecursiveMode::NonRecursive).is_ok();
        }
        any.then_some(w)
    });
    if watcher.is_some() {
        spawn_debouncer(app.as_weak(), id.clone(), game.clone(), rx, fingerprint.clone());
    }
    ACTIVE.with(|a| *a.borrow_mut() = Some(Active { instance_id: id, game, _watcher: watcher, fingerprint }));
}

/// Collects events until [`DEBOUNCE`] of quiet, waits for the files to settle, compares the
/// fingerprint and asks the UI thread to refresh. Ends when the watcher (sender) is dropped.
fn spawn_debouncer(weak: slint::Weak<AppWindow>, id: String, game: PathBuf, rx: Receiver<PathBuf>, fp: Arc<Mutex<Fingerprint>>) {
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            let mut changed = vec![first];
            loop {
                match rx.recv_timeout(DEBOUNCE) {
                    Ok(p) => changed.push(p),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            changed.sort();
            changed.dedup();
            let files: Vec<PathBuf> = changed.into_iter().filter(|p| p.file_name().is_some_and(|n| is_content_name(&n.to_string_lossy())) && p.is_file()).collect();
            wait_stable(&files, STABLE_MAX);
            let now = fingerprint(&game);
            let differs = fp.lock().map(|old| *old != now).unwrap_or(true);
            if differs {
                let id = id.clone();
                crate::app::post(&weak, move |app| refresh(app, &id));
            }
        }
    });
}

/// Refreshes the lists for instance `id` if it is still the selected one. Waits while the launcher
/// is busy (its own install/launch work also writes these folders and reloads afterwards).
pub fn refresh(app: &AppWindow, id: &str) {
    let still_current = ACTIVE.with(|a| a.borrow().as_ref().is_some_and(|x| x.instance_id == id));
    if !still_current {
        return;
    }
    if app.global::<Launcher>().get_busy() {
        let weak = app.as_weak();
        let id = id.to_owned();
        RETRY.with(|t| {
            t.start(slint::TimerMode::SingleShot, BUSY_RETRY, move || {
                if let Some(app) = weak.upgrade() {
                    refresh(&app, &id);
                }
            })
        });
        return;
    }
    note_own_change();
    let shared = crate::UiShared;
    {
        let mut st = shared.borrow_mut();
        st.reload_instances();
        crate::app::push_instances(app, &st);
    }
    crate::content::load_content_quiet(app, &shared);
}

/// Records the folders' current state (after the launcher changed them itself), so the watcher
/// does not reload for it.
pub fn note_own_change() {
    ACTIVE.with(|a| {
        if let Some(x) = a.borrow().as_ref() {
            let now = fingerprint(&x.game);
            if let Ok(mut f) = x.fingerprint.lock() {
                *f = now;
            }
        }
    });
}

/// Window got focus: refresh if the folders changed while the watcher was not looking.
pub fn on_focus(app: &AppWindow) {
    let changed = ACTIVE.with(|a| {
        a.borrow().as_ref().and_then(|x| {
            let now = fingerprint(&x.game);
            let differs = x.fingerprint.lock().map(|old| *old != now).unwrap_or(false);
            differs.then(|| x.instance_id.clone())
        })
    });
    match changed {
        Some(id) => refresh(app, &id),
        None => watch_current(app),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_names() {
        assert!(is_content_name("sodium-0.8.jar"));
        assert!(is_content_name("Sodium.JAR.disabled"));
        assert!(is_content_name("pack.zip"));
        assert!(!is_content_name("sodium.jar.part"));
        assert!(!is_content_name(".sodium.jar"));
        assert!(!is_content_name("notes.txt"));
    }

    #[test]
    fn fingerprint_sees_adds_renames_and_growth() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        let a = fingerprint(dir.path());
        std::fs::write(mods.join("a.jar"), b"12").unwrap();
        std::fs::write(mods.join("a.jar.part"), b"12").unwrap();
        let b = fingerprint(dir.path());
        assert_ne!(a, b);
        assert_eq!(b.len(), 1, "temporary downloads are not content");
        std::fs::write(mods.join("a.jar"), b"1234").unwrap();
        assert_ne!(b, fingerprint(dir.path()));
        std::fs::rename(mods.join("a.jar"), mods.join("a.jar.disabled")).unwrap();
        assert_eq!(fingerprint(dir.path())[0].0, "mods/a.jar.disabled");
    }

    #[test]
    fn waits_for_a_growing_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.jar");
        std::fs::write(&p, vec![0u8; 10]).unwrap();
        let p2 = p.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..4 {
                std::thread::sleep(Duration::from_millis(150));
                std::fs::write(&p2, vec![0u8; 20 + i * 10]).unwrap();
            }
        });
        let start = Instant::now();
        assert!(wait_stable(&[p.clone()], Duration::from_secs(10)));
        writer.join().unwrap();
        assert!(start.elapsed() >= Duration::from_millis(600), "returned while the file was still growing");
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 50);
    }
}
