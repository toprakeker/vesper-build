//! The official Minecraft Launcher: `.minecraft/launcher_profiles.json` (and the Microsoft Store
//! launcher's `launcher_profiles_microsoft_store.json`). Each profile has `name`, `type`
//! (`latest-release`, `latest-snapshot`, `custom`), `lastVersionId` and an optional `gameDir`
//! (default: `.minecraft` itself).

use crate::{LauncherKind, SourceInstance, SourceLoader, SourceNote};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Game version + loader from a version id, using the version JSON's `inheritsFrom` when the id
/// itself does not say.
pub fn parse_version_id(root: &Path, id: &str) -> (Option<String>, SourceLoader, Option<String>, Vec<SourceNote>) {
    let mut notes = Vec::new();
    let inherits = || -> Option<String> {
        let v: Value = serde_json::from_slice(&std::fs::read(root.join("versions").join(id).join(format!("{id}.json"))).ok()?).ok()?;
        v.get("inheritsFrom").and_then(|x| x.as_str()).map(str::to_owned)
    };
    for (prefix, loader) in [("fabric-loader-", SourceLoader::Fabric), ("quilt-loader-", SourceLoader::Quilt)] {
        if let Some(rest) = id.strip_prefix(prefix) {
            // "<loader version>-<game version>"; the loader version has no '-' in practice.
            if let Some((lv, game)) = rest.split_once('-') {
                return (Some(game.to_owned()), loader, Some(lv.to_owned()), notes);
            }
        }
    }
    if let Some(rest) = id.strip_prefix("neoforge-") {
        return (inherits(), SourceLoader::NeoForge, Some(rest.to_owned()), notes);
    }
    if let Some((game, rest)) = id.split_once("-forge-").or_else(|| id.split_once("-forge")) {
        return (Some(game.to_owned()), SourceLoader::Forge, Some(rest.trim_start_matches('-').to_owned()).filter(|s| !s.is_empty()), notes);
    }
    if let Some((game, _)) = id.split_once("-OptiFine") {
        notes.push(SourceNote::OptiFine);
        return (Some(game.to_owned()), SourceLoader::Vanilla, None, notes);
    }
    match inherits() {
        Some(parent) => (Some(parent), SourceLoader::Other(id.to_owned()), None, notes),
        None => (Some(id.to_owned()), SourceLoader::Vanilla, None, notes),
    }
}

/// Newest installed release (or snapshot) in `versions/`, by `releaseTime`.
pub fn newest_installed(root: &Path, snapshot: bool) -> Option<String> {
    let rd = std::fs::read_dir(root.join("versions")).ok()?;
    let mut best: Option<(String, String)> = None;
    for e in rd.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let Ok(bytes) = std::fs::read(e.path().join(format!("{id}.json"))) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if v.get("inheritsFrom").is_some() {
            continue;
        }
        let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if kind != if snapshot { "snapshot" } else { "release" } && !(snapshot && kind == "release") {
            continue;
        }
        let time = v.get("releaseTime").and_then(|x| x.as_str()).unwrap_or("").to_owned();
        if best.as_ref().is_none_or(|(t, _)| time > *t) {
            best = Some((time, id));
        }
    }
    best.map(|(_, id)| id)
}

