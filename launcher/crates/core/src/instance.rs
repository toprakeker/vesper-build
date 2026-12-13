//! Instances: one folder each under the instances dir, with `instance.json` (this config), the game
//! dir `minecraft/` (mods, saves, config...), `natives/` and Vesper's content manifest.

use crate::paths::{InstanceDirs, VesperDirs, sanitize};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEFAULT_GAME_VERSION: &str = "1.21.11";
pub const DEFAULT_MEMORY_MB: u32 = 4096;

/// G1 flags used by default (Aikar-style, minus AlwaysPreTouch which slows start-up).
pub const DEFAULT_JVM_ARGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:G1MixedGCLiveThresholdPercent=90",
    "-XX:G1RSetUpdatingPauseTimePercent=5",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
];

/// Flags Vesper never passes, whatever the settings say.
/// `UseCompactObjectHeaders` crashed the game on Toprak's PC.
pub const FORBIDDEN_JVM_ARGS: &[&str] = &["-XX:+UseCompactObjectHeaders"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Fabric,
    Vanilla,
}

impl LoaderKind {
    pub fn label(&self) -> &'static str {
        match self {
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Vanilla => "Vanilla",
        }
    }
    /// Modrinth loader facet.
    pub fn modrinth(&self) -> &'static str {
        match self {
            LoaderKind::Fabric => "fabric",
            LoaderKind::Vanilla => "minecraft",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub name: String,
    pub game_version: String,
    pub loader: LoaderKind,
    /// Pinned on first install (latest stable at that time) so updates are deliberate.
    pub loader_version: Option<String>,
    pub memory_mb: u32,
    pub min_memory_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub game_args: Vec<String>,
    /// Path to a java/javaw binary; empty = automatic.
    pub java_path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fullscreen: bool,
    pub env: BTreeMap<String, String>,
    /// Shell command run before launch / after exit (in the game dir).
    pub pre_launch: String,
    pub post_exit: String,
    /// Built-in art key (`vesper`, `meadow`, ...) or a path to an image.
    pub art: String,
    pub subtitle: String,
    pub created: i64,
    pub last_played: Option<i64>,
    pub playtime_secs: u64,
    /// The first-launch content picker has been shown.
    pub onboarded: bool,
    /// Server joined directly from Home (`host[:port]`).
    pub quick_join: Option<String>,
    /// Set by the default template: install the Vesper client jar into this instance.
    pub vesper_client: bool,
}

impl Default for InstanceConfig {
    fn default() -> Self {
        Self {
            name: "Vesper".into(),
            game_version: DEFAULT_GAME_VERSION.into(),
            loader: LoaderKind::Fabric,
            loader_version: None,
            memory_mb: DEFAULT_MEMORY_MB,
            min_memory_mb: None,
            jvm_args: DEFAULT_JVM_ARGS.iter().map(|s| s.to_string()).collect(),
            game_args: Vec::new(),
            java_path: None,
            width: None,
            height: None,
            fullscreen: false,
            env: BTreeMap::new(),
            pre_launch: String::new(),
            post_exit: String::new(),
            art: "vesper".into(),
            subtitle: String::new(),
            created: 0,
            last_played: None,
            playtime_secs: 0,
            onboarded: false,
            quick_join: None,
            vesper_client: true,
        }
    }
}

impl InstanceConfig {
    /// JVM args as they are passed: forbidden flags removed, memory flags left to the builder.
    pub fn effective_jvm_args(&self) -> Vec<String> {
        self.jvm_args
            .iter()
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty())
            .filter(|a| !FORBIDDEN_JVM_ARGS.iter().any(|f| a.eq_ignore_ascii_case(f)))
            .filter(|a| !a.starts_with("-Xmx") && !a.starts_with("-Xms"))
            .collect()
    }

    pub fn java_override(&self) -> Option<std::path::PathBuf> {
        self.java_path.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(std::path::PathBuf::from)
    }
}

