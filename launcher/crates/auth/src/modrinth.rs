//! Read-only reader for the Modrinth App's `app.db` (`minecraft_users` table).
//!
//! Primary path: open the live database with `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only`, run
//! one SELECT, close. SQLite then only takes a shared read lock (in `app.db-shm`); it never writes
//! the database or the WAL. If that open fails (locked, odd filesystem), fall back to copying
//! `app.db` + `-wal` + `-shm` into a private temp dir, reading the copy, then wiping it.

use crate::{Account, AccountSource, AuthError, jwt};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};
use std::time::Duration;
use vesper_core::platform::{Os, Platform};
use vesper_core::secret::AccessToken;

const APP_DIR: &str = "ModrinthApp";
const DB_FILE: &str = "app.db";
const FLATPAK_DIR: &str = ".var/app/com.modrinth.ModrinthApp/data";

/// Columns Vesper relies on. `refresh_token` is intentionally not selected.
const REQUIRED_COLUMNS: [&str; 5] = ["uuid", "active", "username", "access_token", "expires"];

#[derive(Debug, Clone)]
pub struct ModrinthAppSource {
    pub db_path: PathBuf,
}

/// Candidate database paths in lookup order.
///
/// `THESEUS_CONFIG_DIR` (Modrinth's own override) wins; then `<data dir>/ModrinthApp`; on Linux
/// also the Flatpak location.
pub fn candidates(theseus_config_dir: Option<&Path>, data_dir: Option<&Path>, home: Option<&Path>, os: Os) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = theseus_config_dir {
        out.push(dir.join(DB_FILE));
    }
    if let Some(d) = data_dir {
        out.push(d.join(APP_DIR).join(DB_FILE));
    }
    if os == Os::Linux {
        if let Some(h) = home {
            out.push(h.join(FLATPAK_DIR).join(APP_DIR).join(DB_FILE));
        }
    }
    out
}

impl ModrinthAppSource {
    pub fn at(db_path: impl Into<PathBuf>) -> Self {
        Self { db_path: db_path.into() }
    }

