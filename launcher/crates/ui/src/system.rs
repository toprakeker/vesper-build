//! Small OS integrations: open folders/files, clipboard, total RAM, start with the computer.

use std::path::Path;
use std::process::Command;

#[cfg(windows)]
fn no_window(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}
#[cfg(not(windows))]
fn no_window(cmd: &mut Command) -> &mut Command {
    cmd
}

/// The UI test (`--ui-test`) records OS side effects here instead of running them.
static RECORD: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

pub fn record_side_effects() {
    *RECORD.lock().unwrap() = Some(Vec::new());
}

pub fn side_effects() -> Vec<String> {
    RECORD.lock().unwrap().clone().unwrap_or_default()
}

fn recorded(what: String) -> bool {
    let mut g = RECORD.lock().unwrap();
    match g.as_mut() {
        Some(v) => {
            v.push(what);
            true
        }
        None => false,
    }
}

/// Opens a folder (created if missing) or a file with the system handler.
pub fn open_path(path: &Path) -> std::io::Result<()> {
    if recorded(format!("open_path {}", path.display())) {
        return Ok(());
    }
    if path.extension().is_none() && !path.exists() {
        std::fs::create_dir_all(path)?;
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(path);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.spawn().map(|_| ())
}

pub fn open_url(url: &str) -> std::io::Result<()> {
    if recorded(format!("open_url {url}")) {
        return Ok(());
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    no_window(&mut cmd).spawn().map(|_| ())
}

pub fn copy_text(text: &str) -> Result<(), String> {
    if recorded(format!("copy_text {} chars", text.chars().count())) {
        return Ok(());
    }
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())).map_err(|e| e.to_string())
}

pub fn copy_image(path: &Path) -> Result<(), String> {
    if recorded(format!("copy_image {}", path.display())) {
        return Ok(());
    }
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let data = arboard::ImageData { width: w as usize, height: h as usize, bytes: std::borrow::Cow::Owned(img.into_raw()) };
    arboard::Clipboard::new().and_then(|mut c| c.set_image(data)).map_err(|e| e.to_string())
}

/// The language a fresh install starts in: Turkish when the system is Turkish, English otherwise.
pub fn system_language() -> &'static str {
    if system_locale().to_ascii_lowercase().starts_with("tr") { "tr" } else { "en" }
}

fn system_locale() -> String {
    for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(k)
            && !v.is_empty()
            && v != "C"
            && v != "POSIX"
        {
            return v;
        }
    }
    os_locale().unwrap_or_default()
}

#[cfg(windows)]
fn os_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH (85) UTF-16 units, as the call requires.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..(n - 1) as usize]))
}

#[cfg(target_os = "macos")]
fn os_locale() -> Option<String> {
    let out = Command::new("defaults").args(["read", "-g", "AppleLocale"]).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn os_locale() -> Option<String> {
    None
}

/// Physical memory in MB (16 GB if unknown).
pub fn total_memory_mb() -> u32 {
    total_memory_bytes().map(|b| (b / 1_048_576) as u32).unwrap_or(16384)
}

#[cfg(windows)]
fn total_memory_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut st: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `st` is a properly sized, zeroed MEMORYSTATUSEX with dwLength set.
    let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
    (ok != 0).then_some(st.ullTotalPhys)
}

#[cfg(target_os = "linux")]
fn total_memory_bytes() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = s.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let out = Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn total_memory_bytes() -> Option<u64> {
    None
}

/// Registers/unregisters Vesper to start (minimised) when the user signs in.
pub fn set_start_with_os(on: bool) -> Result<(), String> {
    if recorded(format!("start_with_os {on}")) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if cfg!(windows) {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut c = Command::new("reg");
        if on {
            c.args(["add", key, "/v", "Vesper", "/t", "REG_SZ", "/f", "/d", &format!("\"{}\" --minimised", exe.display())]);
        } else {
            c.args(["delete", key, "/v", "Vesper", "/f"]);
        }
        let out = no_window(&mut c).output().map_err(|e| e.to_string())?;
        if on && !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        Ok(())
    } else if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").ok_or("no HOME")?;
        let plist = Path::new(&home).join("Library/LaunchAgents/dev.vesper.launcher.plist");
        if on {
            let _ = std::fs::create_dir_all(plist.parent().unwrap_or(Path::new(".")));
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>dev.vesper.launcher</string><key>ProgramArguments</key><array><string>{}</string><string>--minimised</string></array><key>RunAtLoad</key><true/></dict></plist>\n",
                exe.display()
            );
            std::fs::write(&plist, body).map_err(|e| e.to_string())
        } else {
            let _ = std::fs::remove_file(&plist);
            Ok(())
        }
    } else {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
            .ok_or("no config dir")?;
        let file = base.join("autostart/vesper.desktop");
        if on {
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
            let body = format!("[Desktop Entry]\nType=Application\nName=Vesper\nExec=\"{}\" --minimised\nX-GNOME-Autostart-enabled=true\n", exe.display());
            std::fs::write(&file, body).map_err(|e| e.to_string())
        } else {
            let _ = std::fs::remove_file(&file);
            Ok(())
        }
    }
}

/// True when the process `pid` owns a visible top-level window with a title (Windows only; other
/// systems answer false and the caller relies on the game log).
pub fn process_has_visible_window(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        type HWND = *mut c_void;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn EnumWindows(cb: unsafe extern "system" fn(HWND, isize) -> i32, lparam: isize) -> i32;
            fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
            fn IsWindowVisible(hwnd: HWND) -> i32;
            fn GetWindowTextLengthW(hwnd: HWND) -> i32;
            fn IsIconic(hwnd: HWND) -> i32;
        }
        struct Search {
            pid: u32,
            found: bool,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: isize) -> i32 {
            // SAFETY: lparam is the &mut Search passed below, alive for the whole EnumWindows call.
            let s = unsafe { &mut *(lparam as *mut Search) };
            let mut owner = 0u32;
            // SAFETY: plain Win32 queries on a window handle EnumWindows just gave us.
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut owner);
                if owner == s.pid && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 && GetWindowTextLengthW(hwnd) > 0 {
                    s.found = true;
                    return 0;
                }
            }
            1
        }
        let mut s = Search { pid, found: false };
        // SAFETY: the callback only touches `s` through lparam while EnumWindows runs.
        unsafe {
            EnumWindows(each, &mut s as *mut Search as isize);
        }
        s.found
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// True when a process whose image name equals `name` runs (Windows: tasklist, else pgrep).
#[allow(dead_code)]
pub fn process_running(name: &str) -> bool {
    if cfg!(windows) {
        let mut c = Command::new("tasklist");
        c.args(["/FI", &format!("IMAGENAME eq {name}"), "/FO", "CSV", "/NH"]);
        no_window(&mut c)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&name.to_lowercase()))
            .unwrap_or(false)
    } else {
        Command::new("pgrep").args(["-x", name]).status().is_ok_and(|s| s.success())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_is_plausible() {
        let mb = super::total_memory_mb();
        assert!(mb >= 512, "{mb}");
    }
}
