//! Vesper launcher core: everything that is not UI and not account handling.
//!
//! - [`paths`]: per-OS data/instance directories
//! - [`platform`]: OS/arch in Mojang's vocabulary
//! - [`rules`]: Mojang library/argument rules
//! - [`version`]: version manifest, version JSON, Fabric profile merge
//! - [`java`]: Mojang Java runtime manifest lookup + install
//! - [`http`]: transport trait (GET/POST/stream) with the ureq implementation
//! - [`download`]: parallel, hash-verified downloads
//! - [`meta`]: metadata client for the manifests above
//! - [`install`]: makes a game version playable (version JSON, jars, libraries, assets, Java)
//! - [`instance`]: instance configs and the instance store (create/rename/duplicate/delete)
//! - [`settings`]: launcher-wide settings
//! - [`launch`]: launch command builder
//! - [`run`]: spawns the game, streams and redacts its log, detects the title screen and crashes
//! - [`crash`]: crash report analysis ("which mod probably did it")
//! - [`secret`]: redacting access-token type

pub mod crash;
pub mod download;
pub mod http;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod meta;
pub mod paths;
pub mod platform;
pub mod rules;
pub mod run;
pub mod secret;
pub mod settings;
pub mod version;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("http error for {url}: {message}")]
    Http { url: String, message: String, status: Option<u16> },
    #[error("invalid JSON from {what}: {source}")]
    Json {
        what: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("sha1 mismatch for {what}: expected {expected}, got {actual}")]
    Sha1Mismatch { what: String, expected: String, actual: String },
    #[error("checksum mismatch for {what}")]
    HashMismatch { what: String },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("no home/data directory for this user")]
    NoDataDir,
    #[error("file error: {0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn io(what: impl std::fmt::Display, e: std::io::Error) -> Self {
        Error::Io(format!("{what}: {e}"))
    }
    pub fn is_not_found(&self) -> bool {
        matches!(self, Error::Http { status: Some(404), .. } | Error::NotFound(_))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex(&Sha1::digest(bytes))
}

pub fn sha512_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha512};
    hex(&Sha512::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// sha1 + sha512 of a file, streamed.
pub fn hash_file(path: &std::path::Path) -> Result<(String, String)> {
    use sha1::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| Error::io(path.display(), e))?;
    let mut s1 = sha1::Sha1::new();
    let mut s5 = sha2::Sha512::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| Error::io(path.display(), e))?;
        if n == 0 {
            break;
        }
        s1.update(&buf[..n]);
        s5.update(&buf[..n]);
    }
    Ok((hex(&s1.finalize()), hex(&s5.finalize())))
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Copies a directory tree. `skip` gets each entry's path relative to `from`.
pub fn copy_dir(from: &std::path::Path, to: &std::path::Path, skip: &dyn Fn(&std::path::Path) -> bool) -> Result<()> {
    fn walk(base: &std::path::Path, cur: &std::path::Path, to: &std::path::Path, skip: &dyn Fn(&std::path::Path) -> bool) -> Result<()> {
        std::fs::create_dir_all(to).map_err(|e| Error::io(to.display(), e))?;
        let rd = std::fs::read_dir(cur).map_err(|e| Error::io(cur.display(), e))?;
        for entry in rd.flatten() {
            let p = entry.path();
            let rel = p.strip_prefix(base).unwrap_or(&p).to_path_buf();
            if skip(&rel) {
                continue;
            }
            let dest = to.join(entry.file_name());
            let ft = entry.file_type().map_err(|e| Error::io(p.display(), e))?;
            if ft.is_dir() {
                walk(base, &p, &dest, skip)?;
            } else if ft.is_file() {
                std::fs::copy(&p, &dest).map_err(|e| Error::io(p.display(), e))?;
            }
        }
        Ok(())
    }
    walk(from, from, to, skip)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashes() {
        assert_eq!(super::sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert!(super::sha512_hex(b"abc").starts_with("ddaf35a193617aba"));
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        let (s1, s5) = super::hash_file(&p).unwrap();
        assert_eq!(s1, super::sha1_hex(b"abc"));
        assert_eq!(s5, super::sha512_hex(b"abc"));
    }

    #[test]
    fn copy_dir_skips() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(a.path().join("x/y")).unwrap();
        std::fs::write(a.path().join("x/y/f.txt"), b"1").unwrap();
        std::fs::create_dir_all(a.path().join("natives")).unwrap();
        std::fs::write(a.path().join("natives/n.dll"), b"1").unwrap();
        super::copy_dir(a.path(), &b.path().join("c"), &|rel| rel.starts_with("natives")).unwrap();
        assert!(b.path().join("c/x/y/f.txt").is_file());
        assert!(!b.path().join("c/natives").exists());
    }
}