/// Every profile in a `.minecraft` folder.
pub fn read_root(root: &Path) -> Vec<SourceInstance> {
    let mut out = Vec::new();
    for file in ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"] {
        let Ok(bytes) = std::fs::read(root.join(file)) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let Some(profiles) = v.get("profiles").and_then(|p| p.as_object()) else { continue };
        for (key, p) in profiles {
            let kind = p.get("type").and_then(|x| x.as_str()).unwrap_or("custom");
            let last = p.get("lastVersionId").and_then(|x| x.as_str()).unwrap_or("");
            let name = p.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_owned();
            let name = match (name.is_empty(), kind) {
                (false, _) => name,
                (true, "latest-release") => "Latest release".to_owned(),
                (true, "latest-snapshot") => "Latest snapshot".to_owned(),
                (true, _) => if last.is_empty() { key.clone() } else { last.to_owned() },
            };
            let game_dir = p
                .get("gameDir")
                .and_then(|x| x.as_str())
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .map(|d| if d.is_absolute() { d } else { root.join(d) })
                .unwrap_or_else(|| root.to_path_buf());
            let mut s = SourceInstance::new(LauncherKind::Official, key, &name, game_dir);
            let id = match (kind, last) {
                ("latest-release", _) | (_, "latest-release") => newest_installed(root, false).map(|v| {
                    s.notes.push(SourceNote::Latest(v.clone()));
                    v
                }),
                ("latest-snapshot", _) | (_, "latest-snapshot") => newest_installed(root, true).map(|v| {
                    s.notes.push(SourceNote::Latest(v.clone()));
                    v
                }),
                (_, "") => None,
                (_, id) => Some(id.to_owned()),
            };
            if let Some(id) = id {
                let (game, loader, lv, notes) = parse_version_id(root, &id);
                s.game_version = game;
                s.loader = loader;
                s.loader_version = lv;
                s.notes.extend(notes);
            }
            if let Some(args) = p.get("javaArgs").and_then(|x| x.as_str()) {
                let args = vesper_core::instance::split_args(args);
                s.memory_mb = args
                    .iter()
                    .find_map(|a| a.strip_prefix("-Xmx"))
                    .and_then(parse_mem);
                s.jvm_args = args.into_iter().filter(|a| !a.starts_with("-Xmx") && !a.starts_with("-Xms")).collect();
            }
            s.last_played = p.get("lastUsed").and_then(|x| x.as_str()).and_then(parse_iso_secs);
            if !out.iter().any(|o: &SourceInstance| o.id == s.id) {
                out.push(s);
            }
        }
    }
    out.sort_by(|a, b| b.last_played.unwrap_or(0).cmp(&a.last_played.unwrap_or(0)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// "4G" / "4096M" / "4096m" -> MB.
fn parse_mem(s: &str) -> Option<u32> {
    let s = s.trim();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u32 = num.parse().ok()?;
    match unit.to_ascii_lowercase().as_str() {
        "g" => Some(n * 1024),
        "m" => Some(n),
        "k" => Some(n / 1024),
        "" => Some(n / (1024 * 1024)),
        _ => None,
    }
}

/// "2026-12-01T10:20:30.000Z" -> unix seconds (UTC, no leap seconds; good enough for sorting).
fn parse_iso_secs(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.trim_end_matches('Z').split(':');
    let (hh, mm) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let ss = t.next().and_then(|x| x.split('.').next()).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    // Days from civil (Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ids() {
        let r = Path::new("/nowhere");
        let (g, l, v, _) = parse_version_id(r, "fabric-loader-0.16.10-1.21.1");
        assert_eq!((g.as_deref(), l, v.as_deref()), (Some("1.21.1"), SourceLoader::Fabric, Some("0.16.10")));
        let (g, l, v, _) = parse_version_id(r, "1.19.2-forge-43.5.0");
        assert_eq!((g.as_deref(), l, v.as_deref()), (Some("1.19.2"), SourceLoader::Forge, Some("43.5.0")));
        let (g, l, _, n) = parse_version_id(r, "1.19.2-OptiFine_HD_U_H9");
        assert_eq!((g.as_deref(), l), (Some("1.19.2"), SourceLoader::Vanilla));
        assert_eq!(n, vec![SourceNote::OptiFine]);
        let (g, l, _, _) = parse_version_id(r, "1.21.6");
        assert_eq!((g.as_deref(), l), (Some("1.21.6"), SourceLoader::Vanilla));
        assert_eq!(parse_mem("4G"), Some(4096));
        assert_eq!(parse_mem("3072M"), Some(3072));
        assert_eq!(parse_iso_secs("1970-01-02T00:00:01.000Z"), Some(86_401));
    }

    #[test]
    fn official_fixture() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dot-minecraft");
        let list = read_root(&root);
        assert_eq!(list.len(), 4, "{list:#?}");
        let latest = list.iter().find(|s| s.name == "Latest release").unwrap();
        assert_eq!(latest.game_version.as_deref(), Some("1.21.11"), "newest installed release, not the snapshot");
        assert_eq!(latest.notes, vec![SourceNote::Latest("1.21.11".into())]);
        let fab = list.iter().find(|s| s.name == "Fabric").unwrap();
        assert_eq!(fab.loader, SourceLoader::Fabric);
        assert_eq!(fab.memory_mb, Some(4096));
        assert_eq!(fab.jvm_args, vec!["-XX:+UseG1GC"]);
        assert!(fab.game_dir.ends_with("fabric-dir"));
        assert_eq!(list[0].name, "Fabric", "most recently used first");
        let of = list.iter().find(|s| s.name == "OptiFine").unwrap();
        assert_eq!(of.notes, vec![SourceNote::OptiFine]);
        let forge = list.iter().find(|s| s.name == "forge").unwrap();
        assert_eq!(forge.loader, SourceLoader::Forge);
    }
}
