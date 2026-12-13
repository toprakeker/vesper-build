//! CurseForge app: `<root>/Instances/<folder>/minecraftinstance.json` (the folder is the game dir).
//! `baseModLoader.name` looks like `fabric-0.16.10-1.21.1`, `forge-47.3.0`, `neoforge-21.1.77`;
//! `baseModLoader.type`: 1 Forge, 4 Fabric, 5 Quilt, 6 NeoForge.

use crate::{LauncherKind, SourceInstance, SourceLoader};
use serde_json::Value;
use std::path::Path;

/// Loader + loader version from `baseModLoader`.
pub fn parse_loader(v: &Value, game: Option<&str>) -> (SourceLoader, Option<String>) {
    let Some(b) = v.get("baseModLoader").filter(|b| !b.is_null()) else { return (SourceLoader::Vanilla, None) };
    let name = b.get("name").and_then(|x| x.as_str()).unwrap_or("");
    let by_type = match b.get("type").and_then(|x| x.as_i64()) {
        Some(1) => Some(SourceLoader::Forge),
        Some(4) => Some(SourceLoader::Fabric),
        Some(5) => Some(SourceLoader::Quilt),
        Some(6) => Some(SourceLoader::NeoForge),
        _ => None,
    };
    let (prefix, rest) = name.split_once('-').unwrap_or((name, ""));
    let loader = by_type.unwrap_or_else(|| SourceLoader::parse(prefix));
    // "fabric-0.16.10-1.21.1": strip the trailing game version.
    let mut version = rest.to_owned();
    if let Some(g) = game {
        if let Some(stripped) = version.strip_suffix(&format!("-{g}")) {
            version = stripped.to_owned();
        }
    }
    if version.is_empty() {
        version = b.get("forgeVersion").and_then(|x| x.as_str()).unwrap_or("").to_owned();
    }
    (loader, (!version.is_empty()).then_some(version))
}

pub fn read_instance(dir: &Path) -> Option<SourceInstance> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join("minecraftinstance.json")).ok()?).ok()?;
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let name = v.get("name").and_then(|x| x.as_str()).filter(|n| !n.is_empty()).unwrap_or(id.as_str()).to_owned();
    let mut s = SourceInstance::new(LauncherKind::CurseForge, &id, &name, dir.to_path_buf());
    s.game_version = v
        .get("gameVersion")
        .and_then(|x| x.as_str())
        .or_else(|| v.pointer("/baseModLoader/minecraftVersion").and_then(|x| x.as_str()))
        .filter(|g| !g.is_empty())
        .map(str::to_owned);
    let (loader, lv) = parse_loader(&v, s.game_version.as_deref());
    s.loader = loader;
    s.loader_version = lv;
    s.memory_mb = v.get("allocatedMemory").and_then(|m| m.as_u64()).filter(|m| *m >= 512).map(|m| m as u32);
    Some(s)
}

/// `<root>` is the `Instances` folder.
pub fn read_root(instances: &Path) -> Vec<SourceInstance> {
    let Ok(rd) = std::fs::read_dir(instances) else { return Vec::new() };
    let mut out: Vec<SourceInstance> = rd.flatten().filter_map(|e| read_instance(&e.path())).collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn curseforge_fixture() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/curseforge/minecraft/Instances");
        let list = read_root(&root);
        assert_eq!(list.len(), 2, "{list:#?}");
        let f = list.iter().find(|s| s.name == "Fabulously Optimized").unwrap();
        assert_eq!(f.game_version.as_deref(), Some("1.21.1"));
        assert_eq!(f.loader, SourceLoader::Fabric);
        assert_eq!(f.loader_version.as_deref(), Some("0.16.10"));
        assert_eq!(f.memory_mb, Some(5120));
        let n = list.iter().find(|s| s.name == "All the Mods").unwrap();
        assert_eq!(n.loader, SourceLoader::NeoForge);
        assert_eq!(n.loader_version.as_deref(), Some("21.1.77"));
    }
}