    /// Find the Modrinth App database for the current user.
    pub fn discover() -> Result<Self, AuthError> {
        let theseus = std::env::var_os("THESEUS_CONFIG_DIR").map(PathBuf::from);
        let base = directories::BaseDirs::new();
        let list = candidates(
            theseus.as_deref(),
            base.as_ref().map(|b| b.data_dir()),
            base.as_ref().map(|b| b.home_dir()),
            Platform::current().os,
        );
        list.iter()
            .find(|p| p.is_file())
            .map(|p| Self::at(p.clone()))
            .ok_or_else(|| {
                AuthError::NotFound(list.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "))
            })
    }

    fn read_live(&self) -> Result<Option<Account>, AuthError> {
        let conn = Connection::open_with_flags(
            &self.db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(sql)?;
        read_active(&conn)
    }

    /// Fallback: read a private snapshot copy. The copy is zero-filled and removed afterwards.
    pub(crate) fn read_snapshot(&self) -> Result<Option<Account>, AuthError> {
        let dir = tempfile::Builder::new()
            .prefix("vesper-mr-")
            .tempdir()
            .map_err(|e| AuthError::Io(e.to_string()))?;
        let result = (|| {
            for suffix in ["", "-wal", "-shm"] {
                let src = PathBuf::from(format!("{}{suffix}", self.db_path.display()));
                if src.is_file() {
                    std::fs::copy(&src, dir.path().join(format!("{DB_FILE}{suffix}")))
                        .map_err(|e| AuthError::Io(e.to_string()))?;
                }
            }
            let conn = Connection::open_with_flags(
                dir.path().join(DB_FILE),
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(sql)?;
            let r = read_active(&conn);
            drop(conn);
            r
        })();
        wipe_dir(dir.path());
        result
    }
}

impl AccountSource for ModrinthAppSource {
    fn name(&self) -> &'static str {
        "Modrinth App"
    }

    fn active_account(&self) -> Result<Option<Account>, AuthError> {
        if !self.db_path.is_file() {
            return Err(AuthError::NotFound(self.db_path.display().to_string()));
        }
        match self.read_live() {
            Ok(a) => Ok(a),
            Err(AuthError::SchemaChanged(e)) => Err(AuthError::SchemaChanged(e)),
            Err(_) => self.read_snapshot(),
        }
    }
}

fn sql(e: rusqlite::Error) -> AuthError {
    AuthError::Sqlite(e.to_string())
}

fn read_active(conn: &Connection) -> Result<Option<Account>, AuthError> {
    conn.busy_timeout(Duration::from_secs(2)).map_err(sql)?;
    conn.pragma_update(None, "query_only", true).map_err(sql)?;

    let mut cols = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT name FROM pragma_table_info('minecraft_users')").map_err(sql)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(sql)?;
        for c in rows {
            cols.push(c.map_err(sql)?);
        }
    }
    if cols.is_empty() {
        return Err(AuthError::SchemaChanged("table minecraft_users missing".into()));
    }
    if let Some(missing) = REQUIRED_COLUMNS.iter().find(|c| !cols.iter().any(|x| x == *c)) {
        return Err(AuthError::SchemaChanged(format!("column minecraft_users.{missing} missing")));
    }

    let row = conn
        .query_row(
            "SELECT uuid, username, access_token, expires FROM minecraft_users WHERE active = 1 LIMIT 1",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    AccessToken::new(r.get::<_, String>(2)?),
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(sql)?;

    let Some((uuid, username, token, expires_col)) = row else { return Ok(None) };
    let claims = jwt::claims(token.expose()).unwrap_or_default();
    let expires_at = claims.exp.map_or(expires_col, |exp| exp.min(expires_col));
    Ok(Some(Account {
        uuid,
        username,
        xuid: claims.xuid,
        expires_at,
        issued_at: claims.iat,
        access_token: token,
    }))
}

/// Overwrite every file in `dir` with zeros before the TempDir removes it.
fn wipe_dir(dir: &Path) {
    use std::io::Write;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if let Ok(len) = std::fs::metadata(&p).map(|m| m.len()) {
                if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&p) {
                    let zeros = vec![0u8; 64 * 1024];
                    let mut left = len;
                    while left > 0 {
                        let n = left.min(zeros.len() as u64) as usize;
                        if f.write_all(&zeros[..n]).is_err() {
                            break;
                        }
                        left -= n as u64;
                    }
                    let _ = f.sync_all();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jwt::fake_jwt;

    /// Builds a database shaped like Modrinth's (same DDL as its init migration), with fake tokens.
    fn fake_db(dir: &Path, rows: &[(&str, bool, &str, &str, i64)]) -> PathBuf {
        let path = dir.join(DB_FILE);
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "wal").unwrap();
        conn.execute_batch(
            "CREATE TABLE minecraft_users (
                uuid TEXT NOT NULL, active INTEGER NOT NULL DEFAULT FALSE, username TEXT NOT NULL,
                access_token TEXT NOT NULL, refresh_token TEXT NOT NULL, expires INTEGER NOT NULL,
                PRIMARY KEY (uuid));",
        )
        .unwrap();
        for (uuid, active, name, token, expires) in rows {
            conn.execute(
                "INSERT INTO minecraft_users VALUES (?1, ?2, ?3, ?4, 'fake-refresh', ?5)",
                rusqlite::params![uuid, active, name, token, expires],
            )
            .unwrap();
        }
        // Keep the connection's WAL un-checkpointed like a running Modrinth App would.
        std::mem::forget(conn);
        path
    }

    const U1: &str = "11111111-2222-3333-4444-555555555555";
    const U2: &str = "66666666-7777-8888-9999-000000000000";

    #[test]
    fn reads_active_account_live() {
        let dir = tempfile::tempdir().unwrap();
        let tok = fake_jwt(2_000_000_000, 1_999_913_600, "2535000000000001");
        let db = fake_db(dir.path(), &[(U2, false, "Alt", "x.y.z", 5), (U1, true, "Steve", &tok, 2_000_000_100)]);
        let src = ModrinthAppSource::at(&db);
        let a = src.read_live().unwrap().unwrap();
        assert_eq!(a.username, "Steve");
        assert_eq!(a.uuid, U1);
        assert_eq!(a.xuid.as_deref(), Some("2535000000000001"));
        assert_eq!(a.expires_at, 2_000_000_000, "earlier of JWT exp and expires column");
        assert_eq!(a.issued_at, Some(1_999_913_600));
        assert_eq!(a.access_token.expose(), tok);
        assert!(!format!("{a:?}").contains(&tok));
    }

    #[test]
    fn snapshot_fallback_reads_wal_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let tok = fake_jwt(2_000_000_000, 1, "1");
        let db = fake_db(dir.path(), &[(U1, true, "Steve", &tok, 2_100_000_000)]);
        let a = ModrinthAppSource::at(&db).read_snapshot().unwrap().unwrap();
        assert_eq!(a.username, "Steve");
        let leftovers = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("vesper-mr-"))
            .count();
        assert_eq!(leftovers, 0, "snapshot dir must be removed");
    }

    #[test]
    fn never_writes_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let db = fake_db(dir.path(), &[(U1, true, "Steve", &fake_jwt(9, 1, "1"), 9)]);
        let before: Vec<_> = ["", "-wal"]
            .iter()
            .map(|s| std::fs::read(format!("{}{s}", db.display())).unwrap())
            .collect();
        let src = ModrinthAppSource::at(&db);
        for _ in 0..3 {
            src.active_account().unwrap();
        }
        let after: Vec<_> = ["", "-wal"]
            .iter()
            .map(|s| std::fs::read(format!("{}{s}", db.display())).unwrap())
            .collect();
        assert!(before == after, "app.db / app.db-wal changed");
    }

    #[test]
    fn non_jwt_token_uses_column_expiry() {
        let dir = tempfile::tempdir().unwrap();
        let db = fake_db(dir.path(), &[(U1, true, "Steve", "opaque", 1234)]);
        let a = ModrinthAppSource::at(&db).active_account().unwrap().unwrap();
        assert_eq!(a.expires_at, 1234);
        assert_eq!(a.xuid, None);
    }

    #[test]
    fn nobody_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let db = fake_db(dir.path(), &[(U1, false, "Steve", "t", 1)]);
        assert!(ModrinthAppSource::at(&db).active_account().unwrap().is_none());
    }

    #[test]
    fn schema_change_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILE);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE minecraft_users (uuid TEXT, active INTEGER, username TEXT, token_blob BLOB, expires INTEGER);").unwrap();
        drop(conn);
        let e = ModrinthAppSource::at(&path).active_account().unwrap_err();
        assert!(matches!(e, AuthError::SchemaChanged(ref m) if m.contains("access_token")), "{e}");

        let empty = dir.path().join("empty.db");
        Connection::open(&empty).unwrap().execute_batch("CREATE TABLE x(a);").unwrap();
        assert!(matches!(ModrinthAppSource::at(&empty).active_account(), Err(AuthError::SchemaChanged(_))));
    }

    #[test]
    fn missing_db() {
        let e = ModrinthAppSource::at("/definitely/not/here/app.db").active_account().unwrap_err();
        assert!(matches!(e, AuthError::NotFound(_)));
    }

    #[test]
    fn candidate_paths() {
        let c = candidates(None, Some(Path::new("/home/u/.local/share")), Some(Path::new("/home/u")), Os::Linux);
        assert_eq!(c[0], PathBuf::from("/home/u/.local/share/ModrinthApp/app.db"));
        assert_eq!(c[1], PathBuf::from("/home/u/.var/app/com.modrinth.ModrinthApp/data/ModrinthApp/app.db"));
        let c = candidates(Some(Path::new("/custom")), Some(Path::new("/Users/u/Library/Application Support")), None, Os::MacOs);
        assert_eq!(c, vec![
            PathBuf::from("/custom/app.db"),
            PathBuf::from("/Users/u/Library/Application Support/ModrinthApp/app.db"),
        ]);
    }
}
