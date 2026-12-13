//! Parallel, hash-verified downloads.
//!
//! Each file goes to `<dest>.part`, is hashed while it streams, and is renamed into place only when
//! the hash matches. Files that already exist are skipped when their size matches (content-addressed
//! files such as assets) or their hash matches (everything else).

use crate::http::Http;
use crate::{Error, Result};
use sha1::Digest;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hash {
    Sha1(String),
    Sha512(String),
    None,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub url: String,
    pub dest: PathBuf,
    pub hash: Hash,
    pub size: Option<u64>,
    /// Existing file with the right size is accepted without hashing (asset objects are named by hash).
    pub trust_size: bool,
    /// chmod +x on unix (Java runtime binaries).
    pub executable: bool,
}

impl Job {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>, hash: Hash, size: Option<u64>) -> Self {
        Self { url: url.into(), dest: dest.into(), hash, size, trust_size: false, executable: false }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Progress {
    pub done_files: usize,
    pub total_files: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        if self.total_bytes > 0 {
            (self.done_bytes as f64 / self.total_bytes as f64).min(1.0) as f32
        } else if self.total_files > 0 {
            self.done_files as f32 / self.total_files as f32
        } else {
            1.0
        }
    }
}

/// True when `path` exists and satisfies the job (so it need not be downloaded).
pub fn is_satisfied(job: &Job) -> bool {
    let Ok(meta) = std::fs::metadata(&job.dest) else { return false };
    if !meta.is_file() {
        return false;
    }
    if let Some(size) = job.size {
        if meta.len() != size {
            return false;
        }
        if job.trust_size {
            return true;
        }
    }
    match &job.hash {
        Hash::None => job.size.is_some() || meta.len() > 0,
        Hash::Sha1(h) => crate::hash_file(&job.dest).map(|(s1, _)| s1.eq_ignore_ascii_case(h)).unwrap_or(false),
        Hash::Sha512(h) => crate::hash_file(&job.dest).map(|(_, s5)| s5.eq_ignore_ascii_case(h)).unwrap_or(false),
    }
}

enum Hasher {
    Sha1(sha1::Sha1),
    Sha512(sha2::Sha512),
    None,
}

struct HashingWriter<'a> {
    file: std::io::BufWriter<std::fs::File>,
    hasher: &'a mut Hasher,
}

impl Write for HashingWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        match self.hasher {
            Hasher::Sha1(h) => h.update(&buf[..n]),
            Hasher::Sha512(h) => h.update(&buf[..n]),
            Hasher::None => {}
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Download one job (no skip check). Retries once more on a hash mismatch (CDN hiccup).
pub fn fetch(http: &dyn Http, job: &Job, on_bytes: &dyn Fn(u64)) -> Result<()> {
    let mut last = None;
    for _ in 0..2 {
        match fetch_once(http, job, on_bytes) {
            Ok(()) => return Ok(()),
            Err(e @ Error::HashMismatch { .. }) => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or(Error::Other("download failed".into())))
}

fn fetch_once(http: &dyn Http, job: &Job, on_bytes: &dyn Fn(u64)) -> Result<()> {
    if let Some(parent) = job.dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent.display(), e))?;
    }
    let part = part_path(&job.dest);
    let file = std::fs::File::create(&part).map_err(|e| Error::io(part.display(), e))?;
    let mut hasher = match &job.hash {
        Hash::Sha1(_) => Hasher::Sha1(sha1::Sha1::new()),
        Hash::Sha512(_) => Hasher::Sha512(sha2::Sha512::new()),
        Hash::None => Hasher::None,
    };
    let result = {
        let mut w = HashingWriter { file: std::io::BufWriter::new(file), hasher: &mut hasher };
        let r = http.download_to(&job.url, &mut w, on_bytes);
        let flushed = w.flush().map_err(|e| Error::io(part.display(), e));
        r.and_then(|n| flushed.map(|_| n))
    };
    let n = match result {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    let actual = match hasher {
        Hasher::Sha1(h) => Some(crate::hex(&h.finalize())),
        Hasher::Sha512(h) => Some(crate::hex(&h.finalize())),
        Hasher::None => None,
    };
    let expected = match &job.hash {
        Hash::Sha1(h) | Hash::Sha512(h) => Some(h),
        Hash::None => None,
    };
    let size_ok = job.size.is_none_or(|s| s == n);
    let hash_ok = match (expected, &actual) {
        (Some(e), Some(a)) => e.eq_ignore_ascii_case(a),
        _ => true,
    };
    if !size_ok || !hash_ok {
        let _ = std::fs::remove_file(&part);
        return Err(Error::HashMismatch { what: job.url.clone() });
    }
    #[cfg(unix)]
    if job.executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755));
    }
    replace_file(&part, &job.dest)
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

/// Rename that also works when the target exists on Windows.
pub fn replace_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(to);
    std::fs::rename(from, to).map_err(|e| Error::io(to.display(), e))
}