/// Splits a user-typed argument line on whitespace, honouring double quotes.
pub fn split_args(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

pub fn join_args(args: &[String]) -> String {
    args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
pub struct Instance {
    /// Folder name; stable id used by the UI.
    pub id: String,
    pub dirs: InstanceDirs,
    pub config: InstanceConfig,
}

impl Instance {
    pub fn save(&self) -> Result<()> {
        save_config(&self.dirs, &self.config)
    }
}

pub fn save_config(dirs: &InstanceDirs, cfg: &InstanceConfig) -> Result<()> {
    std::fs::create_dir_all(&dirs.root).map_err(|e| Error::io(dirs.root.display(), e))?;
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| Error::Other(e.to_string()))?;
    let tmp = dirs.root.join("instance.json.tmp");
    std::fs::write(&tmp, json).map_err(|e| Error::io(tmp.display(), e))?;
    crate::download::replace_file(&tmp, &dirs.config_file())
}

pub struct InstanceStore {
    pub dirs: VesperDirs,
}

impl InstanceStore {
    pub fn new(dirs: VesperDirs) -> Self {
        Self { dirs }
    }

    /// All instances, most recently played first, then by name.
    pub fn list(&self) -> Vec<Instance> {
        let Ok(rd) = std::fs::read_dir(self.dirs.instances()) else { return Vec::new() };
        let mut out: Vec<Instance> = rd
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .filter_map(|e| self.load(&e.file_name().to_string_lossy()).ok())
            .collect();
        out.sort_by(|a, b| {
            b.config
                .last_played
                .unwrap_or(0)
                .cmp(&a.config.last_played.unwrap_or(0))
                .then(a.config.created.cmp(&b.config.created))
                .then(a.config.name.to_lowercase().cmp(&b.config.name.to_lowercase()))
        });
        out
    }

    pub fn load(&self, id: &str) -> Result<Instance> {
        let dirs = self.dirs.instance(id);
        let bytes = std::fs::read(dirs.config_file()).map_err(|e| Error::io(dirs.config_file().display(), e))?;
        let config: InstanceConfig =
            serde_json::from_slice(&bytes).map_err(|source| Error::Json { what: dirs.config_file().display().to_string(), source })?;
        Ok(Instance { id: dirs.id(), dirs, config })
    }

    /// A folder name that is free, derived from `name` ("Vesper", "Vesper 2", ...).
    pub fn free_id(&self, name: &str) -> String {
        let base = sanitize(name);
        let mut candidate = base.clone();
        let mut n = 2;
        while self.dirs.instance(&candidate).root.exists() {
            candidate = format!("{base} {n}");
            n += 1;
        }
        candidate
    }

    pub fn create(&self, mut config: InstanceConfig) -> Result<Instance> {
        let name = config.name.trim().to_owned();
        if name.is_empty() {
            return Err(Error::Other("instance name is empty".into()));
        }
        config.name = name;
        if config.created == 0 {
            config.created = crate::now_unix();
        }
        let id = self.free_id(&config.name);
        let dirs = self.dirs.instance(&id);
        for d in [dirs.game(), dirs.mods(), dirs.resourcepacks(), dirs.shaderpacks()] {
            std::fs::create_dir_all(&d).map_err(|e| Error::io(d.display(), e))?;
        }
        save_config(&dirs, &config)?;
        Ok(Instance { id, dirs, config })
    }

    /// Renames the instance and moves its folder.
    pub fn rename(&self, id: &str, new_name: &str) -> Result<Instance> {
        let mut inst = self.load(id)?;
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err(Error::Other("instance name is empty".into()));
        }
        inst.config.name = new_name.to_owned();
        let wanted = sanitize(new_name);
        if wanted != inst.id {
            let new_id = self.free_id(new_name);
            let new_dirs = self.dirs.instance(&new_id);
            std::fs::rename(&inst.dirs.root, &new_dirs.root).map_err(|e| Error::io(inst.dirs.root.display(), e))?;
            inst.id = new_id;
            inst.dirs = new_dirs;
        }
        inst.save()?;
        Ok(inst)
    }

    /// Copies everything except natives/backups; the copy starts with fresh play stats.
    pub fn duplicate(&self, id: &str, new_name: &str) -> Result<Instance> {
        let src = self.load(id)?;
        let new_id = self.free_id(new_name);
        let dirs = self.dirs.instance(&new_id);
        crate::copy_dir(&src.dirs.root, &dirs.root, &|rel| {
            rel.starts_with("natives") || rel.starts_with("backups") || rel.starts_with("minecraft/logs")
        })?;
        let mut config = src.config.clone();
        config.name = new_name.trim().to_owned();
        config.created = crate::now_unix();
        config.last_played = None;
        config.playtime_secs = 0;
        let inst = Instance { id: new_id, dirs, config };
        inst.save()?;
        Ok(inst)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let dirs = self.dirs.instance(id);
        if !dirs.config_file().is_file() {
            return Err(Error::NotFound(format!("instance {id}")));
        }
        // Never delete outside the instances folder.
        if !dirs.root.starts_with(self.dirs.instances()) || dirs.root == self.dirs.instances() {
            return Err(Error::Other("refusing to delete outside the instances folder".into()));
        }
        // Imported instances may link folders of another launcher (symlinks / junctions). Remove the
        // links themselves first so nothing ever deletes inside their targets.
        unlink_links(&dirs.root);
        std::fs::remove_dir_all(&dirs.root).map_err(|e| Error::io(dirs.root.display(), e))
    }

    /// Adds play time after a session.
    pub fn record_session(&self, id: &str, started: i64, ended: i64) -> Result<()> {
        let mut inst = self.load(id)?;
        inst.config.last_played = Some(ended);
        inst.config.playtime_secs += (ended - started).max(0) as u64;
        inst.save()
    }
}

