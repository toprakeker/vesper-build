//! Prism Launcher, PolyMC and MultiMC: `<root>/instances/<folder>/instance.cfg` (INI, keys at the top
//! or under `[General]`), `mmc-pack.json` (components: `net.minecraft`, `net.fabricmc.fabric-loader`,
//! `org.quiltmc.quilt-loader`, `net.minecraftforge`, `net.neoforged`), game dir `.minecraft/` or
//! `minecraft/`. The root's `prismlauncher.cfg` / `multimc.cfg` may move the instances folder
//! (`InstanceDir=`, relative to the root or absolute).

use crate::{LauncherKind, SourceInstance, SourceLoader};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// `key=value` lines; section headers are ignored (Prism puts everything under `[General]`).
pub fn parse_cfg(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('[') && !l.starts_with('#') && !l.starts_with(';'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().trim_matches('"').to_owned()))
        .collect()
}

fn read_cfg(p: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(p).map(|t| parse_cfg(&t)).unwrap_or_default()
}

/// Where a launcher root keeps its instances.
pub fn instances_dir(root: &Path) -> PathBuf {
    for cfg in ["prismlauncher.cfg", "polymc.cfg", "multimc.cfg"] {
        if let Some(dir) = read_cfg(&root.join(cfg)).get("InstanceDir").filter(|d| !d.is_empty()) {
            let p = PathBuf::from(dir);
            return if p.is_absolute() { p } else { root.join(p) };
        }
    }
    root.join("instances")
}

pub fn game_dir(inst: &Path) -> PathBuf {
    let dot = inst.join(".minecraft");
    if dot.is_dir() { dot } else { inst.join("minecraft") }
}

/// One instance folder (has `instance.cfg`).
pub fn read_instance(dir: &Path, kind: LauncherKind) -> Option<SourceInstance> {
    let cfg_path = dir.join("instance.cfg");
    if !cfg_path.is_file() {
        return None;
    }
    let cfg = read_cfg(&cfg_path);
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let name = cfg.get("name").filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| id.clone());
    let mut s = SourceInstance::new(kind, &id, &name, game_dir(dir));
    if let Ok(bytes) = std::fs::read(dir.join("mmc-pack.json")) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            for c in v.get("components").and_then(|c| c.as_array()).into_iter().flatten() {
                let uid = c.get("uid").and_then(|x| x.as_str()).unwrap_or("");
                let ver = c.get("version").or_else(|| c.get("cachedVersion")).and_then(|x| x.as_str()).map(str::to_owned);
                match uid {
                    "net.minecraft" => s.game_version = ver,
                    "net.fabricmc.fabric-loader" | "org.quiltmc.quilt-loader" | "net.minecraftforge" | "net.neoforged" => {
                        s.loader = SourceLoader::parse(uid);
                        s.loader_version = ver;
                    }
                    _ => {}
                }
            }
        }
    }
    if s.game_version.is_none() {
        // Old MultiMC instances.
        s.game_version = cfg.get("IntendedVersion").filter(|v| !v.is_empty()).cloned();
    }
    let on = |k: &str| cfg.get(k).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if on("OverrideMemory") {
        s.memory_mb = cfg.get("MaxMemAlloc").and_then(|m| m.parse().ok()).filter(|m: &u32| *m >= 512);
    }
    if on("OverrideJavaArgs") {
        s.jvm_args = vesper_core::instance::split_args(cfg.get("JvmArgs").map(String::as_str).unwrap_or(""));
    }
    s.last_played = cfg.get("lastLaunchTime").and_then(|t| t.parse::<i64>().ok()).filter(|t| *t > 0).map(|ms| ms / 1000);
    Some(s)
}

/// Every instance below a launcher root.
pub fn read_root(root: &Path, kind: LauncherKind) -> Vec<SourceInstance> {
    let Ok(rd) = std::fs::read_dir(instances_dir(root)) else { return Vec::new() };
    let mut out: Vec<SourceInstance> = rd.flatten().filter_map(|e| read_instance(&e.path(), kind)).collect();
    out.sort_by(|a, b| b.last_played.unwrap_or(0).cmp(&a.last_played.unwrap_or(0)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    #[test]
    fn prism_fixture() {
        let list = read_root(&fixtures().join("PrismLauncher"), LauncherKind::Prism);
        assert_eq!(list.len(), 2, "{list:#?}");
        let f = list.iter().find(|s| s.id == "Fabric PvP").unwrap();
        assert_eq!(f.name, "PvP 1.21.11");
        assert_eq!(f.game_version.as_deref(), Some("1.21.11"));
        assert_eq!(f.loader, SourceLoader::Fabric);
        assert_eq!(f.loader_version.as_deref(), Some("0.18.4"));
        assert_eq!(f.memory_mb, Some(6144));
        assert_eq!(f.last_played, Some(1_793_376_531));
        assert!(f.game_dir.ends_with("minecraft"));
        let v = list.iter().find(|s| s.id == "vanilla").unwrap();
        assert_eq!(v.loader, SourceLoader::Vanilla);
        assert_eq!(v.memory_mb, None, "memory not overridden");
        assert!(v.game_dir.ends_with(".minecraft"));
    }

    #[test]
    fn multimc_flat_cfg() {
        let list = read_root(&fixtures().join("MultiMC"), LauncherKind::MultiMc);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Old Forge");
        assert_eq!(list[0].loader, SourceLoader::Forge);
        assert!(list[0].unsupported().is_some());
    }
}
