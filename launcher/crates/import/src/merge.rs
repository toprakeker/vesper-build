//! Importing into an EXISTING Vesper instance (headless `--import SRC --into INSTANCE`).
//!
//! Rules (the source wins, nothing of the target is lost):
//! - mods: one copy per mod id. The source's jar replaces the target's, except the Vesper client
//!   jar and a managed target jar that is newer. A mod disabled in the source stays disabled.
//! - options.txt: the source's replaces the target's. servers.dat: merged, no duplicate addresses.
//! - config/ and mod data folders: the source's files win; replaced target files are kept in
//!   `<instance>/backups/before-import-<time>/`.
//! - resource packs, shader packs, screenshots, worlds: copied in; on a name clash with different
//!   content both stay (the incoming one gets a ` (2)` style suffix), identical files are skipped.
//! - memory and JVM flags: the source's (forbidden flags dropped).
//! Callers back up the whole instance first ([`backup_zip`]).

use crate::fsutil::{self, Meter};
use crate::nbt;
use crate::run::{PROVENANCE_FILE, entry_for, mark_client_defaults_done};
use crate::scan::{Category, ImportPlan, ModState, looks_secret};
use crate::{ImportError, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use vesper_core::instance::Instance;
use vesper_mods::manifest::{Manifest, Source};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub files: u64,
    pub bytes: u64,
    /// Source jars copied in (managed / local / disabled among them).
    pub mods_managed: usize,
    pub mods_local: usize,
    pub mods_disabled: usize,
    /// Target jars replaced by the source's copy of the same mod.
    pub mods_replaced: Vec<String>,
    /// Target jars kept instead of the source's (Vesper client, newer managed).
    pub mods_kept: Vec<String>,
    pub servers_added: usize,
    /// Incoming entries renamed because the name was taken (`dest` paths).
    pub renamed: Vec<String>,
    /// Identical files that were already there.
    pub identical: u64,
    /// Target files replaced in config/ and mod data (copies in `backup`).
    pub overwritten: u64,
    pub backup: Option<PathBuf>,
    pub memory_mb: u32,
    pub jvm_args: Vec<String>,
}

/// `<stem> (n)<ext>` for files, `<name> (n)` for folders: the first free name next to `p`.
fn free_name(p: &Path) -> PathBuf {
    let parent = p.parent().unwrap_or(Path::new(""));
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = if p.is_dir() {
        (name.clone(), String::new())
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_owned(), name[i..].to_owned()),
            _ => (name.clone(), String::new()),
        }
    };
    // "World (2)" taken again -> "World (3)", not "World (2) (2)"
    let stem = match stem.rfind(" (") {
        Some(i) if stem.ends_with(')') && stem[i + 2..stem.len() - 1].parse::<u32>().is_ok() => stem[..i].to_owned(),
        _ => stem,
    };
    (2..).map(|n| parent.join(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).unwrap_or_else(|| p.to_path_buf())
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    ma.is_file() && mb.is_file() && ma.len() == mb.len() && vesper_core::hash_file(a).ok().map(|h| h.0) == vesper_core::hash_file(b).ok().map(|h| h.0)
}

