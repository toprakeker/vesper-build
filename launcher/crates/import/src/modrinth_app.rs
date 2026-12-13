//! Modrinth App (Theseus): `<data>/ModrinthApp/profiles/<path>/` is the game dir; the profile list
//! lives in `app.db`.
//!
//! Schemas handled (newest first):
//! - 2026+: `instances` (path, name, last_played, applied_content_set_id) joined with
//!   `instance_content_sets` (game_version, loader, loader_version) and `instance_launch_overrides`
//!   (JSONB `overrides`: `memory.maximum`, `extra_launch_args`)
//! - 2024-2026: `profiles` (path, name, game_version, mod_loader, mod_loader_version, last_played,
//!   override_mc_memory_max, override_extra_launch_args)
//! - before: a `profile.json` in each profile folder
//!
//! `settings.custom_dir` moves the profiles folder. The database is opened read-only with
//! `query_only`; if that fails (locked, odd filesystem) a private copy is read and wiped. Only
//! profile columns are selected; account tables are never touched.

use crate::{LauncherKind, SourceInstance, SourceLoader};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const APP_DIR: &str = "ModrinthApp";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DbProfile {
    pub path: String,
    pub name: String,
    pub game_version: Option<String>,
    pub loader: Option<String>,
    pub loader_version: Option<String>,
    pub last_played: Option<i64>,
    pub memory_mb: Option<u32>,
    pub jvm_args: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DbInfo {
    pub custom_dir: Option<String>,
    pub profiles: Vec<DbProfile>,
}

fn has_table(conn: &Connection, name: &str) -> bool {
    conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(()))
        .is_ok()
}

fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")) else { return Vec::new() };
    let names: Vec<String> = match stmt.query_map([], |r| r.get::<_, String>(0)) {
        Ok(rows) => rows.flatten().collect(),
        Err(_) => Vec::new(),
    };
    names
}

fn json_args(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn read(conn: &Connection) -> rusqlite::Result<DbInfo> {
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.pragma_update(None, "query_only", true)?;
    let mut info = DbInfo::default();
    if has_table(conn, "settings") && columns(conn, "settings").iter().any(|c| c == "custom_dir") {
        info.custom_dir = conn
            .query_row("SELECT custom_dir FROM settings LIMIT 1", [], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty());
    }
    if has_table(conn, "instances") && has_table(conn, "instance_content_sets") {
        let overrides = has_table(conn, "instance_launch_overrides");
        let sql = format!(
            "SELECT i.path, i.name, c.game_version, c.loader, c.loader_version, i.last_played, {} \
             FROM instances i LEFT JOIN instance_content_sets c ON c.id = i.applied_content_set_id {}",
            if overrides { "json(o.overrides)" } else { "NULL" },
            if overrides { "LEFT JOIN instance_launch_overrides o ON o.instance_id = i.id" } else { "" }
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let ov: Option<String> = r.get::<_, Option<String>>(6).ok().flatten();
            let ov: Value = ov.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
            Ok(DbProfile {
                path: r.get(0)?,
                name: r.get(1)?,
                game_version: r.get(2)?,
                loader: r.get(3)?,
                loader_version: r.get(4)?,
                last_played: r.get(5)?,
                memory_mb: ov.pointer("/memory/maximum").and_then(|m| m.as_u64()).map(|m| m as u32),
                jvm_args: json_args(ov.get("extra_launch_args")),
            })
        })?;
        info.profiles = rows.flatten().collect();
    } else if has_table(conn, "profiles") {
        let cols = columns(conn, "profiles");
        let mem = if cols.iter().any(|c| c == "override_mc_memory_max") { "override_mc_memory_max" } else { "NULL" };
        let args = if cols.iter().any(|c| c == "override_extra_launch_args") { "json(override_extra_launch_args)" } else { "NULL" };
        let sql = format!("SELECT path, name, game_version, mod_loader, mod_loader_version, last_played, {mem}, {args} FROM profiles");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let args: Option<String> = r.get::<_, Option<String>>(7).ok().flatten();
            let args: Value = args.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
            Ok(DbProfile {
                path: r.get(0)?,
                name: r.get(1)?,
                game_version: r.get(2)?,
                loader: r.get(3)?,
                loader_version: r.get(4)?,
                last_played: r.get(5)?,
                memory_mb: r.get::<_, Option<i64>>(6).ok().flatten().map(|m| m as u32),
                jvm_args: json_args(Some(&args)),
            })
        })?;
        info.profiles = rows.flatten().collect();
    }
    Ok(info)
}

