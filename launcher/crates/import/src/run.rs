//! Carrying out an import. Everything is written below the Vesper instance; the source is only read
//! (or, for folders the user chose to link, pointed at).

use crate::fsutil::{self, Meter};
use crate::options::{self, Group};
use crate::scan::{Category, ImportPlan, ModCounts, ModState, Warning, looks_secret};
use crate::{ImportError, LauncherKind, Result, SourceInstance, SourceLoader};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use vesper_core::instance::{Instance, InstanceConfig, InstanceStore};
use vesper_core::paths::InstanceDirs;
use vesper_mods::ContentKind;
use vesper_mods::manifest::{Entry, Manifest, Source};

/// Written into the new instance: where it came from.
pub const PROVENANCE_FILE: &str = "vesper-import.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOptions {
    pub name: String,
    pub categories: HashSet<Category>,
    /// Share linkable folders with the source launcher instead of copying them.
    pub link: bool,
    /// Add the Vesper client mod on the first Play.
    pub vesper_client: bool,
}

impl ImportOptions {
    pub fn defaults(plan: &ImportPlan) -> Self {
        Self {
            name: plan.source.name.clone(),
            categories: Category::ALL.into_iter().filter(|c| c.default_on() && plan.has(*c)).collect(),
            link: false,
            vesper_client: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportReport {
    pub instance: Instance,
    pub files: u64,
    pub bytes: u64,
    pub linked: Vec<String>,
    pub mods: ModCounts,
    pub warnings: Vec<Warning>,
}

/// The new instance's config: launcher defaults (`base`) + what the source says.
pub fn config_for(plan: &ImportPlan, opts: &ImportOptions, mut base: InstanceConfig) -> Result<InstanceConfig> {
    let s = &plan.source;
    if s.unsupported().is_some() {
        return Err(ImportError::Other(format!("{} cannot run in Vesper; import its settings instead", s.name)));
    }
    base.name = opts.name.trim().to_owned();
    if base.name.is_empty() {
        base.name = s.name.clone();
    }
    base.game_version = s.game_version.clone().unwrap_or_default();
    base.loader = s.loader.vesper().unwrap_or_default();
    base.loader_version = if s.loader == SourceLoader::Fabric { s.loader_version.clone() } else { None };
    if let Some(m) = s.memory_mb {
        base.memory_mb = m;
    }
    // The source's own JVM flags replace the launcher defaults; heap flags come from memory_mb and
    // flags Vesper never passes (UseCompactObjectHeaders) are dropped here already.
    let jvm: Vec<String> = s
        .jvm_args
        .iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty() && !a.starts_with("-Xmx") && !a.starts_with("-Xms"))
        .filter(|a| !vesper_core::instance::FORBIDDEN_JVM_ARGS.iter().any(|f| a.eq_ignore_ascii_case(f)))
        .collect();
    if !jvm.is_empty() {
        base.jvm_args = jvm;
    }
    base.onboarded = true;
    base.vesper_client = opts.vesper_client;
    Ok(base)
}

pub(crate) fn entry_for(m: &crate::scan::ModFile) -> Entry {
    let now = vesper_core::now_unix();
    match (&m.state, &m.version) {
        (ModState::Identified, Some(v)) => Entry {
            project_id: v.project_id.clone(),
            version_id: v.id.clone(),
            title: m.title(),
            version_number: v.version_number.clone(),
            kind: ContentKind::Mod,
            file_name: m.file_name.clone(),
            sha1: m.sha1.clone(),
            sha512: m.sha512.clone(),
            url: v.files.iter().find(|f| f.hashes.sha1.eq_ignore_ascii_case(&m.sha1)).map(|f| f.url.clone()).unwrap_or_default(),
            size: m.size,
            explicit: !m.dependency,
            source: Source::Modrinth,
            requires: m.requires.clone(),
            incompatible: m.incompatible.clone(),
            icon_url: m.project.as_ref().and_then(|p| p.icon_url.clone()),
            description: m.project.as_ref().map(|p| p.description.clone()).unwrap_or_default(),
            installed_at: now,
        },
        _ => Entry {
            project_id: format!("file:{}", m.file_name),
            title: m.title(),
            version_number: m.mod_version.clone().unwrap_or_default(),
            kind: ContentKind::Mod,
            file_name: m.file_name.clone(),
            sha1: m.sha1.clone(),
            sha512: m.sha512.clone(),
            size: m.size,
            explicit: true,
            source: Source::Manual,
            installed_at: now,
            ..Default::default()
        },
    }
}

/// Creates a Vesper instance from the plan. On any error (or cancel) the half-made instance is
/// removed again; links inside it are unlinked first so their targets are never entered.
pub fn import_instance(
    plan: &ImportPlan,
    opts: &ImportOptions,
    store: &InstanceStore,
    base: InstanceConfig,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64, &str) + Sync),
) -> Result<ImportReport> {
    let cfg = config_for(plan, opts, base)?;
    let inst = store.create(cfg)?;
    let result = fill(plan, opts, &inst, cancel, progress);
    match result {
        Ok((files, bytes, linked, warnings)) => {
            Ok(ImportReport { instance: inst, files, bytes, linked, mods: plan.mod_counts(), warnings })
        }
        Err(e) => {
            fsutil::remove_tree_safely(&inst.dirs.root);
            Err(e)
        }
    }
}

