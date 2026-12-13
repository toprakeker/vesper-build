//! What an instance holds and what an import would bring over.
//!
//! [`scan`] is local only: it lists the files per category with sizes, hashes every mod jar (sha1 +
//! sha512) and reads its `fabric.mod.json`. [`identify`] then asks Modrinth (`POST /version_files`,
//! one batch) which jars it knows; those become managed entries with their dependencies, the rest stay
//! local files.

use crate::fsutil::tree_size;
use crate::{ImportError, Result, SourceInstance};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use vesper_mods::api::{DependencyType, ModrinthApi, Project, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Options,
    Servers,
    Config,
    ResourcePacks,
    ShaderPacks,
    Saves,
    Screenshots,
    /// Other mod folders next to `config/` (`xaero/`, `oneconfig/`, schematics, ...).
    ModData,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Options,
        Category::Servers,
        Category::Config,
        Category::ResourcePacks,
        Category::ShaderPacks,
        Category::Saves,
        Category::Screenshots,
        Category::ModData,
    ];

    /// Folders that can be shared with the source launcher instead of copied.
    pub fn linkable(self) -> bool {
        matches!(self, Category::Config | Category::ResourcePacks | Category::ShaderPacks | Category::Saves | Category::Screenshots)
    }

    /// Picked unless the user opts in (worlds and screenshots can be big).
    pub fn default_on(self) -> bool {
        !matches!(self, Category::Saves | Category::Screenshots | Category::ModData)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub category: Category,
    pub src: PathBuf,
    /// Destination relative to the new game dir (`/`-separated).
    pub dest: String,
    pub is_dir: bool,
    pub size: u64,
    pub files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Prestige's injector (or any Prestige jar): never carried over.
    Prestige,
    /// `x.jar.disabled` next to an enabled `x.jar`.
    DuplicateDisabled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModState {
    /// Not (yet) found on Modrinth: copied as a local file.
    Local,
    Identified,
    Skipped(SkipReason),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModFile {
    pub src: PathBuf,
    /// Name without `.disabled`.
    pub file_name: String,
    pub disabled: bool,
    pub size: u64,
    pub sha1: String,
    pub sha512: String,
    pub mod_id: Option<String>,
    pub mod_name: Option<String>,
    pub mod_version: Option<String>,
    pub state: ModState,
    pub version: Option<Version>,
    pub project: Option<Project>,
    /// Modrinth project ids this version requires.
    pub requires: Vec<String>,
    pub incompatible: Vec<String>,
    /// Another imported mod requires this one.
    pub dependency: bool,
}

impl ModFile {
    pub fn title(&self) -> String {
        if let Some(p) = &self.project {
            return p.title.clone();
        }
        self.mod_name.clone().filter(|n| !n.is_empty()).or_else(|| self.mod_id.clone()).unwrap_or_else(|| self.file_name.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The Modrinth lookup failed; every mod is kept as a local file.
    LookupFailed(String),
    /// Two jars are versions of one Modrinth project; the second stays a local file.
    DuplicateProject { title: String, file: String },
    /// Identified mods whose Modrinth version does not list the instance's Minecraft version.
    OtherGameVersion(Vec<String>),
    /// Files whose names suggest logins or tokens were left out.
    SecretsSkipped(u64),
    /// A folder could not be linked and was copied instead.
    LinkFailed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportPlan {
    pub source: SourceInstance,
    pub items: Vec<Item>,
    pub mods: Vec<ModFile>,
    pub warnings: Vec<Warning>,
    pub looked_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModCounts {
    pub total: usize,
    pub identified: usize,
    pub local: usize,
    pub disabled: usize,
    pub skipped: usize,
    pub dependencies: usize,
    pub prestige: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    pub size: u64,
    pub files: u64,
    /// Worlds, packs or folders.
    pub entries: usize,
}

impl ImportPlan {
    pub fn totals(&self, c: Category) -> Totals {
        let mut t = Totals::default();
        for i in self.items.iter().filter(|i| i.category == c) {
            t.size += i.size;
            t.files += i.files;
            t.entries += 1;
        }
        // Pack folders count the packs inside.
        if matches!(c, Category::ResourcePacks | Category::ShaderPacks) {
            t.entries = self
                .items
                .iter()
                .filter(|i| i.category == c)
                .map(|i| std::fs::read_dir(&i.src).map(|rd| rd.flatten().count()).unwrap_or(0))
                .sum();
        }
        t
    }

    pub fn has(&self, c: Category) -> bool {
        self.items.iter().any(|i| i.category == c)
    }

    pub fn mod_counts(&self) -> ModCounts {
        let mut c = ModCounts { total: self.mods.len(), ..Default::default() };
        for m in &self.mods {
            match &m.state {
                ModState::Identified => c.identified += 1,
                ModState::Local => c.local += 1,
                ModState::Skipped(r) => {
                    c.skipped += 1;
                    if *r == SkipReason::Prestige {
                        c.prestige += 1;
                    }
                    continue;
                }
            }
            if m.disabled {
                c.disabled += 1;
            }
            if m.dependency {
                c.dependencies += 1;
            }
            c.bytes += m.size;
        }
        c
    }

    /// Bytes an import with these choices copies (linked folders cost nothing).
    pub fn copy_bytes(&self, picked: &HashSet<Category>, link: bool) -> u64 {
        let items: u64 = self
            .items
            .iter()
            .filter(|i| picked.contains(&i.category) && !(link && i.category.linkable()))
            .map(|i| i.size)
            .sum();
        items + self.mod_counts().bytes
    }
}

/// Folder names inside a game dir that are never "mod data": the game's own, other categories,
/// launcher/caches, recordings, backups, and clients known to keep account files there.
const NOT_MOD_DATA: &[&str] = &[
    "mods", "config", "saves", "worlds", "resourcepacks", "shaderpacks", "screenshots", "logs", "crash-reports", "debug",
    "downloads", "natives", "libraries", "assets", "versions", "bin", "cache", "datapacks", "server-resource-packs",
    "defaultconfigs", "kubejs", "replay_recordings", "flashback", "processedmods", "staging", "quickplay", "webcache2",
    "essential", "feather", "meteor-client", "lunarclient", "badlion", "labymod", "menuworlds", "profiles", "data",
    "voicechat_recordings", "openvr", "emotes", "easy_install", "polymer", "libs", "temp", "tmp",
];

fn is_mod_data(name: &str) -> bool {
    let l = name.to_lowercase();
    !l.starts_with('.')
        && !NOT_MOD_DATA.contains(&l.as_str())
        && !["backup", "bisect", "disabled", "cache", "log", "crash", "rollback"].iter().any(|w| l.contains(w))
}

/// File names that may hold logins or tokens; left out of every copied folder.
pub fn looks_secret(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["account", "token", "credential", "password", "secret", "session", "cookie", "auth.json", "auth.dat", "msa"].iter().any(|w| n.contains(w))
}

fn is_world(p: &Path) -> bool {
    p.join("level.dat").is_file()
}

fn file_item(category: Category, src: PathBuf, dest: &str) -> Option<Item> {
    let meta = std::fs::metadata(&src).ok()?;
    meta.is_file().then(|| Item { category, src, dest: dest.to_owned(), is_dir: false, size: meta.len(), files: 1 })
}

fn dir_item(category: Category, src: PathBuf, dest: &str) -> Option<Item> {
    if !src.is_dir() || crate::fsutil::is_link(&src) {
        return None;
    }
    let (size, files) = tree_size(&src, &|p| looks_secret(p));
    (files > 0).then(|| Item { category, src, dest: dest.to_owned(), is_dir: true, size, files })
}

fn is_prestige(name: &str, mod_id: Option<&str>) -> bool {
    name.to_lowercase().contains("prestige") || mod_id.is_some_and(|id| id.to_lowercase().contains("prestige"))
}

/// Lists everything the instance could give, hashes its mods. Reads only.
pub fn scan(source: &SourceInstance, cancel: &AtomicBool) -> Result<ImportPlan> {
    let g = &source.game_dir;
    if !g.is_dir() {
        return Err(ImportError::Io(format!("{} is not a folder", g.display())));
    }
    let mut items = Vec::new();
    items.extend(file_item(Category::Options, g.join("options.txt"), "options.txt"));
    items.extend(file_item(Category::Servers, g.join("servers.dat"), "servers.dat"));
    items.extend(dir_item(Category::Config, g.join("config"), "config"));
    items.extend(dir_item(Category::ResourcePacks, g.join("resourcepacks"), "resourcepacks"));
    items.extend(dir_item(Category::ShaderPacks, g.join("shaderpacks"), "shaderpacks"));
    items.extend(dir_item(Category::Screenshots, g.join("screenshots"), "screenshots"));
    // Worlds: saves/ plus OneClient's worlds/, one item per world, unique names.
    let mut world_names: HashSet<String> = HashSet::new();
    for folder in ["saves", "worlds"] {
        let Ok(rd) = std::fs::read_dir(g.join(folder)) else { continue };
        let mut worlds: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_world(p) && !crate::fsutil::is_link(p)).collect();
        worlds.sort();
        for w in worlds {
            let base = w.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut name = base.clone();
            let mut n = 2;
            while !world_names.insert(name.to_lowercase()) {
                name = format!("{base} ({n})");
                n += 1;
            }
            items.extend(dir_item(Category::Saves, w, &format!("saves/{name}")));
        }
    }
    if let Ok(rd) = std::fs::read_dir(g) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            let name = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if is_mod_data(&name) {
                items.extend(dir_item(Category::ModData, d, &name));
            }
        }
    }
    let secret_count: u64 = items
        .iter()
        .filter(|i| i.is_dir)
        .map(|i| {
            let n = std::cell::Cell::new(0u64);
            let _ = tree_size(&i.src, &|p| {
                if looks_secret(p) {
                    n.set(n.get() + 1);
                }
                false
            });
            n.get()
        })
        .sum();

    // Mods: top-level jars only (that is what Fabric loads).
    let mut mods = Vec::new();
    if let Ok(rd) = std::fs::read_dir(g.join("mods")) {
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        paths.sort();
        let enabled: HashSet<String> = paths
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .filter(|n| n.to_lowercase().ends_with(".jar"))
            .collect();
        for p in paths {
            if cancel.load(Ordering::Relaxed) {
                return Err(ImportError::Cancelled);
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let (base, disabled) = if lower.ends_with(".disabled") {
                (name[..name.len() - ".disabled".len()].to_owned(), true)
            } else {
                (name.clone(), false)
            };
            if !base.to_lowercase().ends_with(".jar") {
                continue;
            }
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let info = vesper_mods::fabric::read_jar(&p);
            let state = if is_prestige(&name, info.as_ref().map(|i| i.id.as_str())) {
                ModState::Skipped(SkipReason::Prestige)
            } else if disabled && enabled.contains(&base) {
                ModState::Skipped(SkipReason::DuplicateDisabled)
            } else {
                ModState::Local
            };
            let (sha1, sha512) = if matches!(state, ModState::Skipped(_)) { Default::default() } else { vesper_core::hash_file(&p)? };
            mods.push(ModFile {
                src: p,
                file_name: base,
                disabled,
                size,
                sha1,
                sha512,
                mod_id: info.as_ref().map(|i| i.id.clone()),
                mod_name: info.as_ref().map(|i| i.name.clone()),
                mod_version: info.as_ref().map(|i| i.version.clone()),
                state,
                version: None,
                project: None,
                requires: Vec::new(),
                incompatible: Vec::new(),
                dependency: false,
            });
        }
    }
    let mut warnings = Vec::new();
    if secret_count > 0 {
        warnings.push(Warning::SecretsSkipped(secret_count));
    }
    Ok(ImportPlan { source: source.clone(), items, mods, warnings, looked_up: false })
}

/// Looks the hashed jars up on Modrinth. A failed lookup is a warning, not an error: the jars then
/// come over as local files.
pub fn identify(plan: &mut ImportPlan, api: &dyn ModrinthApi) {
    plan.looked_up = true;
    let hashes: Vec<String> = plan.mods.iter().filter(|m| m.state == ModState::Local).map(|m| m.sha1.clone()).collect();
    if hashes.is_empty() {
        return;
    }
    let mut found: HashMap<String, Version> = HashMap::new();
    for chunk in hashes.chunks(200) {
        match api.versions_by_hash(chunk) {
            Ok(m) => found.extend(m),
            Err(e) => {
                plan.warnings.push(Warning::LookupFailed(e.to_string()));
                return;
            }
        }
    }
    // Only trust a match whose sha512 agrees too.
    found.retain(|sha1, v| {
        let ours = plan.mods.iter().find(|m| &m.sha1 == sha1).map(|m| m.sha512.as_str()).unwrap_or("");
        v.files.iter().filter(|f| f.hashes.sha1.eq_ignore_ascii_case(sha1)).all(|f| f.hashes.sha512.is_empty() || f.hashes.sha512.eq_ignore_ascii_case(ours))
    });
    let mut pids: Vec<String> = found.values().map(|v| v.project_id.clone()).collect();
    pids.sort();
    pids.dedup();
    let projects: HashMap<String, Project> = match pids.len() {
        0 => HashMap::new(),
        1 => api.project(&pids[0]).map(|p| vec![p]).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect(),
        _ => api.projects(&pids).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect(),
    };
    // Dependencies pinned only by version id: one batch to learn their projects.
    let mut dep_versions: Vec<String> = found
        .values()
        .flat_map(|v| v.dependencies.iter())
        .filter(|d| d.project_id.is_none())
        .filter_map(|d| d.version_id.clone())
        .collect();
    dep_versions.sort();
    dep_versions.dedup();
    let version_project: HashMap<String, String> = if dep_versions.is_empty() {
        HashMap::new()
    } else {
        api.versions(&dep_versions).unwrap_or_default().into_iter().map(|v| (v.id, v.project_id)).collect()
    };
    let dep_project = |d: &vesper_mods::api::Dependency| d.project_id.clone().or_else(|| d.version_id.as_ref().and_then(|v| version_project.get(v).cloned()));

    // Enabled copies claim their project first.
    let mut order: Vec<usize> = (0..plan.mods.len()).collect();
    order.sort_by_key(|&i| plan.mods[i].disabled);
    let mut claimed: HashSet<String> = HashSet::new();
    let game = plan.source.game_version.clone().unwrap_or_default();
    let mut other_game = Vec::new();
    for i in order {
        let m = &mut plan.mods[i];
        if m.state != ModState::Local {
            continue;
        }
        let Some(v) = found.get(&m.sha1) else { continue };
        if !claimed.insert(v.project_id.clone()) {
            let title = projects.get(&v.project_id).map(|p| p.title.clone()).unwrap_or_else(|| m.file_name.clone());
            plan.warnings.push(Warning::DuplicateProject { title, file: m.file_name.clone() });
            continue;
        }
        m.state = ModState::Identified;
        m.project = projects.get(&v.project_id).cloned();
        m.requires = v.dependencies.iter().filter(|d| d.dependency_type == DependencyType::Required).filter_map(dep_project).collect();
        m.incompatible = v.dependencies.iter().filter(|d| d.dependency_type == DependencyType::Incompatible).filter_map(dep_project).collect();
        if !game.is_empty() && !v.game_versions.is_empty() && !v.game_versions.contains(&game) {
            other_game.push(m.title_with(&projects, v));
        }
        m.version = Some(v.clone());
    }
    let required: HashSet<String> = plan.mods.iter().filter(|m| m.state == ModState::Identified).flat_map(|m| m.requires.iter().cloned()).collect();
    for m in plan.mods.iter_mut().filter(|m| m.state == ModState::Identified) {
        m.dependency = m.version.as_ref().is_some_and(|v| required.contains(&v.project_id));
    }
    if !other_game.is_empty() {
        plan.warnings.push(Warning::OtherGameVersion(other_game));
    }
}

impl ModFile {
    fn title_with(&self, projects: &HashMap<String, Project>, v: &Version) -> String {
        projects.get(&v.project_id).map(|p| p.title.clone()).unwrap_or_else(|| self.title())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{LauncherKind, SourceLoader};
    use vesper_mods::api::{Dependency, Hashes, SearchQuery, SearchResult, VersionFile};
    use vesper_mods::{ContentKind, Target};

    /// Modrinth stand-in: knows the jars registered with `add`.
    #[derive(Default)]
    pub struct FakeApi {
        pub by_sha1: HashMap<String, Version>,
        pub projects: HashMap<String, Project>,
        pub fail: bool,
    }

    impl FakeApi {
        pub fn add(&mut self, bytes: &[u8], pid: &str, title: &str, requires: &[&str], game: &str) {
            let sha1 = vesper_core::sha1_hex(bytes);
            let v = Version {
                id: format!("v-{pid}"),
                project_id: pid.into(),
                name: title.into(),
                version_number: "1.0".into(),
                version_type: "release".into(),
                game_versions: vec![game.into()],
                loaders: vec!["fabric".into()],
                date_published: "2026-01-01".into(),
                dependencies: requires
                    .iter()
                    .map(|r| Dependency { version_id: None, project_id: Some((*r).into()), file_name: None, dependency_type: DependencyType::Required })
                    .collect(),
                files: vec![VersionFile {
                    hashes: Hashes { sha1: sha1.clone(), sha512: vesper_core::sha512_hex(bytes) },
                    url: format!("https://cdn.modrinth.com/data/{pid}/versions/1/{pid}.jar"),
                    filename: format!("{pid}.jar"),
                    primary: true,
                    size: bytes.len() as u64,
                }],
            };
            self.by_sha1.insert(sha1, v);
            self.projects.insert(
                pid.into(),
                Project {
                    id: pid.into(),
                    slug: pid.to_lowercase(),
                    title: title.into(),
                    description: format!("{title} description"),
                    project_type: "mod".into(),
                    icon_url: None,
                    downloads: 1,
                    categories: vec![],
                    game_versions: vec![],
                    loaders: vec![],
                },
            );
        }
    }

    impl ModrinthApi for FakeApi {
        fn project_versions(&self, _: &str, _: ContentKind, _: &Target) -> vesper_mods::Result<Vec<Version>> {
            Ok(vec![])
        }
        fn versions(&self, ids: &[String]) -> vesper_mods::Result<Vec<Version>> {
            Ok(self.by_sha1.values().filter(|v| ids.contains(&v.id)).cloned().collect())
        }
        fn projects(&self, ids: &[String]) -> vesper_mods::Result<Vec<Project>> {
            Ok(ids.iter().filter_map(|i| self.projects.get(i).cloned()).collect())
        }
        fn versions_by_hash(&self, sha1s: &[String]) -> vesper_mods::Result<HashMap<String, Version>> {
            if self.fail {
                return Err(vesper_mods::ModsError::Other("offline".into()));
            }
            Ok(sha1s.iter().filter_map(|s| self.by_sha1.get(s).map(|v| (s.clone(), v.clone()))).collect())
        }
        fn updates_by_hash(&self, _: &[String], _: &Target) -> vesper_mods::Result<HashMap<String, Version>> {
            Ok(HashMap::new())
        }
        fn search(&self, _: &SearchQuery) -> vesper_mods::Result<SearchResult> {
            Ok(SearchResult { hits: vec![], offset: 0, limit: 0, total_hits: 0 })
        }
    }

    pub fn jar(id: &str, name: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, format!(r#"{{"id":"{id}","name":"{name}","version":"1.0"}}"#).as_bytes()).unwrap();
        z.finish().unwrap();
        buf
    }

    /// A game dir with every category and a mods folder covering each mod rule.
    pub fn game_dir(root: &Path) -> (SourceInstance, FakeApi) {
        let g = root.join("game");
        for d in ["mods", "config/sub", "resourcepacks", "shaderpacks", "saves/World A", "worlds/World A", "screenshots", "xaero", "essential", ".fabric", "mods-backup"] {
            std::fs::create_dir_all(g.join(d)).unwrap();
        }
        std::fs::write(g.join("options.txt"), "version:4671\nfov:0.5\nkey_key.jump:key.keyboard.v\nsoundCategory_music:0.0\n").unwrap();
        std::fs::write(g.join("servers.dat"), b"\x0a\0\0").unwrap();
        std::fs::write(g.join("config/sodium-options.json"), b"{}").unwrap();
        std::fs::write(g.join("config/sub/deep.toml"), b"a=1").unwrap();
        std::fs::write(g.join("config/discord-token.txt"), b"never copy me").unwrap();
        std::fs::write(g.join("resourcepacks/Low Fire.zip"), b"pack").unwrap();
        std::fs::write(g.join("shaderpacks/Complementary.zip"), b"shader").unwrap();
        std::fs::write(g.join("saves/World A/level.dat"), b"level").unwrap();
        std::fs::write(g.join("worlds/World A/level.dat"), b"level2").unwrap();
        std::fs::write(g.join("screenshots/2026-12-01.png"), b"png").unwrap();
        std::fs::write(g.join("xaero/waypoints.txt"), b"wp").unwrap();
        std::fs::write(g.join("essential/microsoft_accounts.json"), b"secret").unwrap();
        std::fs::write(g.join(".fabric/cache.bin"), b"x").unwrap();
        let mut api = FakeApi::default();
        let fapi = jar("fabric-api", "Fabric API");
        let sodium = jar("sodium", "Sodium");
        let iris = jar("iris", "Iris");
        let own = jar("ownmod", "My Mod");
        let old = jar("oldthing", "Old Thing");
        api.add(&fapi, "P7dR8mSH", "Fabric API", &[], "1.21.11");
        api.add(&sodium, "AANobbMI", "Sodium", &[], "1.21.11");
        api.add(&iris, "YL57xq9U", "Iris Shaders", &["AANobbMI"], "1.21.11");
        api.add(&old, "OLD00001", "Old Thing", &[], "1.20.1");
        let m = g.join("mods");
        std::fs::write(m.join("fabric-api-0.141.7.jar"), &fapi).unwrap();
        std::fs::write(m.join("sodium-0.8.15.jar"), &sodium).unwrap();
        std::fs::write(m.join("iris-1.10.8.jar"), &iris).unwrap();
        std::fs::write(m.join("iris-1.10.8.jar.disabled"), &iris).unwrap();
        std::fs::write(m.join("sodium-0.8.14.jar.disabled"), &sodium).unwrap();
        std::fs::write(m.join("own.jar"), &own).unwrap();
        std::fs::write(m.join("old-thing.jar.disabled"), &old).unwrap();
        std::fs::write(m.join("Prestige-Mod-Injector-universal (1).jar.disabled"), jar("prestige", "Prestige")).unwrap();
        std::fs::write(m.join("readme.txt"), b"not a mod").unwrap();
        let mut s = SourceInstance::new(LauncherKind::ModrinthApp, "game", "Midnight", g);
        s.game_version = Some("1.21.11".into());
        s.loader = SourceLoader::Fabric;
        s.loader_version = Some("0.18.4".into());
        (s, api)
    }

    #[test]
    fn scan_and_identify() {
        let d = tempfile::tempdir().unwrap();
        let (src, api) = game_dir(d.path());
        let mut plan = scan(&src, &AtomicBool::new(false)).unwrap();
        let cats: Vec<Category> = plan.items.iter().map(|i| i.category).collect();
        for c in Category::ALL {
            assert!(cats.contains(&c), "{c:?} missing: {:#?}", plan.items);
        }
        let worlds: Vec<&str> = plan.items.iter().filter(|i| i.category == Category::Saves).map(|i| i.dest.as_str()).collect();
        assert_eq!(worlds, vec!["saves/World A", "saves/World A (2)"]);
        let data: Vec<&str> = plan.items.iter().filter(|i| i.category == Category::ModData).map(|i| i.dest.as_str()).collect();
        assert_eq!(data, vec!["xaero"], "essential, hidden and backup folders are left out");
        assert_eq!(plan.totals(Category::Config).files, 2, "token file not counted");
        assert!(plan.warnings.contains(&Warning::SecretsSkipped(1)));
        assert_eq!(plan.mods.len(), 8, "readme.txt is not a mod");
        assert_eq!(plan.mod_counts().skipped, 2, "prestige + duplicate disabled iris");

        identify(&mut plan, &api);
        let c = plan.mod_counts();
        assert_eq!((c.identified, c.local, c.prestige, c.disabled), (4, 2, 1, 2), "{:#?}", plan.mods);
        let sodium = plan.mods.iter().find(|m| m.file_name == "sodium-0.8.15.jar").unwrap();
        assert!(sodium.dependency, "Iris requires Sodium");
        let iris = plan.mods.iter().find(|m| m.file_name == "iris-1.10.8.jar").unwrap();
        assert_eq!(iris.requires, vec!["AANobbMI"]);
        assert_eq!(iris.title(), "Iris Shaders");
        let old_sodium = plan.mods.iter().find(|m| m.file_name == "sodium-0.8.14.jar").unwrap();
        assert_eq!(old_sodium.state, ModState::Local, "second copy of a project stays local");
        assert!(plan.warnings.iter().any(|w| matches!(w, Warning::DuplicateProject { .. })));
        assert!(plan.warnings.contains(&Warning::OtherGameVersion(vec!["Old Thing".into()])));
    }

    #[test]
    fn lookup_failure_keeps_everything_local() {
        let d = tempfile::tempdir().unwrap();
        let (src, mut api) = game_dir(d.path());
        api.fail = true;
        let mut plan = scan(&src, &AtomicBool::new(false)).unwrap();
        identify(&mut plan, &api);
        assert_eq!(plan.mod_counts().identified, 0);
        assert_eq!(plan.mod_counts().local, 6);
        assert!(plan.warnings.iter().any(|w| matches!(w, Warning::LookupFailed(_))));
    }
}