/// Reads the profile list. Live read-only open first, then a private copy (wiped afterwards).
pub fn read_db(db: &Path) -> Option<DbInfo> {
    if !db.is_file() {
        return None;
    }
    let live = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .and_then(|c| read(&c));
    if let Ok(info) = live {
        return Some(info);
    }
    let dir = tempfile::Builder::new().prefix("vesper-import-").tempdir().ok()?;
    let result = (|| {
        for suffix in ["", "-wal", "-shm"] {
            let src = PathBuf::from(format!("{}{suffix}", db.display()));
            if src.is_file() {
                std::fs::copy(&src, dir.path().join(format!("app.db{suffix}"))).ok()?;
            }
        }
        let conn = Connection::open_with_flags(dir.path().join("app.db"), OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
        let r = read(&conn).ok();
        drop(conn);
        r
    })();
    wipe(dir.path());
    result
}

/// The copy holds the app's whole database (accounts included): zero it before deleting.
fn wipe(dir: &Path) {
    use std::io::Write;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let (Ok(len), Ok(mut f)) = (e.metadata().map(|m| m.len()), std::fs::OpenOptions::new().write(true).open(e.path())) {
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

/// Legacy `profile.json` (before the database).
fn legacy_profile(dir: &Path) -> Option<DbProfile> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join("profile.json")).ok()?).ok()?;
    let m = v.get("metadata").unwrap_or(&v);
    let loader_version = match m.get("loader_version") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Object(o)) => o.get("id").and_then(|x| x.as_str()).map(str::to_owned),
        _ => None,
    };
    Some(DbProfile {
        path: dir.file_name()?.to_string_lossy().into_owned(),
        name: m.get("name").and_then(|x| x.as_str()).unwrap_or_default().to_owned(),
        game_version: m.get("game_version").and_then(|x| x.as_str()).map(str::to_owned),
        loader: m.get("loader").and_then(|x| x.as_str()).map(str::to_owned),
        loader_version,
        ..Default::default()
    })
}

fn to_source(dir: PathBuf, p: &DbProfile) -> SourceInstance {
    let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = if p.name.trim().is_empty() { id.clone() } else { p.name.clone() };
    let mut s = SourceInstance::new(LauncherKind::ModrinthApp, &id, &name, dir);
    s.game_version = p.game_version.clone().filter(|v| !v.is_empty());
    s.loader = SourceLoader::parse(p.loader.as_deref().unwrap_or(""));
    s.loader_version = p.loader_version.clone().filter(|v| !v.is_empty());
    s.last_played = p.last_played;
    s.memory_mb = p.memory_mb.filter(|m| *m >= 512);
    s.jvm_args = p.jvm_args.clone();
    s
}