type Filled = (u64, u64, Vec<String>, Vec<Warning>);

fn fill(plan: &ImportPlan, opts: &ImportOptions, inst: &Instance, cancel: &AtomicBool, progress: &(dyn Fn(u64, u64, &str) + Sync)) -> Result<Filled> {
    let game = inst.dirs.game();
    let total = plan.copy_bytes(&opts.categories, opts.link);
    let mut meter = Meter::new(total, cancel, progress);
    let mut linked = Vec::new();
    let mut warnings = Vec::new();
    meter.report("");
    for item in plan.items.iter().filter(|i| opts.categories.contains(&i.category)) {
        meter.check()?;
        let dest = vesper_core::http::safe_join(&game, &item.dest).ok_or_else(|| ImportError::Other(format!("unsafe path {}", item.dest)))?;
        if opts.link && item.category.linkable() && item.is_dir {
            // The new instance pre-creates some folders; only an empty one may be replaced.
            if dest.is_dir() && std::fs::read_dir(&dest).map(|mut r| r.next().is_none()).unwrap_or(false) {
                let _ = std::fs::remove_dir(&dest);
            }
            match fsutil::link_dir(&item.src, &dest) {
                Ok(()) => {
                    linked.push(item.dest.clone());
                    continue;
                }
                Err(_) => warnings.push(Warning::LinkFailed(item.dest.clone())),
            }
        }
        if item.is_dir {
            fsutil::copy_tree(&item.src, &dest, &|p| looks_secret(p), &mut meter)?;
        } else {
            fsutil::copy_file(&item.src, &dest, &mut meter)?;
        }
    }

    // Mods: always copied (Vesper updates and removes them; that must never touch the source).
    let mods_dir = inst.dirs.mods();
    std::fs::create_dir_all(&mods_dir).map_err(|e| ImportError::io(mods_dir.display(), e))?;
    let mut manifest = Manifest::load(&inst.dirs.manifest_file());
    for m in plan.mods.iter().filter(|m| !matches!(m.state, ModState::Skipped(_))) {
        let name = vesper_mods::apply::sanitize_file_name(&m.file_name);
        let dest = if m.disabled { mods_dir.join(format!("{name}.disabled")) } else { mods_dir.join(&name) };
        fsutil::copy_file(&m.src, &dest, &mut meter)?;
        let mut e = entry_for(m);
        e.file_name = name;
        manifest.upsert(e);
    }
    manifest.save(&inst.dirs.manifest_file())?;
    meter.report("");
    if opts.categories.contains(&Category::Options) && game.join("options.txt").is_file() {
        mark_client_defaults_done(&game);
    }

    let provenance = serde_json::json!({
        "launcher": plan.source.launcher.key(),
        "name": plan.source.name,
        "path": plan.source.game_dir.display().to_string(),
        "game_version": plan.source.game_version,
        "loader": plan.source.loader.label(),
        "loader_version": plan.source.loader_version,
        "linked": linked,
        "imported_at": vesper_core::now_unix(),
    });
    let _ = std::fs::write(inst.dirs.root.join(PROVENANCE_FILE), serde_json::to_vec_pretty(&provenance).unwrap_or_default());
    Ok((meter.files, meter.done, linked, warnings))
}

