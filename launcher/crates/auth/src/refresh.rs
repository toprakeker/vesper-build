//! Keeping the login fresh without touching Microsoft: when the Modrinth App's token is about to
//! run out, start the Modrinth App minimised (it refreshes on start), watch its database read-only
//! until the expiry moves forward, then close it again. See `docs/LOGIN-DECISION.md` §4.

use crate::{Account, AccountSource, AuthError, MIN_LAUNCH_SECS};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

/// Refresh proactively when the last refresh is this old (the Microsoft refresh token dies after
/// ~90 idle days).
pub const STALE_REFRESH_SECS: i64 = 60 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    ClosingRunningApp,
    StartingApp,
    Waiting { waited_secs: u64 },
    ClosingApp,
}

#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    #[error("the Modrinth App is not installed on this computer")]
    AppNotInstalled,
    #[error("could not start the Modrinth App: {0}")]
    Start(String),
    #[error("the Modrinth App did not refresh the login within {0} s")]
    Timeout(u64),
    #[error("no Minecraft account is selected in the Modrinth App")]
    NoAccount,
    #[error(transparent)]
    Read(#[from] AuthError),
}

/// True when Play should first refresh: under 10 minutes left, or the last refresh is very old.
pub fn needs_refresh(account: &Account, now: i64) -> bool {
    account.expires_at - now < MIN_LAUNCH_SECS || account.issued_at.is_some_and(|iat| now - iat > STALE_REFRESH_SECS)
}

/// Starting/stopping the Modrinth App (a trait so the refresh loop is testable).
pub trait AppControl {
    fn is_running(&self) -> bool;
    fn start_minimised(&self) -> Result<(), String>;
    /// Ask politely; force after `grace` if it is still running.
    fn close(&self, grace: Duration);
}

/// Waits for a fresh token: restarts the app if it is already running (a running app does not
/// refresh by itself), starts it minimised, polls the database, closes it afterwards.
pub fn refresh_with(
    source: &dyn AccountSource,
    app: &dyn AppControl,
    now: &dyn Fn() -> i64,
    timeout: Duration,
    poll: Duration,
    on: &dyn Fn(Stage),
) -> Result<Account, RefreshError> {
    let before = source.active_account()?.map(|a| a.expires_at).unwrap_or(0);
    if app.is_running() {
        on(Stage::ClosingRunningApp);
        app.close(Duration::from_secs(10));
    }
    on(Stage::StartingApp);
    app.start_minimised().map_err(RefreshError::Start)?;
    let start = Instant::now();
    let result = loop {
        std::thread::sleep(poll);
        on(Stage::Waiting { waited_secs: start.elapsed().as_secs() });
        match source.active_account() {
            Ok(Some(a)) if a.expires_at > before && a.expires_at - now() >= MIN_LAUNCH_SECS => break Ok(a),
            Ok(_) | Err(_) if start.elapsed() < timeout => continue,
            Ok(None) => break Err(RefreshError::NoAccount),
            Ok(Some(_)) => break Err(RefreshError::Timeout(timeout.as_secs())),
            Err(e) => break Err(RefreshError::Read(e)),
        }
    };
    on(Stage::ClosingApp);
    // Give the app a moment to finish writing (WAL checkpoint) before asking it to quit.
    std::thread::sleep(poll.min(Duration::from_secs(2)));
    app.close(Duration::from_secs(15));
    result
}

/// The installed Modrinth App on this machine.
#[derive(Debug, Clone)]
pub enum ModrinthApp {
    WindowsExe(PathBuf),
    MacApp,
    LinuxBinary(PathBuf),
    Flatpak,
}

#[cfg(windows)]
fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}
#[cfg(not(windows))]
fn hidden(cmd: &mut Command) -> &mut Command {
    cmd
}

fn output_contains(cmd: &mut Command, needle: &str) -> bool {
    hidden(cmd).output().map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&needle.to_lowercase())).unwrap_or(false)
}