/// All profiles below a Modrinth App data folder (`.../ModrinthApp`).
pub fn read_root(root: &Path) -> Vec<SourceInstance> {
    let db = read_db(&root.join("app.db")).unwrap_or_default();
    let profiles_dir = db.custom_dir.as_deref().map(|d| PathBuf::from(d).join("profiles")).filter(|p| p.is_dir()).unwrap_or_else(|| root.join("profiles"));
    let by_path: HashMap<&str, &DbProfile> = db.profiles.iter().map(|p| (p.path.as_str(), p)).collect();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&profiles_dir) else { return out };
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let key = e.file_name().to_string_lossy().into_owned();
        let p = by_path.get(key.as_str()).map(|p| (*p).clone()).or_else(|| legacy_profile(&dir)).unwrap_or(DbProfile { path: key.clone(), ..Default::default() });
        out.push(to_source(dir, &p));
    }
    out.sort_by(|a, b| b.last_played.unwrap_or(0).cmp(&a.last_played.unwrap_or(0)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// One profile folder (`.../profiles/<name>`), when its parent's parent holds `app.db`.
pub fn read_profile(dir: &Path) -> Option<SourceInstance> {
    let profiles = dir.parent()?;
    let root = profiles.parent()?;
    let key = dir.file_name()?.to_string_lossy().into_owned();
    let db = read_db(&root.join("app.db"));
    let p = db
        .as_ref()
        .and_then(|d| d.profiles.iter().find(|p| p.path == key).cloned())
        .or_else(|| legacy_profile(dir));
    if p.is_none() && db.is_none() {
        return None;
    }
    Some(to_source(dir.to_path_buf(), &p.unwrap_or(DbProfile { path: key, ..Default::default() })))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A database shaped like the 2026 schema (same table/column names), fake values only.
    pub fn new_schema_db(path: &Path, rows: &[(&str, &str, &str, &str, Option<&str>, Option<i64>)]) {
        let c = Connection::open(path).unwrap();
        c.pragma_update(None, "journal_mode", "wal").unwrap();
        c.execute_batch(
            "CREATE TABLE settings (max_concurrent_writes INTEGER, custom_dir TEXT NULL);
             INSERT INTO settings VALUES (10, NULL);
             CREATE TABLE minecraft_users (uuid TEXT, active INTEGER, username TEXT, access_token TEXT, refresh_token TEXT, expires INTEGER);
             INSERT INTO minecraft_users VALUES ('u', 1, 'Steve', 'secret-token', 'secret-refresh', 1);
             CREATE TABLE instances (id TEXT NOT NULL, path TEXT NOT NULL, applied_content_set_id TEXT NULL, install_stage TEXT NOT NULL,
                launcher_feature_version TEXT NOT NULL, name TEXT NOT NULL, icon_path TEXT NULL, created INTEGER NOT NULL,
                modified INTEGER NOT NULL, last_played INTEGER NULL, PRIMARY KEY (id));
             CREATE TABLE instance_content_sets (id TEXT NOT NULL, instance_id TEXT NOT NULL, name TEXT NOT NULL, source_kind TEXT NOT NULL,
                status TEXT NOT NULL, game_version TEXT NOT NULL, protocol_version INTEGER NULL, loader TEXT NOT NULL,
                loader_version TEXT NULL, created INTEGER NOT NULL, modified INTEGER NOT NULL, PRIMARY KEY (id));
             CREATE TABLE instance_launch_overrides (instance_id TEXT NOT NULL, overrides JSONB NOT NULL, PRIMARY KEY (instance_id));",
        )
        .unwrap();
        for (i, (path, name, game, loader, lv, played)) in rows.iter().enumerate() {
            let id = format!("i{i}");
            let set = format!("s{i}");
            c.execute(
                "INSERT INTO instances VALUES (?1, ?2, ?3, 'installed', 'x', ?4, NULL, 0, 0, ?5)",
                rusqlite::params![id, path, set, name, played],
            )
            .unwrap();
            c.execute(
                "INSERT INTO instance_content_sets VALUES (?1, ?2, 'default', 'local', 'applied', ?3, NULL, ?4, ?5, 0, 0)",
                rusqlite::params![set, id, game, loader, lv],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO instance_launch_overrides VALUES ('i0', jsonb('{\"memory\":{\"maximum\":6144},\"extra_launch_args\":[\"-Dx=1\"]}'))",
            [],
        )
        .unwrap();
        std::mem::forget(c);
    }

    #[test]
    fn reads_new_schema_and_skips_accounts() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join(APP_DIR);
        for p in ["Midnight", "Forge pack", "loose"] {
            std::fs::create_dir_all(root.join("profiles").join(p).join("mods")).unwrap();
        }
        new_schema_db(
            &root.join("app.db"),
            &[
                ("Midnight", "Midnight", "1.21.11", "fabric", Some("0.18.4"), Some(200)),
                ("Forge pack", "Forge pack", "1.20.1", "forge", Some("47.3.0"), Some(100)),
            ],
        );
        let before = std::fs::read(root.join("app.db")).unwrap();
        let list = read_root(&root);
        assert_eq!(list.len(), 3);
        let m = &list[0];
        assert_eq!((m.name.as_str(), m.game_version.as_deref(), m.loader_version.as_deref()), ("Midnight", Some("1.21.11"), Some("0.18.4")));
        assert_eq!(m.loader, SourceLoader::Fabric);
        assert_eq!(m.memory_mb, Some(6144));
        assert_eq!(m.jvm_args, vec!["-Dx=1"]);
        assert_eq!(list[1].loader, SourceLoader::Forge);
        assert_eq!(list[2].name, "loose");
        assert!(list[2].unsupported().is_some(), "no version known");
        assert_eq!(std::fs::read(root.join("app.db")).unwrap(), before, "app.db unchanged");
        let one = read_profile(&root.join("profiles/Midnight")).unwrap();
        assert_eq!(one.game_version.as_deref(), Some("1.21.11"));
    }

    #[test]
    fn old_profiles_table_and_profile_json() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join(APP_DIR);
        std::fs::create_dir_all(root.join("profiles/A")).unwrap();
        std::fs::create_dir_all(root.join("profiles/B")).unwrap();
        let c = Connection::open(root.join("app.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE profiles (path TEXT, install_stage TEXT, name TEXT, game_version TEXT, mod_loader TEXT, mod_loader_version TEXT,
                last_played INTEGER, override_mc_memory_max INTEGER, override_extra_launch_args JSONB);
             INSERT INTO profiles VALUES ('A', 'installed', 'Alpha', '1.21.4', 'fabric', '0.16.9', 5, 3072, jsonb('[]'));",
        )
        .unwrap();
        drop(c);
        std::fs::write(
            root.join("profiles/B/profile.json"),
            br#"{"metadata":{"name":"Beta","game_version":"1.20.1","loader":"quilt","loader_version":{"id":"0.20.0"}}}"#,
        )
        .unwrap();
        let mut list = read_root(&root);
        list.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(list[0].name, "Alpha");
        assert_eq!(list[0].memory_mb, Some(3072));
        assert_eq!(list[1].name, "Beta");
        assert_eq!(list[1].loader, SourceLoader::Quilt);
        assert_eq!(list[1].loader_version.as_deref(), Some("0.20.0"));
    }
}