/// The Vesper client mod applies one-time defaults (GUI scale 3 when options.txt says Auto) unless
/// `config/vesper-state.properties` says they ran. Imported options are the player's own choice, so
/// the flag is set. A `config/` linked to another launcher is never written into.
pub const CLIENT_STATE_FILE: &str = "config/vesper-state.properties";

pub(crate) fn mark_client_defaults_done(game: &Path) {
    let cfg = game.join("config");
    if fsutil::is_link(&cfg) {
        return;
    }
    let path = game.join(CLIENT_STATE_FILE);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if old.lines().any(|l| l.trim().replace(' ', "") == "defaultsApplied=true") {
        return;
    }
    let mut text: String = old.lines().filter(|l| !l.trim_start().starts_with("defaultsApplied")).map(|l| format!("{l}\n")).collect();
    text.push_str("defaultsApplied=true\n");
    let _ = std::fs::create_dir_all(&cfg);
    let _ = std::fs::write(&path, text);
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsChoice {
    pub groups: Vec<Group>,
    pub mod_configs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsReport {
    /// options.txt keys changed or added.
    pub keys: usize,
    pub config_files: u64,
    /// Copies of everything that was overwritten.
    pub backup: Option<PathBuf>,
    /// The target's `config/` is linked to another launcher: left alone.
    pub config_linked: bool,
}

fn backup_file(src: &Path, backup_root: &Path, rel: &Path) -> Result<()> {
    let to = backup_root.join(rel);
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p).map_err(|e| ImportError::io(p.display(), e))?;
    }
    std::fs::copy(src, &to).map_err(|e| ImportError::io(src.display(), e))?;
    Ok(())
}

/// Copies only settings into an existing instance: the chosen `options.txt` groups (merged, the
/// rest of the target's options stay) and, if asked, the mod configs (`config/`, file by file).
/// Everything overwritten is first copied to `backups/settings-before-import-<time>/`.
pub fn import_settings(source: &SourceInstance, target: &InstanceDirs, choice: &SettingsChoice, cancel: &AtomicBool) -> Result<SettingsReport> {
    let game = target.game();
    std::fs::create_dir_all(&game).map_err(|e| ImportError::io(game.display(), e))?;
    let backup = target.backups().join(format!("settings-before-import-{}", vesper_core::now_unix()));
    let mut report = SettingsReport::default();
    let mut backed_up = false;

    let src_opts = source.game_dir.join("options.txt");
    if !choice.groups.is_empty() && src_opts.is_file() {
        let source_text = std::fs::read_to_string(&src_opts).map_err(|e| ImportError::io(src_opts.display(), e))?;
        let dst = game.join("options.txt");
        let target_text = std::fs::read_to_string(&dst).unwrap_or_default();
        let (merged, n) = options::merge(&target_text, &source_text, &choice.groups);
        if n > 0 {
            if dst.is_file() {
                backup_file(&dst, &backup, Path::new("options.txt"))?;
                backed_up = true;
            }
            std::fs::write(&dst, merged).map_err(|e| ImportError::io(dst.display(), e))?;
        }
        report.keys = n;
    }

    let src_cfg = source.game_dir.join("config");
    let dst_cfg = game.join("config");
    if choice.mod_configs && src_cfg.is_dir() {
        if fsutil::is_link(&dst_cfg) {
            report.config_linked = true;
        } else {
            let mut stack = vec![src_cfg.clone()];
            while let Some(dir) = stack.pop() {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(ImportError::Cancelled);
                }
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for e in rd.flatten() {
                    let p = e.path();
                    let Ok(ft) = e.file_type() else { continue };
                    if ft.is_symlink() || looks_secret(&p) {
                        continue;
                    }
                    if ft.is_dir() {
                        stack.push(p);
                        continue;
                    }
                    let rel = p.strip_prefix(&src_cfg).unwrap_or(&p).to_path_buf();
                    let to = dst_cfg.join(&rel);
                    if to.is_file() {
                        if std::fs::read(&to).ok() == std::fs::read(&p).ok() {
                            continue;
                        }
                        backup_file(&to, &backup.join("config"), &rel)?;
                        backed_up = true;
                    }
                    if let Some(parent) = to.parent() {
                        std::fs::create_dir_all(parent).map_err(|err| ImportError::io(parent.display(), err))?;
                    }
                    std::fs::copy(&p, &to).map_err(|err| ImportError::io(p.display(), err))?;
                    report.config_files += 1;
                }
            }
        }
    }
    if backed_up {
        report.backup = Some(backup);
    }
    Ok(report)
}