impl ModrinthApp {
    pub fn discover() -> Option<Self> {
        if cfg!(windows) {
            let mut candidates = Vec::new();
            if let Some(l) = std::env::var_os("LOCALAPPDATA") {
                candidates.push(PathBuf::from(l).join("Modrinth App").join("Modrinth App.exe"));
            }
            for var in ["ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(p) = std::env::var_os(var) {
                    candidates.push(PathBuf::from(p).join("Modrinth App").join("Modrinth App.exe"));
                }
            }
            candidates.into_iter().find(|p| p.is_file()).map(ModrinthApp::WindowsExe)
        } else if cfg!(target_os = "macos") {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let found = PathBuf::from("/Applications/Modrinth App.app").exists()
                || home.is_some_and(|h| h.join("Applications/Modrinth App.app").exists());
            found.then_some(ModrinthApp::MacApp)
        } else {
            let path = std::env::var_os("PATH").unwrap_or_default();
            for dir in std::env::split_paths(&path) {
                for name in ["ModrinthApp", "modrinth-app", "theseus_gui"] {
                    let p = dir.join(name);
                    if p.is_file() {
                        return Some(ModrinthApp::LinuxBinary(p));
                    }
                }
            }
            let flatpak = Command::new("flatpak").args(["info", "com.modrinth.ModrinthApp"]).output();
            flatpak.ok().filter(|o| o.status.success()).map(|_| ModrinthApp::Flatpak)
        }
    }

    fn running_now(&self) -> bool {
        match self {
            ModrinthApp::WindowsExe(_) => output_contains(
                Command::new("tasklist").args(["/FI", "IMAGENAME eq Modrinth App.exe", "/FO", "CSV", "/NH"]),
                "Modrinth App.exe",
            ),
            ModrinthApp::MacApp => Command::new("pgrep").args(["-x", "Modrinth App"]).status().is_ok_and(|s| s.success()),
            ModrinthApp::LinuxBinary(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Command::new("pgrep").args(["-x", &name]).status().is_ok_and(|s| s.success())
            }
            ModrinthApp::Flatpak => output_contains(Command::new("flatpak").arg("ps"), "com.modrinth.ModrinthApp"),
        }
    }

    fn ask_to_quit(&self, force: bool) {
        let _ = match self {
            ModrinthApp::WindowsExe(_) => {
                let mut c = Command::new("taskkill");
                c.args(["/IM", "Modrinth App.exe", "/T"]);
                if force {
                    c.arg("/F");
                }
                hidden(&mut c).output()
            }
            ModrinthApp::MacApp => {
                if force {
                    Command::new("pkill").args(["-9", "-x", "Modrinth App"]).output()
                } else {
                    Command::new("osascript").args(["-e", "quit app \"Modrinth App\""]).output()
                }
            }
            ModrinthApp::LinuxBinary(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Command::new("pkill").args([if force { "-KILL" } else { "-TERM" }, "-x", &name]).output()
            }
            ModrinthApp::Flatpak => Command::new("flatpak").args(["kill", "com.modrinth.ModrinthApp"]).output(),
        };
    }
}

impl AppControl for ModrinthApp {
    fn is_running(&self) -> bool {
        self.running_now()
    }

    fn start_minimised(&self) -> Result<(), String> {
        let r = match self {
            // `start /MIN` hands the app a minimised show state for its first window.
            ModrinthApp::WindowsExe(exe) => {
                let mut c = Command::new("cmd");
                c.arg("/C").arg("start").arg("").arg("/MIN").arg(exe);
                hidden(&mut c).spawn().map(|_| ())
            }
            // -g: do not bring to front, -j: launch hidden.
            ModrinthApp::MacApp => Command::new("open").args(["-g", "-j", "-a", "Modrinth App"]).spawn().map(|_| ()),
            ModrinthApp::LinuxBinary(p) => Command::new(p).spawn().map(|_| ()),
            ModrinthApp::Flatpak => Command::new("flatpak").args(["run", "com.modrinth.ModrinthApp"]).spawn().map(|_| ()),
        };
        r.map_err(|e| e.to_string())
    }

