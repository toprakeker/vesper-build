//! Where Microsoft sign-ins keep their secrets (refresh token, Minecraft token): the OS secure
//! store through the `keyring` crate (Windows Credential Manager, macOS Keychain, Linux Secret
//! Service). On Linux without a Secret Service (headless, minimal desktops) a user-only (0600)
//! file is the fallback. Secrets are never written to the normal config or to logs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vesper_core::secret::AccessToken;

/// Service name the entries live under (Credential Manager target `<key>.dev.vesper.launcher`).
pub const SERVICE: &str = "dev.vesper.launcher";
/// Windows Credential Manager blobs are capped at 2560 bytes; larger values are split.
const CHUNK: usize = 1800;
const CHUNK_HEADER: &str = "vesper-chunks:";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StoreError(pub String);

pub trait SecretStore: Send + Sync {
    /// "Windows Credential Manager", "file", ... for the settings page.
    fn name(&self) -> &'static str;
    fn get(&self, key: &str) -> Result<Option<AccessToken>, StoreError>;
    /// Replaces the value in one step (a reader sees the old or the new value, never a mix).
    fn set(&self, key: &str, value: &str) -> Result<(), StoreError>;
    fn delete(&self, key: &str) -> Result<(), StoreError>;
}

pub fn refresh_key(uuid: &str) -> String {
    format!("msa-refresh:{uuid}")
}

pub fn mc_token_key(uuid: &str) -> String {
    format!("mc-token:{uuid}")
}

// ---------------------------------------------------------------- OS keyring

pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    pub fn new(service: &str) -> Self {
        Self { service: service.to_owned() }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, StoreError> {
        keyring::Entry::new(&self.service, key).map_err(|e| StoreError(e.to_string()))
    }

    fn raw_get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        match self.entry(key)?.get_secret() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }

    fn raw_set(&self, key: &str, value: &[u8]) -> Result<(), StoreError> {
        self.entry(key)?.set_secret(value).map_err(|e| StoreError(e.to_string()))
    }

    fn raw_delete(&self, key: &str) {
        if let Ok(e) = self.entry(key) {
            let _ = e.delete_credential();
        }
    }

    fn chunks_of(header: &[u8]) -> Option<(String, usize)> {
        let s = std::str::from_utf8(header).ok()?.strip_prefix(CHUNK_HEADER)?;
        let (generation, n) = s.split_once(':')?;
        Some((generation.to_owned(), n.parse().ok()?))
    }

    fn drop_chunks(&self, key: &str, header: Option<Vec<u8>>) {
        if let Some((generation, n)) = header.as_deref().and_then(Self::chunks_of) {
            for i in 0..n {
                self.raw_delete(&format!("{key}#{generation}#{i}"));
            }
        }
    }
}

impl SecretStore for KeyringStore {
    fn name(&self) -> &'static str {
        if cfg!(windows) {
            "Windows Credential Manager"
        } else if cfg!(target_os = "macos") {
            "macOS Keychain"
        } else {
            "Secret Service"
        }
    }

    fn get(&self, key: &str) -> Result<Option<AccessToken>, StoreError> {
        let Some(head) = self.raw_get(key)? else { return Ok(None) };
        let bytes = match Self::chunks_of(&head) {
            None => head,
            Some((generation, n)) => {
                let mut all = Vec::new();
                for i in 0..n {
                    let part = self.raw_get(&format!("{key}#{generation}#{i}"))?.ok_or_else(|| StoreError(format!("{key}: chunk {i} missing")))?;
                    all.extend_from_slice(&part);
                }
                all
            }
        };
        String::from_utf8(bytes).map(|s| Some(AccessToken::new(s))).map_err(|_| StoreError(format!("{key}: not text")))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let old = self.raw_get(key).ok().flatten();
        if value.len() <= CHUNK {
            self.raw_set(key, value.as_bytes())?;
        } else {
            // New chunks under a fresh generation first; the header write is the switch-over.
            let generation = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            let parts: Vec<&[u8]> = value.as_bytes().chunks(CHUNK).collect();
            for (i, p) in parts.iter().enumerate() {
                self.raw_set(&format!("{key}#{generation}#{i}"), p)?;
            }
            self.raw_set(key, format!("{CHUNK_HEADER}{generation}:{}", parts.len()).as_bytes())?;
        }
        self.drop_chunks(key, old);
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), StoreError> {
        let old = self.raw_get(key).ok().flatten();
        self.raw_delete(key);
        self.drop_chunks(key, old);
        Ok(())
    }
}

// ---------------------------------------------------------------- 0600 file (Linux fallback)