/// Runs all jobs with `concurrency` workers. Already satisfied files are skipped (and counted as
/// done). Stops early on the first error or when `cancel` is set.
pub fn run(
    http: &dyn Http,
    jobs: Vec<Job>,
    concurrency: usize,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<()> {
    // Deduplicate destinations (libraries shared between vanilla and loader, identical assets).
    let mut seen = std::collections::HashSet::new();
    let jobs: Vec<Job> = jobs.into_iter().filter(|j| seen.insert(j.dest.clone())).collect();
    let total_files = jobs.len();
    let total_bytes: u64 = jobs.iter().map(|j| j.size.unwrap_or(0)).sum();
    let done_files = AtomicUsize::new(0);
    let done_bytes = AtomicU64::new(0);
    let next = AtomicUsize::new(0);
    let first_error: Mutex<Option<Error>> = Mutex::new(None);
    let report = || {
        progress(Progress {
            done_files: done_files.load(Ordering::Relaxed),
            total_files,
            done_bytes: done_bytes.load(Ordering::Relaxed).min(total_bytes.max(1)),
            total_bytes,
        })
    };
    report();
    let last_report = Mutex::new(std::time::Instant::now());
    let maybe_report = || {
        if let Ok(mut t) = last_report.try_lock() {
            if t.elapsed().as_millis() >= 80 {
                *t = std::time::Instant::now();
                report();
            }
        }
    };

    std::thread::scope(|scope| {
        for _ in 0..concurrency.clamp(1, 32) {
            scope.spawn(|| {
                loop {
                    if cancel.load(Ordering::Relaxed) || first_error.lock().map(|e| e.is_some()).unwrap_or(true) {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(i) else { return };
                    let result = if is_satisfied(job) {
                        done_bytes.fetch_add(job.size.unwrap_or(0), Ordering::Relaxed);
                        Ok(())
                    } else {
                        let counted = AtomicU64::new(0);
                        let r = fetch(http, job, &|n| {
                            counted.fetch_add(n, Ordering::Relaxed);
                            done_bytes.fetch_add(n, Ordering::Relaxed);
                            maybe_report();
                        });
                        // Keep totals right when the size was unknown or a retry re-counted bytes.
                        let c = counted.load(Ordering::Relaxed);
                        let expected = job.size.unwrap_or(c);
                        if c > expected {
                            done_bytes.fetch_sub(c - expected, Ordering::Relaxed);
                        } else if c < expected && r.is_ok() {
                            done_bytes.fetch_add(expected - c, Ordering::Relaxed);
                        }
                        r
                    };
                    match result {
                        Ok(()) => {
                            done_files.fetch_add(1, Ordering::Relaxed);
                            maybe_report();
                        }
                        Err(e) => {
                            if let Ok(mut slot) = first_error.lock() {
                                slot.get_or_insert(e);
                            }
                            return;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = first_error.into_inner().ok().flatten() {
        return Err(e);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    report();
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::meta::HttpGet;
    use std::collections::HashMap;

    /// URL -> body; counts requests.
    pub struct MemHttp {
        pub files: HashMap<String, Vec<u8>>,
        pub hits: AtomicUsize,
    }

    impl HttpGet for MemHttp {
        fn get(&self, url: &str) -> Result<Vec<u8>> {
            self.hits.fetch_add(1, Ordering::Relaxed);
            self.files
                .get(url)
                .cloned()
                .ok_or_else(|| Error::Http { url: url.into(), message: "404".into(), status: Some(404) })
        }
    }
    impl Http for MemHttp {
        fn post_json(&self, url: &str, _body: &serde_json::Value) -> Result<Vec<u8>> {
            self.get(url)
        }
    }

    fn mem(entries: &[(&str, &[u8])]) -> MemHttp {
        MemHttp {
            files: entries.iter().map(|(u, b)| (u.to_string(), b.to_vec())).collect(),
            hits: AtomicUsize::new(0),
        }
    }

    #[test]
    fn downloads_verifies_and_skips() {
        let dir = tempfile::tempdir().unwrap();
        let http = mem(&[("u/a", b"hello"), ("u/b", b"world!")]);
        let jobs = vec![
            Job::new("u/a", dir.path().join("x/a"), Hash::Sha1(crate::sha1_hex(b"hello")), Some(5)),
            Job::new("u/b", dir.path().join("b"), Hash::Sha512(crate::sha512_hex(b"world!")), Some(6)),
        ];
        let cancel = AtomicBool::new(false);
        let last = Mutex::new(Progress::default());
        run(&http, jobs.clone(), 4, &cancel, &|p| *last.lock().unwrap() = p).unwrap();
        assert_eq!(std::fs::read(dir.path().join("x/a")).unwrap(), b"hello");
        let p = *last.lock().unwrap();
        assert_eq!((p.done_files, p.total_files, p.done_bytes, p.total_bytes), (2, 2, 11, 11));
        // Second run: nothing is fetched again.
        run(&http, jobs, 4, &cancel, &|_| {}).unwrap();
        assert_eq!(http.hits.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn bad_hash_is_rejected_and_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let http = mem(&[("u/a", b"tampered")]);
        let job = Job::new("u/a", dir.path().join("a"), Hash::Sha1(crate::sha1_hex(b"hello")), None);
        let e = run(&http, vec![job], 1, &AtomicBool::new(false), &|_| {}).unwrap_err();
        assert!(matches!(e, Error::HashMismatch { .. }));
        assert!(!dir.path().join("a").exists());
        assert!(!dir.path().join("a.part").exists());
    }

    #[test]
    fn corrupt_existing_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), b"hellx").unwrap();
        let http = mem(&[("u/a", b"hello")]);
        let job = Job::new("u/a", dir.path().join("a"), Hash::Sha1(crate::sha1_hex(b"hello")), Some(5));
        run(&http, vec![job], 1, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(std::fs::read(dir.path().join("a")).unwrap(), b"hello");
    }

    #[test]
    fn missing_url_fails() {
        let dir = tempfile::tempdir().unwrap();
        let http = mem(&[]);
        let job = Job::new("u/none", dir.path().join("a"), Hash::None, None);
        assert!(run(&http, vec![job], 2, &AtomicBool::new(false), &|_| {}).is_err());
    }
}