fn rel_name(game: &Path, p: &Path) -> String {
    p.strip_prefix(game).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Copies `src` (file or folder) to `dest`, or next to it under a free name when `dest` is taken.
fn copy_in_keep_both(src: &Path, dest: &Path, game: &Path, meter: &mut Meter, r: &mut MergeReport) -> Result<()> {
    let target = if dest.exists() || fsutil::is_link(dest) {
        if same_file(src, dest) {
            r.identical += 1;
            return Ok(());
        }
        let t = free_name(dest);
        r.renamed.push(rel_name(game, &t));
        t
    } else {
        dest.to_path_buf()
    };
    if src.is_dir() {
        fsutil::copy_tree(src, &target, &|p| looks_secret(p), meter)?;
    } else {
        fsutil::copy_file(src, &target, meter)?;
    }
    Ok(())
}

/// Copies a folder tree file by file; the source's files win, replaced ones go to `backup`.
fn overlay_tree(src: &Path, dst: &Path, game: &Path, backup: &Path, meter: &mut Meter, r: &mut MergeReport) -> Result<()> {
    if fsutil::is_link(dst) {
        // Shared with another launcher: never written into.
        return Ok(());
    }
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((from, to)) = stack.pop() {
        meter.check()?;
        let rd = std::fs::read_dir(&from).map_err(|e| ImportError::io(from.display(), e))?;
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() || looks_secret(&p) {
                continue;
            }
            let t = to.join(e.file_name());
            if ft.is_dir() {
                if t.is_file() {
                    move_to_backup(&t, game, backup, r)?;
                }
                stack.push((p, t));
            } else if ft.is_file() {
                if t.exists() {
                    if same_file(&p, &t) {
                        r.identical += 1;
                        continue;
                    }
                    move_to_backup(&t, game, backup, r)?;
                    r.overwritten += 1;
                }
                fsutil::copy_file(&p, &t, meter)?;
            }
        }
    }
    Ok(())
}

fn move_to_backup(p: &Path, game: &Path, backup: &Path, r: &mut MergeReport) -> Result<()> {
    let to = backup.join(p.strip_prefix(game).unwrap_or(p));
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ImportError::io(parent.display(), e))?;
    }
    if std::fs::rename(p, &to).is_err() {
        if p.is_dir() {
            return Err(ImportError::Other(format!("could not move {} aside", p.display())));
        }
        std::fs::copy(p, &to).map_err(|e| ImportError::io(p.display(), e))?;
        std::fs::remove_file(p).map_err(|e| ImportError::io(p.display(), e))?;
    }
    r.backup = Some(backup.to_path_buf());
    Ok(())
}

struct TargetJar {
    path: PathBuf,
    /// Without `.disabled`.
    file_name: String,
    mod_id: Option<String>,
    version: Option<String>,
}

fn target_jars(mods: &Path) -> Vec<TargetJar> {
    let Ok(rd) = std::fs::read_dir(mods) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let base = name.strip_suffix(".disabled").unwrap_or(&name).to_owned();
        if !base.to_lowercase().ends_with(".jar") {
            continue;
        }
        let info = vesper_mods::fabric::read_jar(&p);
        out.push(TargetJar { path: p, file_name: base, mod_id: info.as_ref().map(|i| i.id.clone()), version: info.map(|i| i.version) });
    }
    out
}

fn is_vesper_client(id: Option<&str>, file: &str) -> bool {
    id == Some("vesper") || (id.is_none() && file.to_lowercase().starts_with("vesper-"))
}