/// JSON map in one user-only file, replaced atomically (temp file + rename) on every write.
pub struct FileStore {
    path: PathBuf,
    lock: std::sync::Mutex<()>,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), lock: std::sync::Mutex::new(()) }
    }

    fn load(&self) -> BTreeMap<String, String> {
        std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, map: &BTreeMap<String, String>) -> Result<(), StoreError> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| StoreError(e.to_string()))?;
        let tmp = self.path.with_extension("tmp");
        let json = serde_json::to_vec(map).map_err(|e| StoreError(e.to_string()))?;
        write_private(&tmp, &json).map_err(|e| StoreError(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| StoreError(e.to_string()))
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let _ = std::fs::remove_file(path);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

impl SecretStore for FileStore {
    fn name(&self) -> &'static str {
        "file (0600)"
    }

    fn get(&self, key: &str) -> Result<Option<AccessToken>, StoreError> {
        let _g = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self.load().remove(key).map(AccessToken::new))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let _g = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load();
        map.insert(key.to_owned(), value.to_owned());
        self.save(&map)
    }

    fn delete(&self, key: &str) -> Result<(), StoreError> {
        let _g = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load();
        if map.remove(key).is_some() {
            self.save(&map)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- memory (tests)

#[derive(Default)]
pub struct MemoryStore {
    map: std::sync::Mutex<BTreeMap<String, String>>,
}

impl SecretStore for MemoryStore {
    fn name(&self) -> &'static str {
        "memory"
    }
    fn get(&self, key: &str) -> Result<Option<AccessToken>, StoreError> {
        Ok(self.map.lock().unwrap().get(key).cloned().map(AccessToken::new))
    }
    fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.map.lock().unwrap().insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.map.lock().unwrap().remove(key);
        Ok(())
    }
}

// ---------------------------------------------------------------- choosing one

/// Writes, reads back and deletes a probe value.
pub fn works(store: &dyn SecretStore) -> bool {
    let key = "vesper-probe";
    let ok = store.set(key, "probe").is_ok() && store.get(key).ok().flatten().is_some_and(|v| v.expose() == "probe");
    let _ = store.delete(key);
    ok
}

/// `primary` if it works; otherwise the 0600 file at `fallback` when `allow_fallback` (Linux), else
/// `primary` anyway so its errors reach the user.
pub fn choose(primary: Box<dyn SecretStore>, fallback: &Path, allow_fallback: bool) -> Box<dyn SecretStore> {
    if works(primary.as_ref()) || !allow_fallback {
        primary
    } else {
        Box::new(FileStore::new(fallback))
    }
}

/// The store for this machine. `root` is the Vesper data folder (the fallback file lives there).
/// `VESPER_SECRET_STORE=file` forces the file store (headless test boxes).
pub fn open_default(root: &Path) -> Box<dyn SecretStore> {
    let file = root.join("secrets.json");
    if std::env::var("VESPER_SECRET_STORE").is_ok_and(|v| v == "file") {
        return Box::new(FileStore::new(file));
    }
    let linux_like = cfg!(unix) && !cfg!(target_os = "macos");
    choose(Box::new(KeyringStore::new(SERVICE)), &file, linux_like)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;
    impl SecretStore for Broken {
        fn name(&self) -> &'static str {
            "broken"
        }
        fn get(&self, _: &str) -> Result<Option<AccessToken>, StoreError> {
            Err(StoreError("no secret service".into()))
        }
        fn set(&self, _: &str, _: &str) -> Result<(), StoreError> {
            Err(StoreError("no secret service".into()))
        }
        fn delete(&self, _: &str) -> Result<(), StoreError> {
            Ok(())
        }
    }

    #[test]
    fn falls_back_to_a_private_file_when_the_keyring_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secrets.json");
        let s = choose(Box::new(Broken), &file, true);
        assert_eq!(s.name(), "file (0600)");
        s.set("msa-refresh:abc", "M.R3_secret-refresh").unwrap();
        assert_eq!(s.get("msa-refresh:abc").unwrap().unwrap().expose(), "M.R3_secret-refresh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        s.delete("msa-refresh:abc").unwrap();
        assert!(s.get("msa-refresh:abc").unwrap().is_none());
        assert!(!dir.path().join("secrets.tmp").exists(), "temp file renamed away");
        // Without the fallback the broken store stays (its errors surface).
        assert_eq!(choose(Box::new(Broken), &file, false).name(), "broken");
        // A working primary is kept.
        assert_eq!(choose(Box::new(MemoryStore::default()), &file, true).name(), "memory");
    }

    #[test]
    fn chunk_headers_parse() {
        assert_eq!(KeyringStore::chunks_of(b"vesper-chunks:1a2b:3"), Some(("1a2b".into(), 3)));
        assert_eq!(KeyringStore::chunks_of(b"eyJhbGciOi"), None);
    }

    #[test]
    fn secrets_print_redacted() {
        let s = MemoryStore::default();
        s.set("k", "very-secret-value").unwrap();
        assert!(!format!("{:?}", s.get("k").unwrap()).contains("very-secret"));
    }
}