/// Removes every symlink/junction below `root` (the links, never their targets).
fn unlink_links(root: &std::path::Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(&p).or_else(|_| std::fs::remove_dir(&p));
            } else if meta.is_dir() {
                stack.push(p);
            }
        }
    }
}

/// "37 h", "12 min", "—".
pub fn playtime_text(secs: u64) -> String {
    if secs == 0 {
        return "—".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 { format!("{h} h {m} min") } else { format!("{} min", m.max(1)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, InstanceStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = InstanceStore::new(VesperDirs::at(dir.path()));
        (dir, s)
    }

    #[test]
    fn create_rename_duplicate_delete() {
        let (_d, s) = store();
        let a = s.create(InstanceConfig { name: "Vesper".into(), ..Default::default() }).unwrap();
        assert_eq!(a.id, "Vesper");
        assert!(a.dirs.mods().is_dir());
        let b = s.create(InstanceConfig { name: "Vesper".into(), ..Default::default() }).unwrap();
        assert_eq!(b.id, "Vesper 2");
        std::fs::write(b.dirs.mods().join("x.jar"), b"jar").unwrap();
        std::fs::create_dir_all(b.dirs.natives()).unwrap();

        let r = s.rename(&b.id, "PvP").unwrap();
        assert_eq!(r.id, "PvP");
        assert!(r.dirs.mods().join("x.jar").is_file());
        assert!(!s.dirs.instance("Vesper 2").root.exists());

        let c = s.duplicate("PvP", "PvP copy").unwrap();
        assert!(c.dirs.mods().join("x.jar").is_file());
        assert!(!c.dirs.natives().exists());
        assert_eq!(c.config.playtime_secs, 0);
        assert_eq!(s.list().len(), 3);

        s.delete("PvP").unwrap();
        assert_eq!(s.list().len(), 2);
        assert!(s.delete("../..").is_err());
    }

    #[test]
    fn rename_to_same_folder_keeps_it() {
        let (_d, s) = store();
        s.create(InstanceConfig { name: "abc".into(), ..Default::default() }).unwrap();
        let r = s.rename("abc", "abc").unwrap();
        assert_eq!(r.id, "abc");
        assert_eq!(r.config.name, "abc");
    }

    #[test]
    fn forbidden_and_memory_flags_are_dropped() {
        let cfg = InstanceConfig {
            jvm_args: vec!["-XX:+UseCompactObjectHeaders".into(), "-Xmx2G".into(), "-XX:+UseG1GC".into(), " ".into()],
            ..Default::default()
        };
        assert_eq!(cfg.effective_jvm_args(), vec!["-XX:+UseG1GC".to_string()]);
        assert!(!DEFAULT_JVM_ARGS.contains(&"-XX:+UseCompactObjectHeaders"));
        assert_eq!(InstanceConfig::default().memory_mb, 4096);
    }

    #[test]
    fn arg_splitting() {
        assert_eq!(split_args(r#"-Da=1  "-Dpath=C:\My Games" -X"#), vec!["-Da=1", r"-Dpath=C:\My Games", "-X"]);
        assert_eq!(join_args(&split_args(r#"a "b c""#)), r#"a "b c""#);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn session_time_accumulates() {
        let (_d, s) = store();
        s.create(InstanceConfig { name: "t".into(), ..Default::default() }).unwrap();
        s.record_session("t", 100, 400).unwrap();
        s.record_session("t", 500, 560).unwrap();
        let t = s.load("t").unwrap();
        assert_eq!(t.config.playtime_secs, 360);
        assert_eq!(t.config.last_played, Some(560));
        assert_eq!(playtime_text(360), "6 min");
        assert_eq!(playtime_text(7300), "2 h 1 min");
    }

    #[test]
    fn old_configs_load_with_defaults() {
        let (_d, s) = store();
        let dirs = s.dirs.instance("old");
        std::fs::create_dir_all(&dirs.root).unwrap();
        std::fs::write(dirs.config_file(), br#"{"name":"Old","memory_mb":6144}"#).unwrap();
        let i = s.load("old").unwrap();
        assert_eq!(i.config.memory_mb, 6144);
        assert_eq!(i.config.game_version, "1.21.11");
    }
}