    fn close(&self, grace: Duration) {
        if !self.running_now() {
            return;
        }
        self.ask_to_quit(false);
        let start = Instant::now();
        while start.elapsed() < grace {
            std::thread::sleep(Duration::from_millis(500));
            if !self.running_now() {
                return;
            }
        }
        self.ask_to_quit(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccessToken;
    use std::cell::Cell;
    use std::sync::Mutex;

    struct FakeSource {
        polls: Mutex<u32>,
        refresh_after: u32,
        old: i64,
        new: i64,
    }

    impl AccountSource for FakeSource {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn active_account(&self) -> Result<Option<Account>, AuthError> {
            let mut n = self.polls.lock().unwrap();
            *n += 1;
            let exp = if *n > self.refresh_after { self.new } else { self.old };
            Ok(Some(Account {
                uuid: "u".into(),
                username: "Steve".into(),
                xuid: None,
                expires_at: exp,
                issued_at: Some(exp - 86_400),
                access_token: AccessToken::new("fake-token-value".into()),
            }))
        }
    }

    struct FakeApp {
        running: Cell<bool>,
        starts: Cell<u32>,
        closes: Cell<u32>,
    }

    impl AppControl for FakeApp {
        fn is_running(&self) -> bool {
            self.running.get()
        }
        fn start_minimised(&self) -> Result<(), String> {
            self.running.set(true);
            self.starts.set(self.starts.get() + 1);
            Ok(())
        }
        fn close(&self, _: Duration) {
            self.running.set(false);
            self.closes.set(self.closes.get() + 1);
        }
    }

    fn app(running: bool) -> FakeApp {
        FakeApp { running: Cell::new(running), starts: Cell::new(0), closes: Cell::new(0) }
    }

    #[test]
    fn refresh_waits_for_new_expiry_and_closes_app() {
        let src = FakeSource { polls: Mutex::new(0), refresh_after: 3, old: 1000, new: 100_000 };
        let a = app(true);
        let stages = Mutex::new(Vec::new());
        let acc = refresh_with(&src, &a, &|| 2000, Duration::from_secs(5), Duration::from_millis(1), &|s| stages.lock().unwrap().push(s)).unwrap();
        assert_eq!(acc.expires_at, 100_000);
        assert_eq!((a.starts.get(), a.closes.get()), (1, 2), "closed the running app, started it, closed it again");
        let st = stages.lock().unwrap();
        assert_eq!(st[0], Stage::ClosingRunningApp);
        assert_eq!(*st.last().unwrap(), Stage::ClosingApp);
    }

    #[test]
    fn refresh_times_out() {
        let src = FakeSource { polls: Mutex::new(0), refresh_after: u32::MAX, old: 1000, new: 0 };
        let a = app(false);
        let e = refresh_with(&src, &a, &|| 2000, Duration::from_millis(30), Duration::from_millis(5), &|_| {}).unwrap_err();
        assert!(matches!(e, RefreshError::Timeout(_)));
        assert_eq!(a.closes.get(), 1, "app is closed even after a timeout");
    }

    #[test]
    fn when_to_refresh() {
        let src = FakeSource { polls: Mutex::new(0), refresh_after: 0, old: 0, new: 10_000 };
        let acc = src.active_account().unwrap().unwrap();
        assert!(!needs_refresh(&acc, 10_000 - MIN_LAUNCH_SECS - 1));
        assert!(needs_refresh(&acc, 10_000 - 60));
        let mut old = acc;
        old.expires_at = i64::MAX / 2;
        old.issued_at = Some(0);
        assert!(needs_refresh(&old, STALE_REFRESH_SECS + 1), "very old refresh triggers a proactive one");
    }
}
