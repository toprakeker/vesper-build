//! Running the game: spawn, stream + redact the log, spot the title screen, report the exit.

use crate::secret::AccessToken;
use crate::{Error, Result};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Replaces secrets (the access token) and, for uploads, the OS user name in log text.
pub struct Redactor {
    token: Option<AccessToken>,
    extra: Vec<(String, String)>,
}

impl Redactor {
    pub fn new(token: Option<&AccessToken>) -> Self {
        Self { token: token.map(|t| AccessToken::new(t.expose().to_owned())), extra: Vec::new() }
    }

    /// Also hide `needle` (e.g. the OS user's home path) behind `replacement`.
    pub fn hide(mut self, needle: &str, replacement: &str) -> Self {
        if needle.len() >= 3 {
            self.extra.push((needle.to_owned(), replacement.to_owned()));
        }
        self
    }

    pub fn apply(&self, line: &str) -> String {
        let mut s = match &self.token {
            Some(t) => t.redact_in(line),
            None => line.to_owned(),
        };
        // Any JWT-looking access token that slipped through (e.g. from a different source).
        if s.contains("--accessToken ") {
            if let Some(i) = s.find("--accessToken ") {
                let start = i + "--accessToken ".len();
                let end = s[start..].find(' ').map(|e| start + e).unwrap_or(s.len());
                s.replace_range(start..end, "<redacted>");
            }
        }
        for (n, r) in &self.extra {
            s = s.replace(n, r);
        }
        s
    }
}

/// The game reached its main menu: the last atlas of the start-up resource load is built.
pub fn is_title_screen_line(line: &str) -> bool {
    (line.contains("Created:") && line.contains("textures/atlas/gui.png-atlas"))
        || line.contains("Vesper menu is showing")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEvent {
    Line(String),
    TitleScreen,
    Exited { code: Option<i32>, killed: bool },
}

pub type EventSink = Arc<dyn Fn(GameEvent) + Send + Sync>;

/// Handle to a running game. Dropping it does not stop the game.
#[derive(Clone)]
pub struct GameHandle {
    pub pid: u32,
    kill: Arc<AtomicBool>,
    pub log_path: PathBuf,
}

impl GameHandle {
    pub fn kill(&self) {
        self.kill.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(not(windows))]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // Own process group: closing the launcher's terminal does not take the game with it.
    cmd.process_group(0);
}

/// Spawns `cmd`; every output line is redacted, appended to `log_path` and sent to `sink`.
pub fn spawn(mut cmd: Command, log_path: &Path, redactor: Redactor, sink: EventSink) -> Result<GameHandle> {
    if let Some(p) = log_path.parent() {
        std::fs::create_dir_all(p).map_err(|e| Error::io(p.display(), e))?;
    }
    let log = std::fs::File::create(log_path).map_err(|e| Error::io(log_path.display(), e))?;
    let log = Arc::new(Mutex::new(std::io::BufWriter::new(log)));
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    detach(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| Error::Io(format!("could not start Java: {e}")))?;
    let pid = child.id();
    let redactor = Arc::new(redactor);
    let title_seen = Arc::new(AtomicBool::new(false));

    let mut readers = Vec::new();
    let stdout: Option<Box<dyn std::io::Read + Send>> = child.stdout.take().map(|s| Box::new(s) as _);
    let stderr: Option<Box<dyn std::io::Read + Send>> = child.stderr.take().map(|s| Box::new(s) as _);
    for stream in [stdout, stderr].into_iter().flatten() {
        let (log, sink, redactor, title_seen) = (log.clone(), sink.clone(), redactor.clone(), title_seen.clone());
        readers.push(std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stream);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let raw = String::from_utf8_lossy(&buf);
                let line = redactor.apply(raw.trim_end_matches(['\r', '\n']));
                if let Ok(mut w) = log.lock() {
                    let _ = writeln!(w, "{line}");
                }
                let title = is_title_screen_line(&line);
                sink(GameEvent::Line(line));
                if title && !title_seen.swap(true, Ordering::Relaxed) {
                    sink(GameEvent::TitleScreen);
                }
            }
        }));
    }

    let kill = Arc::new(AtomicBool::new(false));
    {
        let kill = kill.clone();
        let log = log.clone();
        std::thread::spawn(move || {
            let mut killed = false;
            let status = loop {
                if kill.load(Ordering::Relaxed) && !killed {
                    let _ = child.kill();
                    killed = true;
                }
                match child.try_wait() {
                    Ok(Some(s)) => break Some(s),
                    Ok(None) => std::thread::sleep(Duration::from_millis(250)),
                    Err(_) => break None,
                }
            };
            for r in readers {
                let _ = r.join();
            }
            if let Ok(mut w) = log.lock() {
                let _ = w.flush();
            }
            sink(GameEvent::Exited { code: status.and_then(|s| s.code()), killed });
        });
    }
    Ok(GameHandle { pid, kill, log_path: log_path.to_path_buf() })
}