/// Merges the plan's picked categories and its mods into `target`. The game must not be running.
pub fn import_into(
    plan: &ImportPlan,
    categories: &HashSet<Category>,
    target: &mut Instance,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64, &str) + Sync),
) -> Result<MergeReport> {
    let s = &plan.source;
    if s.unsupported().is_some() {
        return Err(ImportError::Other(format!("{} cannot run in Vesper; import its settings instead", s.name)));
    }
    if s.game_version.as_deref().is_some_and(|v| v != target.config.game_version) {
        return Err(ImportError::Other(format!(
            "{} is Minecraft {}, {} is {}: merge only into the same version",
            s.name,
            s.game_version.as_deref().unwrap_or("?"),
            target.config.name,
            target.config.game_version
        )));
    }
    let game = target.dirs.game();
    let backup = target.dirs.backups().join(format!("before-import-{}", vesper_core::now_unix()));
    let total = plan.copy_bytes(categories, false);
    let mut meter = Meter::new(total, cancel, progress);
    let mut r = MergeReport::default();
    meter.report("");

    for item in plan.items.iter().filter(|i| categories.contains(&i.category)) {
        meter.check()?;
        let dest = vesper_core::http::safe_join(&game, &item.dest).ok_or_else(|| ImportError::Other(format!("unsafe path {}", item.dest)))?;
        match item.category {
            Category::Options => {
                if dest.is_file() {
                    move_to_backup(&dest, &game, &backup, &mut r)?;
                }
                fsutil::copy_file(&item.src, &dest, &mut meter)?;
            }
            Category::Servers => {
                let theirs = std::fs::read(&item.src).map_err(|e| ImportError::io(item.src.display(), e))?;
                match std::fs::read(&dest) {
                    Ok(ours) => match nbt::merge_servers(&theirs, &ours) {
                        Ok((merged, added)) => {
                            move_to_backup(&dest, &game, &backup, &mut r)?;
                            std::fs::write(&dest, merged).map_err(|e| ImportError::io(dest.display(), e))?;
                            r.servers_added = added;
                            meter.add(item.size, "servers.dat");
                        }
                        // Unreadable list on either side: the source's file, the old one kept aside.
                        Err(_) => {
                            move_to_backup(&dest, &game, &backup, &mut r)?;
                            fsutil::copy_file(&item.src, &dest, &mut meter)?;
                        }
                    },
                    Err(_) => {
                        fsutil::copy_file(&item.src, &dest, &mut meter)?;
                    }
                }
            }
            Category::Config | Category::ModData => {
                if item.is_dir {
                    overlay_tree(&item.src, &dest, &game, &backup, &mut meter, &mut r)?;
                } else {
                    copy_in_keep_both(&item.src, &dest, &game, &mut meter, &mut r)?;
                }
            }
            Category::Saves => copy_in_keep_both(&item.src, &dest, &game, &mut meter, &mut r)?,
            Category::ResourcePacks | Category::ShaderPacks | Category::Screenshots => {
                if fsutil::is_link(&dest) {
                    continue;
                }
                std::fs::create_dir_all(&dest).map_err(|e| ImportError::io(dest.display(), e))?;
                let rd = std::fs::read_dir(&item.src).map_err(|e| ImportError::io(item.src.display(), e))?;
                let mut children: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| !fsutil::is_link(p) && !looks_secret(p)).collect();
                children.sort();
                for c in children {
                    let d = dest.join(c.file_name().unwrap_or_default());
                    copy_in_keep_both(&c, &d, &game, &mut meter, &mut r)?;
                }
            }
        }
    }

    // ---- Mods ----
    let mods_dir = target.dirs.mods();
    std::fs::create_dir_all(&mods_dir).map_err(|e| ImportError::io(mods_dir.display(), e))?;
    let manifest_path = target.dirs.manifest_file();
    let mut manifest = Manifest::load(&manifest_path);
    let existing = target_jars(&mods_dir);
    let mut removed: HashSet<PathBuf> = HashSet::new();
    let incoming: Vec<&crate::scan::ModFile> = plan.mods.iter().filter(|m| !matches!(m.state, ModState::Skipped(_))).collect();
    for m in incoming {
        meter.check()?;
        let name = vesper_mods::apply::sanitize_file_name(&m.file_name);
        // Target jars of the same mod (by id; by file name when a jar has no fabric.mod.json).
        let same: Vec<&TargetJar> = existing
            .iter()
            .filter(|t| !removed.contains(&t.path))
            .filter(|t| match (&m.mod_id, &t.mod_id) {
                (Some(a), Some(b)) => a == b,
                _ => t.file_name.eq_ignore_ascii_case(&name),
            })
            .collect();
        // A disabled source copy next to an enabled one of the same mod in the source: the
        // enabled one does the merging; this one only comes along if its file name is free.
        let keep_target = same.iter().find(|t| {
            if is_vesper_client(t.mod_id.as_deref(), &t.file_name) {
                return true;
            }
            let managed = manifest.by_file(vesper_mods::ContentKind::Mod, &t.file_name).is_some_and(|e| e.source == Source::Modrinth);
            managed
                && matches!((&t.version, &m.mod_version), (Some(a), Some(b)) if vesper_mods::fabric::compare(a, b) == Some(std::cmp::Ordering::Greater))
        });
        if m.disabled && same.iter().any(|t| !t.path.to_string_lossy().ends_with(".disabled")) && plan.mods.iter().any(|o| !o.disabled && o.mod_id.is_some() && o.mod_id == m.mod_id && !matches!(o.state, ModState::Skipped(_))) {
            // Older disabled copy in the source of a mod the source also has enabled: the enabled
            // one handles the target's copy; bring the disabled file only if its name is free.
            let dest = mods_dir.join(format!("{name}.disabled"));
            if !dest.exists() && !mods_dir.join(&name).exists() {
                fsutil::copy_file(&m.src, &dest, &mut meter)?;
                let mut e = entry_for(m);
                e.file_name = name;
                if manifest.get(&e.project_id).is_none() {
                    manifest.upsert(e);
                }
                r.mods_disabled += 1;
                r.mods_local += usize::from(m.state != ModState::Identified);
                r.mods_managed += usize::from(m.state == ModState::Identified);
            }
            continue;
        }
        if let Some(t) = keep_target {
            r.mods_kept.push(t.file_name.clone());
            // The source has it switched off: switch the kept copy off too (never the Vesper client).
            if m.disabled && !is_vesper_client(t.mod_id.as_deref(), &t.file_name) && !t.path.to_string_lossy().ends_with(".disabled") {
                let off = vesper_mods::manifest::disabled_path(&t.path);
                std::fs::rename(&t.path, &off).map_err(|e| ImportError::io(t.path.display(), e))?;
            }
            continue;
        }
        for t in &same {
            move_to_backup(&t.path, &game, &backup, &mut r)?;
            removed.insert(t.path.clone());
            manifest.entries.retain(|e| !(e.kind == vesper_mods::ContentKind::Mod && e.file_name.eq_ignore_ascii_case(&t.file_name)));
            r.mods_replaced.push(t.file_name.clone());
        }
        // Same file name, different mod (or a leftover): the source's file wins, the old one is kept aside.
        for n in [name.clone(), format!("{name}.disabled")] {
            let p = mods_dir.join(&n);
            if p.exists() && !removed.contains(&p) {
                move_to_backup(&p, &game, &backup, &mut r)?;
                removed.insert(p);
            }
        }
        let dest = if m.disabled { mods_dir.join(format!("{name}.disabled")) } else { mods_dir.join(&name) };
        fsutil::copy_file(&m.src, &dest, &mut meter)?;
        let mut e = entry_for(m);
        e.file_name = name;
        // One entry per project: a managed target entry of the same project is replaced.
        manifest.entries.retain(|x| !(x.project_id == e.project_id && x.file_name != e.file_name && !Path::new(&mods_dir).join(&x.file_name).exists()));
        manifest.upsert(e);
        match m.state {
            ModState::Identified => r.mods_managed += 1,
            _ => r.mods_local += 1,
        }
        if m.disabled {
            r.mods_disabled += 1;
        }
    }
    // Entries whose files are gone (replaced above) are dropped.
    manifest.entries.retain(|e| e.kind != vesper_mods::ContentKind::Mod || e.path(&target.dirs).exists());
    manifest.save(&manifest_path)?;
    meter.report("");

    if categories.contains(&Category::Options) && game.join("options.txt").is_file() {
        mark_client_defaults_done(&game);
    }

    // ---- Memory + JVM ----
    if let Some(mb) = s.memory_mb {
        target.config.memory_mb = mb;
    }
    let jvm: Vec<String> = s
        .jvm_args
        .iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty() && !a.starts_with("-Xmx") && !a.starts_with("-Xms"))
        .filter(|a| !vesper_core::instance::FORBIDDEN_JVM_ARGS.iter().any(|f| a.eq_ignore_ascii_case(f)))
        .collect();
    if !jvm.is_empty() {
        target.config.jvm_args = jvm;
    }
    if target.config.loader_version.is_none() {
        target.config.loader_version = s.loader_version.clone();
    }
    target.save()?;
    r.memory_mb = target.config.memory_mb;
    r.jvm_args = target.config.effective_jvm_args();

    let provenance = serde_json::json!({
        "launcher": s.launcher.key(),
        "name": s.name,
        "path": s.game_dir.display().to_string(),
        "game_version": s.game_version,
        "loader": s.loader.label(),
        "loader_version": s.loader_version,
        "mode": "merge",
        "imported_at": vesper_core::now_unix(),
    });
    let _ = std::fs::write(target.dirs.root.join(PROVENANCE_FILE), serde_json::to_vec_pretty(&provenance).unwrap_or_default());
    r.files = meter.files;
    r.bytes = meter.done;
    Ok(r)
}