/// Default for "Add the Vesper client mod": Fabric on the version the Vesper jar is built for.
pub fn vesper_client_fits(source: &SourceInstance, vesper_game_version: &str) -> bool {
    source.loader == SourceLoader::Fabric && source.game_version.as_deref() == Some(vesper_game_version)
}

/// Short provenance line for logs ("Modrinth App · Midnight").
pub fn describe(source: &SourceInstance) -> String {
    let l = if source.launcher == LauncherKind::Folder { "Folder" } else { source.launcher.label() };
    format!("{l} · {}", source.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{identify, scan, tests::game_dir};
    use std::collections::BTreeMap;
    use vesper_core::paths::VesperDirs;

    /// path -> (size, sha1) for every file (and link) below `root`, without following links.
    fn snapshot(root: &Path) -> BTreeMap<String, (u64, String, bool)> {
        let mut out = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                let meta = std::fs::symlink_metadata(&p).unwrap();
                let modified = meta.modified().ok().map(|t| format!("{t:?}")).unwrap_or_default();
                if meta.file_type().is_symlink() {
                    out.insert(rel, (0, modified, true));
                } else if meta.is_dir() {
                    out.insert(rel, (0, modified, false));
                    stack.push(p);
                } else {
                    out.insert(rel, (meta.len(), format!("{}{modified}", vesper_core::sha1_hex(&std::fs::read(&p).unwrap())), false));
                }
            }
        }
        out
    }

    #[test]
    fn full_import_copy_then_link_never_touches_the_source() {
        let d = tempfile::tempdir().unwrap();
        let (src, api) = game_dir(d.path());
        let before = snapshot(&src.game_dir);
        let mut plan = scan(&src, &AtomicBool::new(false)).unwrap();
        identify(&mut plan, &api);
        let store = InstanceStore::new(VesperDirs::at(d.path().join("vesper")));

        // Copy everything (worlds, screenshots and mod data included).
        let mut opts = ImportOptions::defaults(&plan);
        assert!(!opts.categories.contains(&Category::Saves), "worlds are opt-in");
        opts.categories.extend([Category::Saves, Category::Screenshots, Category::ModData]);
        let calls = std::sync::Mutex::new(0u32);
        let r = import_instance(&plan, &opts, &store, InstanceConfig::default(), &AtomicBool::new(false), &|done, total, _| {
            assert!(done <= total);
            *calls.lock().unwrap() += 1;
        })
        .unwrap();
        assert!(*calls.lock().unwrap() > 0);
        let g = r.instance.dirs.game();
        assert_eq!(r.instance.config.game_version, "1.21.11");
        assert_eq!(r.instance.config.loader_version.as_deref(), Some("0.18.4"));
        assert!(r.instance.config.onboarded);
        assert!(g.join("options.txt").is_file() && g.join("servers.dat").is_file());
        assert!(g.join("config/sub/deep.toml").is_file());
        assert!(!g.join("config/discord-token.txt").exists(), "secret-looking file left out");
        assert!(g.join("saves/World A/level.dat").is_file() && g.join("saves/World A (2)/level.dat").is_file());
        assert!(g.join("xaero/waypoints.txt").is_file());
        assert!(!g.join("essential").exists());
        assert!(g.join("mods/iris-1.10.8.jar").is_file());
        assert!(g.join("mods/old-thing.jar.disabled").is_file(), "disabled stays disabled");
        assert!(!g.join("mods/iris-1.10.8.jar.disabled").exists(), "duplicate disabled copy skipped");
        assert!(std::fs::read_dir(g.join("mods")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().to_lowercase().contains("prestige")));
        let m = Manifest::load(&r.instance.dirs.manifest_file());
        assert_eq!(m.entries.len(), 6, "{:#?}", m.entries);
        let sodium = m.get("AANobbMI").unwrap();
        assert!(!sodium.explicit, "dependency of Iris");
        assert_eq!(sodium.source, Source::Modrinth);
        assert!(sodium.url.starts_with("https://cdn.modrinth.com/"));
        let iris = m.get("YL57xq9U").unwrap();
        assert!(iris.explicit);
        assert_eq!(iris.requires, vec!["AANobbMI"]);
        let own = m.get("file:own.jar").unwrap();
        assert_eq!((own.source, own.title.as_str()), (Source::Manual, "My Mod"));
        let old = m.get("OLD00001").unwrap();
        assert!(!old.enabled(&r.instance.dirs) && old.path(&r.instance.dirs).exists());
        assert!(r.instance.dirs.root.join(PROVENANCE_FILE).is_file());
        assert!(m.orphans().is_empty(), "nothing auto-removable right after import");

        // Link mode: folders become links into the source.
        let mut link = opts.clone();
        link.link = true;
        link.name = "Linked".into();
        let r2 = import_instance(&plan, &link, &store, InstanceConfig::default(), &AtomicBool::new(false), &|_, _, _| {}).unwrap();
        let g2 = r2.instance.dirs.game();
        assert!(fsutil::is_link(&g2.join("config")) && fsutil::is_link(&g2.join("resourcepacks")), "{:?}", r2.warnings);
        assert!(fsutil::is_link(&g2.join("saves/World A")));
        assert!(!fsutil::is_link(&g2.join("options.txt")) && g2.join("options.txt").is_file(), "files are copied");
        assert!(!fsutil::is_link(&g2.join("mods")), "mods are never linked");
        assert!(r2.bytes < r.bytes);

        // Deleting the linked instance does not enter the links.
        store.delete(&r2.instance.id).unwrap();
        assert_eq!(snapshot(&src.game_dir), before, "source launcher files changed");

        // Cancel removes the half-made instance.
        let cancel = AtomicBool::new(true);
        let mut c = opts.clone();
        c.name = "Cancelled".into();
        assert!(matches!(import_instance(&plan, &c, &store, InstanceConfig::default(), &cancel, &|_, _, _| {}), Err(ImportError::Cancelled)));
        assert!(store.list().iter().all(|i| i.config.name != "Cancelled"));
        assert_eq!(snapshot(&src.game_dir), before);
    }

    #[test]
    fn unsupported_sources_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let (mut src, _) = game_dir(d.path());
        src.loader = SourceLoader::Forge;
        let plan = scan(&src, &AtomicBool::new(false)).unwrap();
        let store = InstanceStore::new(VesperDirs::at(d.path().join("vesper")));
        assert!(import_instance(&plan, &ImportOptions::defaults(&plan), &store, InstanceConfig::default(), &AtomicBool::new(false), &|_, _, _| {}).is_err());
        assert!(store.list().is_empty());
    }

    #[test]
    fn settings_only_merges_and_backs_up() {
        let d = tempfile::tempdir().unwrap();
        let (src, _) = game_dir(d.path());
        let before = snapshot(&src.game_dir);
        let target = InstanceDirs { root: d.path().join("target") };
        std::fs::create_dir_all(target.game().join("config")).unwrap();
        std::fs::write(target.game().join("options.txt"), "version:4671\nfov:0.0\nlang:tr_tr\nsoundCategory_music:1.0\n").unwrap();
        std::fs::write(target.game().join("config/sodium-options.json"), b"{\"old\":true}").unwrap();
        let choice = SettingsChoice { groups: vec![Group::Keybinds, Group::Video], mod_configs: true };
        let r = import_settings(&src, &target, &choice, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.keys, 2, "fov changed, jump key added");
        assert_eq!(r.config_files, 2, "sodium-options.json + sub/deep.toml; token file skipped");
        let opts = std::fs::read_to_string(target.game().join("options.txt")).unwrap();
        assert!(opts.contains("lang:tr_tr") && opts.contains("soundCategory_music:1.0"), "untouched groups stay");
        let backup = r.backup.unwrap();
        assert_eq!(std::fs::read(backup.join("config/sodium-options.json")).unwrap(), b"{\"old\":true}");
        assert!(backup.join("options.txt").is_file());
        assert_eq!(snapshot(&src.game_dir), before);
    }
}