/// Runs a user hook (pre-launch/post-exit) through the shell in `dir`, waiting up to `timeout`.
pub fn run_hook(command: &str, dir: &Path, env: &[(String, String)], timeout: Duration) -> Result<i32> {
    let command = command.trim();
    if command.is_empty() {
        return Ok(0);
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(command);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    cmd.current_dir(dir).envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| Error::Io(format!("hook: {e}")))?;
    let start = std::time::Instant::now();
    loop {
        if let Some(s) = child.try_wait().map_err(|e| Error::Io(e.to_string()))? {
            return Ok(s.code().unwrap_or(-1));
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            return Err(Error::Other(format!("hook timed out after {} s", timeout.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Last `n` lines of a text file.
pub fn tail(path: &Path, n: usize) -> Vec<String> {
    let Ok(text) = std::fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction() {
        let t = AccessToken::new("eyJ.secret-token.sig".into());
        let r = Redactor::new(Some(&t)).hide("/home/toprak", "~");
        assert_eq!(r.apply("x eyJ.secret-token.sig y /home/toprak/a"), "x <redacted access token> y ~/a");
        let r = Redactor::new(None);
        assert_eq!(r.apply("java --accessToken abc.def --version 1"), "java --accessToken <redacted> --version 1");
    }

    #[test]
    fn title_line() {
        assert!(is_title_screen_line("[01:01:46] [Render thread/INFO]: Created: 1024x1024x0 minecraft:textures/atlas/gui.png-atlas"));
        assert!(!is_title_screen_line("[01:01:46] [Render thread/INFO]: Created: 2048x2048x4 minecraft:textures/atlas/blocks.png-atlas"));
    }

    #[cfg(unix)]
    #[test]
    fn spawn_streams_lines_and_reports_exit() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs/game.log");
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("echo hello; echo 'Created: 1x1x0 minecraft:textures/atlas/gui.png-atlas'; echo tok123secret >&2; exit 3");
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let t = AccessToken::new("tok123secret".into());
        spawn(cmd, &log, Redactor::new(Some(&t)), Arc::new(move |e| ev.lock().unwrap().push(e))).unwrap();
        let start = std::time::Instant::now();
        loop {
            if events.lock().unwrap().iter().any(|e| matches!(e, GameEvent::Exited { .. })) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
        let ev = events.lock().unwrap();
        assert!(ev.contains(&GameEvent::Line("hello".into())));
        assert!(ev.contains(&GameEvent::TitleScreen));
        assert!(ev.contains(&GameEvent::Exited { code: Some(3), killed: false }));
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(!text.contains("tok123secret") && text.contains("<redacted access token>"));
        assert_eq!(tail(&log, 1).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn hooks_run_in_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run_hook("touch made && exit 0", dir.path(), &[], Duration::from_secs(5)).unwrap(), 0);
        assert!(dir.path().join("made").exists());
        assert_eq!(run_hook("", dir.path(), &[], Duration::from_secs(1)).unwrap(), 0);
        assert!(run_hook("sleep 5", dir.path(), &[], Duration::from_millis(200)).is_err());
    }
}