/// Zips the whole instance folder (links are not followed) to `to_dir/<prefix>-<time>.zip`.
pub fn backup_zip(root: &Path, to_dir: &Path, prefix: &str) -> Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(to_dir).map_err(|e| ImportError::io(to_dir.display(), e))?;
    let out = to_dir.join(format!("{prefix}-{}.zip", vesper_core::now_unix()));
    let tmp = out.with_extension("zip.part");
    let f = std::fs::File::create(&tmp).map_err(|e| ImportError::io(tmp.display(), e))?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let mut stack = vec![root.to_path_buf()];
    let mut buf = vec![0u8; 1 << 20];
    while let Some(dir) = stack.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|e| ImportError::io(dir.display(), e))?;
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() || fsutil::is_link(&p) {
                continue;
            }
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if ft.is_dir() {
                z.add_directory(format!("{rel}/"), opts).map_err(|e| ImportError::Other(e.to_string()))?;
                stack.push(p);
            } else if ft.is_file() {
                z.start_file(rel, opts).map_err(|e| ImportError::Other(e.to_string()))?;
                let mut src = std::fs::File::open(&p).map_err(|e| ImportError::io(p.display(), e))?;
                loop {
                    let n = std::io::Read::read(&mut src, &mut buf).map_err(|e| ImportError::io(p.display(), e))?;
                    if n == 0 {
                        break;
                    }
                    z.write_all(&buf[..n]).map_err(|e| ImportError::io(tmp.display(), e))?;
                }
            }
        }
    }
    z.finish().map_err(|e| ImportError::Other(e.to_string()))?;
    std::fs::rename(&tmp, &out).map_err(|e| ImportError::io(out.display(), e))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::tests::servers_dat;
    use crate::scan::tests::{game_dir, jar};
    use crate::scan::{identify, scan};
    use vesper_core::instance::{InstanceConfig, InstanceStore};
    use vesper_core::paths::VesperDirs;

    fn jar_v(id: &str, version: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, format!(r#"{{"id":"{id}","name":"{id}","version":"{version}"}}"#).as_bytes()).unwrap();
        z.finish().unwrap();
        buf
    }

    #[test]
    fn merge_into_existing_instance() {
        let d = tempfile::tempdir().unwrap();
        let (mut src, api) = game_dir(d.path());
        src.memory_mb = Some(6144);
        src.jvm_args = vec!["-XX:+UseG1GC".into(), "-XX:+UseCompactObjectHeaders".into(), "-Xmx2G".into()];
        std::fs::write(src.game_dir.join("servers.dat"), servers_dat(&[("A", "a.example.org"), ("B", "b.example.org")])).unwrap();
        let mut plan = scan(&src, &AtomicBool::new(false)).unwrap();
        identify(&mut plan, &api);

        let store = InstanceStore::new(VesperDirs::at(d.path().join("vesper")));
        let mut inst = store.create(InstanceConfig { name: "Vesper".into(), game_version: "1.21.11".into(), ..Default::default() }).unwrap();
        let g = inst.dirs.game();
        let mods = inst.dirs.mods();
        std::fs::write(mods.join("vesper-1.21.11-0.5.1.jar"), jar_v("vesper", "0.5.1")).unwrap();
        std::fs::write(mods.join("fabric-api-0.140.0.jar"), jar("fabric-api", "Fabric API")).unwrap();
        std::fs::write(mods.join("ownmod-old.jar"), jar("ownmod", "My Mod")).unwrap();
        std::fs::write(mods.join("zoomify.jar"), jar("zoomify", "Zoomify")).unwrap();
        std::fs::create_dir_all(g.join("config")).unwrap();
        std::fs::write(g.join("config/sodium-options.json"), b"{\"mine\":1}").unwrap();
        std::fs::write(g.join("config/vesper.json"), b"{}").unwrap();
        std::fs::write(g.join("options.txt"), "version:4671\nguiScale:0\n").unwrap();
        std::fs::write(g.join("servers.dat"), servers_dat(&[("a again", "A.example.org:25565"), ("Mine", "mine.example.org")])).unwrap();
        std::fs::write(g.join("resourcepacks/Low Fire.zip"), b"another pack").unwrap();
        std::fs::write(g.join("shaderpacks/Complementary.zip"), b"shader").unwrap();
        std::fs::create_dir_all(g.join("saves/World A")).unwrap();
        std::fs::write(g.join("saves/World A/level.dat"), b"mine").unwrap();

        let all: HashSet<Category> = Category::ALL.into_iter().collect();
        let r = import_into(&plan, &all, &mut inst, &AtomicBool::new(false), &|_, _, _| {}).unwrap();

        // Mods: one per id, the source's wins, the Vesper client stays.
        let names: HashSet<String> = std::fs::read_dir(&mods).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.contains("vesper-1.21.11-0.5.1.jar"));
        assert!(names.contains("fabric-api-0.141.7.jar") && !names.contains("fabric-api-0.140.0.jar"), "{names:?}");
        assert!(names.contains("own.jar") && !names.contains("ownmod-old.jar"));
        assert!(names.contains("zoomify.jar"), "target-only mods stay");
        assert!(names.contains("old-thing.jar.disabled"), "disabled stays disabled");
        assert!(!names.iter().any(|n| n.to_lowercase().contains("prestige")));
        assert_eq!(names.iter().filter(|n| n.starts_with("vesper-")).count(), 1);
        assert!(r.mods_replaced.contains(&"fabric-api-0.140.0.jar".to_string()));
        assert!(r.backup.as_ref().unwrap().join("minecraft/mods/fabric-api-0.140.0.jar").is_file() || r.backup.as_ref().unwrap().join("mods/fabric-api-0.140.0.jar").is_file());
        let m = Manifest::load(&inst.dirs.manifest_file());
        assert_eq!(m.get("P7dR8mSH").unwrap().file_name, "fabric-api-0.141.7.jar", "managed entry tracked");
        assert!(m.entries.iter().all(|e| e.path(&inst.dirs).exists()));

        // Settings.
        assert!(std::fs::read_to_string(g.join("options.txt")).unwrap().contains("fov:0.5"));
        assert_eq!(std::fs::read(g.join("config/sodium-options.json")).unwrap(), b"{}", "source config wins");
        assert!(g.join("config/vesper.json").is_file(), "target-only config stays");
        assert!(std::fs::read_to_string(g.join(crate::run::CLIENT_STATE_FILE)).unwrap().contains("defaultsApplied=true"));
        assert!(!g.join("config/discord-token.txt").exists());
        assert_eq!(r.servers_added, 1);
        // Content: keep both on clashes, skip identical.
        assert_eq!(std::fs::read(g.join("resourcepacks/Low Fire.zip")).unwrap(), b"another pack");
        assert_eq!(std::fs::read(g.join("resourcepacks/Low Fire (2).zip")).unwrap(), b"pack");
        assert!(!g.join("shaderpacks/Complementary (2).zip").exists(), "identical file skipped");
        assert_eq!(std::fs::read(g.join("saves/World A/level.dat")).unwrap(), b"mine");
        assert!(g.join("saves/World A (2)/level.dat").is_file() && g.join("saves/World A (3)/level.dat").is_file());
        assert!(g.join("xaero/waypoints.txt").is_file() && g.join("screenshots/2026-12-01.png").is_file());
        // Config.
        let inst2 = store.load(&inst.id).unwrap();
        assert_eq!(inst2.config.memory_mb, 6144);
        assert_eq!(inst2.config.jvm_args, vec!["-XX:+UseG1GC".to_string()]);
        assert!(inst.dirs.root.join(PROVENANCE_FILE).is_file());

        let zip = backup_zip(&inst.dirs.root, &d.path().join("backups"), "Vesper-before").unwrap();
        let za = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        assert!(za.file_names().any(|n| n == "minecraft/options.txt"));
    }
}
