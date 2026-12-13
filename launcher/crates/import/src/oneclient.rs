//! Polyfrost OneClient: `<data>/Polyfrost/OneClient/clusters/<name>/` is the game dir, with
//! `.instance.json`:
//!
//! ```json
//! { "name": "midnight", "mc_version": "1.21.11", "mc_loader": "Fabric", "mc_loader_version": "0.20.1",
//!   "kind": "one_client", "user_created": true, ... }
//! ```
//!
//! Worlds may sit in `worlds/` next to (or instead of) `saves/`; the scanner looks at both.

use crate::{LauncherKind, SourceInstance, SourceLoader};
use serde_json::Value;
use std::path::Path;

pub fn read_instance(dir: &Path) -> Option<SourceInstance> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join(".instance.json")).ok()?).ok()?;
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let name = v.get("name").and_then(|x| x.as_str()).filter(|n| !n.is_empty()).unwrap_or(id.as_str()).to_owned();
    let mut s = SourceInstance::new(LauncherKind::OneClient, &id, &name, dir.to_path_buf());
    let str_of = |k: &str| v.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(str::to_owned);
    s.game_version = str_of("mc_version");
    s.loader = SourceLoader::parse(&str_of("mc_loader").unwrap_or_default());
    s.loader_version = str_of("mc_loader_version");
    // Last played: newest log, if any (OneClient keeps play stats in its own database).
    s.last_played = std::fs::metadata(dir.join("logs/latest.log"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    Some(s)
}

/// `<root>` is the `clusters` folder.
pub fn read_root(clusters: &Path) -> Vec<SourceInstance> {
    let Ok(rd) = std::fs::read_dir(clusters) else { return Vec::new() };
    let mut out: Vec<SourceInstance> = rd.flatten().filter_map(|e| read_instance(&e.path())).collect();
    out.sort_by(|a, b| b.last_played.unwrap_or(0).cmp(&a.last_played.unwrap_or(0)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn oneclient_fixture() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Polyfrost/OneClient/clusters");
        let mut list = read_root(&root);
        list.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(list.len(), 2, "{list:#?}");
        assert_eq!(list[0].id, "1.8.9 Fabric");
        assert!(list[0].unsupported().is_some(), "Legacy Fabric");
        let m = &list[1];
        assert_eq!((m.name.as_str(), m.game_version.as_deref(), m.loader_version.as_deref()), ("midnight", Some("1.21.11"), Some("0.20.1")));
        assert_eq!(m.loader, SourceLoader::Fabric);
        assert!(m.unsupported().is_none());
    }
}
