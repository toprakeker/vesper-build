//! File helpers. Every function here reads the source side only; writes go to the destination.

use crate::{ImportError, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// True for symlinks and (on Windows) junctions. Never follows them.
pub fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// Total size and file count below `p` (a file or a folder). Links inside are not followed.
pub fn tree_size(p: &Path, skip: &dyn Fn(&Path) -> bool) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(p) else { return (0, 0) };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if meta.is_file() {
        return (meta.len(), 1);
    }
    let mut size = 0;
    let mut files = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if skip(&path) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                size += e.metadata().map(|m| m.len()).unwrap_or(0);
                files += 1;
            }
        }
    }
    (size, files)
}

/// Byte-level progress shared by a whole import.
pub struct Meter<'a> {
    pub done: u64,
    pub total: u64,
    pub files: u64,
    pub cancel: &'a AtomicBool,
    pub on: &'a (dyn Fn(u64, u64, &str) + Sync),
    last_report: u64,
}

impl<'a> Meter<'a> {
    pub fn new(total: u64, cancel: &'a AtomicBool, on: &'a (dyn Fn(u64, u64, &str) + Sync)) -> Self {
        Self { done: 0, total, files: 0, cancel, on, last_report: 0 }
    }

    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) { Err(ImportError::Cancelled) } else { Ok(()) }
    }

    pub fn add(&mut self, bytes: u64, label: &str) {
        self.done += bytes;
        self.files += 1;
        // Report about every 4 MB or every 25 files, plus at the end.
        if self.done - self.last_report >= 4 << 20 || self.files % 25 == 0 || self.done >= self.total {
            self.last_report = self.done;
            (self.on)(self.done, self.total.max(self.done), label);
        }
    }

    pub fn report(&self, label: &str) {
        (self.on)(self.done, self.total.max(self.done), label);
    }
}

/// Copies one file (read-only on the source; `std::fs::copy` opens it for reading).
pub fn copy_file(src: &Path, dst: &Path, meter: &mut Meter) -> Result<u64> {
    meter.check()?;
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p).map_err(|e| ImportError::io(p.display(), e))?;
    }
    let n = std::fs::copy(src, dst).map_err(|e| ImportError::io(src.display(), e))?;
    meter.add(n, &src.file_name().unwrap_or_default().to_string_lossy());
    Ok(n)
}

/// Copies a folder tree. Links inside the source are skipped (never followed), as are paths for
/// which `skip` returns true. Returns the number of skipped files.
pub fn copy_tree(src: &Path, dst: &Path, skip: &dyn Fn(&Path) -> bool, meter: &mut Meter) -> Result<u64> {
    let mut skipped = 0;
    std::fs::create_dir_all(dst).map_err(|e| ImportError::io(dst.display(), e))?;
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((from, to)) = stack.pop() {
        let rd = std::fs::read_dir(&from).map_err(|e| ImportError::io(from.display(), e))?;
        for e in rd.flatten() {
            let path = e.path();
            if skip(&path) {
                skipped += 1;
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let target = to.join(e.file_name());
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                std::fs::create_dir_all(&target).map_err(|err| ImportError::io(target.display(), err))?;
                stack.push((path, target));
            } else if ft.is_file() {
                copy_file(&path, &target, meter)?;
            }
        }
    }
    Ok(skipped)
}

/// Makes `link` point at the folder `target`: a symlink on Unix, a directory junction on Windows
/// (no admin rights or developer mode needed). `link` must not exist yet.
pub fn link_dir(target: &Path, link: &Path) -> Result<()> {
    if let Some(p) = link.parent() {
        std::fs::create_dir_all(p).map_err(|e| ImportError::io(p.display(), e))?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|e| ImportError::io(link.display(), e))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // cmd reads "/x" inside a path as a switch: hand mklink backslash-only paths.
        let win = |p: &Path| PathBuf::from(p.as_os_str().to_string_lossy().replace('/', "\\"));
        let out = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(win(link))
            .arg(win(target))
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| ImportError::io("mklink", e))?;
        if out.status.success() && is_link(link) {
            Ok(())
        } else {
            Err(ImportError::Other(format!(
                "could not link {}: {}",
                link.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = target;
        Err(ImportError::Other(format!("links are not supported here ({})", link.display())))
    }
}

/// Removes a link itself (symlink file, symlink dir or junction) without touching what it points to.
pub fn remove_link(p: &Path) -> std::io::Result<()> {
    std::fs::remove_file(p).or_else(|_| std::fs::remove_dir(p))
}

/// Deletes a folder tree we created, unlinking (not entering) any links inside first.
pub fn remove_tree_safely(root: &Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if is_link(&p) {
                let _ = remove_link(&p);
            } else if p.is_dir() {
                stack.push(p);
            }
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_link_leave_the_source_alone() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir_all(src.join("a/b")).unwrap();
        std::fs::write(src.join("a/b/f.txt"), b"hello").unwrap();
        std::fs::write(src.join("top.txt"), b"x").unwrap();
        assert_eq!(tree_size(&src, &|_| false), (6, 2));
        let cancel = AtomicBool::new(false);
        let on = |_: u64, _: u64, _: &str| {};
        let mut m = Meter::new(6, &cancel, &on);
        let dst = d.path().join("dst");
        copy_tree(&src, &dst, &|p| p.ends_with("top.txt"), &mut m).unwrap();
        assert_eq!(std::fs::read(dst.join("a/b/f.txt")).unwrap(), b"hello");
        assert!(!dst.join("top.txt").exists());
        assert_eq!(m.done, 5);

        let l = d.path().join("inst/linked");
        link_dir(&src.join("a"), &l).unwrap();
        assert!(is_link(&l));
        assert_eq!(std::fs::read(l.join("b/f.txt")).unwrap(), b"hello");
        remove_tree_safely(&d.path().join("inst"));
        assert!(!d.path().join("inst").exists());
        assert_eq!(std::fs::read(src.join("a/b/f.txt")).unwrap(), b"hello", "link target survives");

        cancel.store(true, Ordering::Relaxed);
        let mut m = Meter::new(6, &cancel, &on);
        assert!(matches!(copy_tree(&src, &d.path().join("c"), &|_| false, &mut m), Err(ImportError::Cancelled)));
    }
}
