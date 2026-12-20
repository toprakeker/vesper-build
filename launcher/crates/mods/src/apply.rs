//! Carrying out plans and the other changes to an instance's content.

use crate::api::{ModrinthApi, Version};
use crate::fabric::{self, ModInfo};
use crate::manifest::{Entry, Manifest, Source, disabled_path};
use crate::resolve::{Plan, Request};
use crate::{ContentKind, ModsError, Result, Target};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use vesper_core::download::{self, Hash, Job, Progress};
use vesper_core::http::Http;
use vesper_core::paths::InstanceDirs;

/// Modrinth asks clients to stay gentle: at most 4 downloads at once.
pub const MODRINTH_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub installed: Vec<String>,
    pub warnings: Vec<String>,
}

fn folder(inst: &InstanceDirs, kind: ContentKind) -> PathBuf {
    inst.game().join(kind.folder())
}

fn io(e: std::io::Error, what: impl std::fmt::Display) -> ModsError {
    ModsError::Core(vesper_core::Error::io(what, e))
}

/// Fabric mod infos of every enabled jar in `mods/`, except `skip` file names.
pub fn installed_mod_infos(inst: &InstanceDirs, skip: &HashSet<String>) -> Vec<ModInfo> {
    let Ok(rd) = std::fs::read_dir(inst.mods()) else { return Vec::new() };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jar"))
        .filter(|p| !skip.contains(&p.file_name().unwrap_or_default().to_string_lossy().into_owned()))
        .filter_map(|p| fabric::read_jar(&p))
        .collect()
}

/// Downloads, verifies (sha512) and checks a plan, then moves it into the instance and records it.
/// Nothing in the instance changes unless every file arrived intact and no jar `breaks` another.
pub fn execute(
    http: &dyn Http,
    inst: &InstanceDirs,
    manifest_path: &Path,
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<ApplyReport> {
    if !plan.ok() {
        return Err(ModsError::Conflict(plan.conflicts.join("\n")));
    }
    let mut report = ApplyReport { installed: Vec::new(), warnings: plan.warnings.clone() };
    if plan.installs.is_empty() {
        return Ok(report);
    }
    let staging = inst.root.join(format!(".staging-{}", vesper_core::now_unix()));
    let result = (|| {
        let mut jobs = Vec::new();
        let mut staged: Vec<(usize, PathBuf)> = Vec::new();
        for (i, p) in plan.installs.iter().enumerate() {
            let f = p
                .version
                .primary_file()
                .ok_or_else(|| ModsError::Other(format!("{} {} has no file", p.title(), p.version.version_number)))?;
            let name = sanitize_file_name(&f.filename);
            let dest = staging.join(p.kind.folder()).join(&name);
            jobs.push(Job::new(f.url.clone(), dest.clone(), Hash::Sha512(f.hashes.sha512.clone()), (f.size > 0).then_some(f.size)));
            staged.push((i, dest));
        }
        download::run(http, jobs, MODRINTH_CONCURRENCY, cancel, progress)?;

        // Jar-level check: new mods + mods that stay.
        let replaced_files: HashSet<String> =
            plan.installs.iter().filter_map(|p| p.replaces.as_ref().map(|e| e.file_name.clone())).collect();
        let mut infos = installed_mod_infos(inst, &replaced_files);
        let mut new_ids: HashMap<String, String> = HashMap::new();
        for (i, path) in &staged {
            if plan.installs[*i].kind == ContentKind::Mod {
                if let Some(m) = fabric::read_jar(path) {
                    new_ids.insert(m.id.clone(), plan.installs[*i].title());
                    infos.push(m);
                }
            }
        }
        // Two jars with one mod id stop Fabric at start-up. A copy added by hand (or imported) is
        // turned off for the Modrinth one; a second Modrinth project with that id is refused.
        let mut hand_copies: Vec<(PathBuf, String)> = Vec::new();
        {
            let current = Manifest::load(manifest_path);
            if let Ok(rd) = std::fs::read_dir(inst.mods()) {
                for path in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jar")) {
                    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if replaced_files.contains(&file) || staged.iter().any(|(_, s)| s.file_name().is_some_and(|n| n.to_string_lossy() == file)) {
                        continue;
                    }
                    let Some(info) = fabric::read_jar(&path) else { continue };
                    let Some(title) = new_ids.get(&info.id) else { continue };
                    if current.entries.iter().any(|e| e.file_name == file && e.source == Source::Modrinth) {
                        return Err(ModsError::Conflict(format!("{title} is already installed as {file} (same mod id \"{}\"). Remove it first.", info.id)));
                    }
                    hand_copies.push((path, file));
                }
            }
        }
        if !hand_copies.is_empty() {
            let gone: HashSet<&str> = hand_copies.iter().map(|(_, f)| f.as_str()).collect();
            infos = installed_mod_infos(inst, &replaced_files.iter().cloned().chain(gone.iter().map(|s| s.to_string())).collect());
            for (i, path) in &staged {
                if plan.installs[*i].kind == ContentKind::Mod {
                    if let Some(m) = fabric::read_jar(path) {
                        infos.push(m);
                    }
                }
            }
        }
        let check = fabric::check(&infos);
        if !check.errors.is_empty() {
            return Err(ModsError::Conflict(check.errors.join("\n")));
        }
        report.warnings.extend(check.warnings);
        for (id, by) in check.missing {
            report.warnings.push(format!("{by} needs the mod \"{id}\", which is not installed."));
        }

        // Move into place and record.
        let mut manifest = Manifest::load(manifest_path);
        for (i, staged_path) in staged {
            let p = &plan.installs[i];
            let f = p.version.primary_file().expect("checked above");
            let dir = folder(inst, p.kind);
            std::fs::create_dir_all(&dir).map_err(|e| io(e, dir.display()))?;
            let name = staged_path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut was_disabled = false;
            if let Some(old) = &p.replaces {
                let old_path = old.path(inst);
                was_disabled = !old.enabled(inst) && old_path.exists();
                let _ = std::fs::remove_file(&old_path);
            }
            let target = if was_disabled { disabled_path(&dir.join(&name)) } else { dir.join(&name) };
            download::replace_file(&staged_path, &target)?;
            manifest.upsert(Entry {
                project_id: p.version.project_id.clone(),
                version_id: p.version.id.clone(),
                title: p.title(),
                version_number: p.version.version_number.clone(),
                kind: p.kind,
                file_name: name,
                sha1: f.hashes.sha1.clone(),
                sha512: f.hashes.sha512.clone(),
                url: f.url.clone(),
                size: f.size,
                explicit: p.explicit,
                source: Source::Modrinth,
                requires: p.requires.clone(),
                incompatible: p.incompatible.clone(),
                icon_url: p.project.as_ref().and_then(|x| x.icon_url.clone()),
                description: p.project.as_ref().map(|x| x.description.clone()).unwrap_or_default(),
                installed_at: vesper_core::now_unix(),
            });
            report.installed.push(format!("{} {}", p.title(), p.version.version_number));
        }
        for (path, file) in &hand_copies {
            if std::fs::rename(path, disabled_path(path)).is_ok() {
                report.warnings.push(format!("{file} was turned off: it is the same mod as the version just installed."));
            }
        }
        manifest.save(manifest_path)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result.map(|_| report)
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// File names from Modrinth are used as-is unless they would escape the folder.
pub fn sanitize_file_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '\0') { '_' } else { c }).collect();
    let n = n.trim_start_matches('.').to_owned();
    if n.is_empty() { "file.jar".into() } else { n }
}

/// Enables/disables a file by renaming `x.jar` <-> `x.jar.disabled`.
pub fn set_enabled(inst: &InstanceDirs, manifest: &Manifest, project_id: &str, enabled: bool) -> Result<()> {
    let e = manifest.get(project_id).ok_or_else(|| ModsError::Other(format!("{project_id} is not installed")))?;
    let on = folder(inst, e.kind).join(&e.file_name);
    let off = disabled_path(&on);
    let (from, to) = if enabled { (off, on) } else { (on, off) };
    if from.exists() {
        std::fs::rename(&from, &to).map_err(|err| io(err, from.display()))?;
    }
    Ok(())
}

/// Deletes the file and the manifest entry. Returns auto-installed entries nothing needs any more
/// (the caller asks before removing them with [`remove_entries`]).
pub fn uninstall(inst: &InstanceDirs, manifest_path: &Path, project_id: &str) -> Result<Vec<Entry>> {
    let mut m = Manifest::load(manifest_path);
    if let Some(e) = m.remove(project_id) {
        let p = e.path(inst);
        if p.exists() {
            std::fs::remove_file(&p).map_err(|err| io(err, p.display()))?;
        }
    }
    m.save(manifest_path)?;
    Ok(m.orphans().into_iter().cloned().collect())
}

pub fn remove_entries(inst: &InstanceDirs, manifest_path: &Path, project_ids: &[String]) -> Result<()> {
    for id in project_ids {
        uninstall(inst, manifest_path, id)?;
    }
    Ok(())
}

/// Brings the manifest in line with the folders: entries whose file is gone are dropped; files Vesper
/// did not install are hashed and looked up on Modrinth in one batch (`/version_files`). Matches become
/// normal (updatable) entries, unknown files are kept as manual entries.
pub fn sync_folder(api: &dyn ModrinthApi, inst: &InstanceDirs, manifest_path: &Path) -> Result<Manifest> {
    let mut m = Manifest::load(manifest_path);
    let before = m.clone();
    m.entries.retain(|e| e.path(inst).exists());
    let mut unknown: Vec<(ContentKind, PathBuf, String, String)> = Vec::new(); // kind, path, sha1, sha512
    for kind in [ContentKind::Mod, ContentKind::ResourcePack, ContentKind::ShaderPack] {
        // A folder linked to another launcher (import in link mode) is shared, not Vesper's to
        // manage: its files are never recorded, so uninstall/update can never delete them.
        if is_link(&folder(inst, kind)) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(folder(inst, kind)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let base = name.strip_suffix(".disabled").unwrap_or(&name);
            let ok_ext = match kind {
                ContentKind::Mod => base.ends_with(".jar"),
                _ => base.ends_with(".zip") || base.ends_with(".jar"),
            };
            if !ok_ext || m.by_file(kind, base).is_some() {
                continue;
            }
            if let Ok((s1, s5)) = vesper_core::hash_file(&p) {
                unknown.push((kind, p, s1, s5));
            }
        }
    }
    if !unknown.is_empty() {
        let hashes: Vec<String> = unknown.iter().map(|u| u.2.clone()).collect();
        let found = api.versions_by_hash(&hashes).unwrap_or_default();
        let pids: Vec<String> = {
            let mut v: Vec<String> = found.values().map(|v| v.project_id.clone()).collect();
            v.sort();
            v.dedup();
            v
        };
        let projects: HashMap<String, crate::api::Project> = if pids.is_empty() {
            HashMap::new()
        } else if pids.len() == 1 {
            api.project(&pids[0]).map(|p| vec![p]).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect()
        } else {
            api.projects(&pids).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect()
        };
        for (kind, path, s1, s5) in unknown {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let base = name.strip_suffix(".disabled").unwrap_or(&name).to_owned();
            let size = std::fs::metadata(&path).map(|x| x.len()).unwrap_or(0);
            let entry = match found.get(&s1) {
                Some(v) if m.get(&v.project_id).is_none() => {
                    let p = projects.get(&v.project_id);
                    entry_from_version(v, p, kind, base, s1, s5, size, true)
                }
                _ => {
                    let info = if kind == ContentKind::Mod { fabric::read_jar(&path) } else { None };
                    Entry {
                        project_id: format!("file:{base}"),
                        title: info.as_ref().map(|i| if i.name.is_empty() { i.id.clone() } else { i.name.clone() }).unwrap_or_else(|| base.clone()),
                        version_number: info.map(|i| i.version).unwrap_or_default(),
                        kind,
                        file_name: base,
                        sha1: s1,
                        sha512: s5,
                        size,
                        explicit: true,
                        source: Source::Manual,
                        installed_at: vesper_core::now_unix(),
                        ..Default::default()
                    }
                }
            };
            m.upsert(entry);
        }
    }
    if m != before {
        m.save(manifest_path)?;
    }
    Ok(m)
}

#[allow(clippy::too_many_arguments)]
fn entry_from_version(
    v: &Version,
    p: Option<&crate::api::Project>,
    kind: ContentKind,
    file_name: String,
    sha1: String,
    sha512: String,
    size: u64,
    explicit: bool,
) -> Entry {
    use crate::api::DependencyType;
    Entry {
        project_id: v.project_id.clone(),
        version_id: v.id.clone(),
        title: p.map(|p| p.title.clone()).unwrap_or_else(|| file_name.clone()),
        version_number: v.version_number.clone(),
        kind,
        url: v.files.iter().find(|f| f.hashes.sha1 == sha1).map(|f| f.url.clone()).unwrap_or_default(),
        file_name,
        sha1,
        sha512,
        size,
        explicit,
        source: Source::Modrinth,
        requires: v
            .dependencies
            .iter()
            .filter(|d| d.dependency_type == DependencyType::Required)
            .filter_map(|d| d.project_id.clone())
            .collect(),
        incompatible: v
            .dependencies
            .iter()
            .filter(|d| d.dependency_type == DependencyType::Incompatible)
            .filter_map(|d| d.project_id.clone())
            .collect(),
        icon_url: p.and_then(|p| p.icon_url.clone()),
        description: p.map(|p| p.description.clone()).unwrap_or_default(),
        installed_at: vesper_core::now_unix(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub project_id: String,
    pub title: String,
    pub from: String,
    pub to: Version,
}

/// One batch call per content kind (`/version_files/update`).
pub fn check_updates(api: &dyn ModrinthApi, manifest: &Manifest, target: &Target) -> Result<Vec<Update>> {
    let mut out = Vec::new();
    for kind in [ContentKind::Mod, ContentKind::ResourcePack, ContentKind::ShaderPack] {
        let entries: Vec<&Entry> = manifest.entries.iter().filter(|e| e.kind == kind && e.is_modrinth() && !e.sha1.is_empty()).collect();
        if entries.is_empty() {
            continue;
        }
        let t = match kind {
            ContentKind::Mod => target.clone(),
            ContentKind::ResourcePack => Target { game_version: target.game_version.clone(), loader: "minecraft".into() },
            ContentKind::ShaderPack => Target { game_version: target.game_version.clone(), loader: "iris".into() },
        };
        let hashes: Vec<String> = entries.iter().map(|e| e.sha1.clone()).collect();
        let found = api.updates_by_hash(&hashes, &t)?;
        for e in entries {
            if let Some(v) = found.get(&e.sha1) {
                if v.id != e.version_id && v.project_id == e.project_id {
                    out.push(Update { project_id: e.project_id.clone(), title: e.title.clone(), from: e.version_number.clone(), to: v.clone() });
                }
            }
        }
    }
    Ok(out)
}

/// Requests that update the given projects to the versions found by [`check_updates`].
pub fn update_requests(updates: &[Update]) -> Vec<Request> {
    updates.iter().map(|u| Request::version(&u.project_id, &u.to.id)).collect()
}

/// Copies a local jar (the Vesper client mod) into `mods/` and records it.
pub fn install_local(inst: &InstanceDirs, manifest_path: &Path, bytes: &[u8], file_name: &str, title: &str) -> Result<Entry> {
    let dir = inst.mods();
    std::fs::create_dir_all(&dir).map_err(|e| io(e, dir.display()))?;
    let mut m = Manifest::load(manifest_path);
    // Replace an older copy (different file name) of the same local mod.
    let pid = format!("vesper:{}", title.to_lowercase());
    if let Some(old) = m.remove(&pid) {
        let _ = std::fs::remove_file(old.path(inst));
    }
    let name = sanitize_file_name(file_name);
    let path = dir.join(&name);
    std::fs::write(&path, bytes).map_err(|e| io(e, path.display()))?;
    let info = fabric::read_jar(&path);
    let entry = Entry {
        project_id: pid,
        title: title.to_owned(),
        version_number: info.map(|i| i.version).unwrap_or_default(),
        kind: ContentKind::Mod,
        file_name: name,
        sha1: vesper_core::sha1_hex(bytes),
        sha512: vesper_core::sha512_hex(bytes),
        size: bytes.len() as u64,
        explicit: true,
        source: Source::Vesper,
        installed_at: vesper_core::now_unix(),
        ..Default::default()
    };
    m.upsert(entry.clone());
    m.save(manifest_path)?;
    Ok(entry)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalUpdate {
    /// No jar with that mod id in the instance (the user removed it): nothing added.
    NotPresent,
    /// Every copy is turned off (`.disabled`): left alone.
    Disabled,
    UpToDate,
    /// The instance has a newer copy (put there by hand): kept.
    NewerKept(String),
    /// Older copies removed, the given jar installed.
    Updated { from: Vec<String>, to: String },
}

/// Keeps a launcher-shipped mod (the Vesper client) current in an instance: if the enabled jars with
/// `mod_id` are older than `bytes`, they are deleted and `bytes` is installed in their place, so there
/// is always exactly one enabled copy. Same version or newer: untouched apart from removing extra
/// enabled duplicates (two jars with one mod id crash Fabric).
pub fn update_local_mod(inst: &InstanceDirs, manifest_path: &Path, bytes: &[u8], file_name: &str, title: &str, mod_id: &str) -> Result<LocalUpdate> {
    let Some(new_info) = fabric::read_jar_bytes(bytes, file_name) else {
        return Err(ModsError::Other(format!("{file_name} is not a Fabric mod")));
    };
    let new_sha1 = vesper_core::sha1_hex(bytes);
    let mut enabled: Vec<(PathBuf, ModInfo)> = Vec::new();
    let mut any_disabled = false;
    if let Ok(rd) = std::fs::read_dir(inst.mods()) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            if name.ends_with(".jar.disabled") {
                if fabric::read_jar(&p).is_some_and(|i| i.id == mod_id) {
                    any_disabled = true;
                }
            } else if name.ends_with(".jar") {
                if let Some(i) = fabric::read_jar(&p).filter(|i| i.id == mod_id) {
                    enabled.push((p, i));
                }
            }
        }
    }
    if enabled.is_empty() {
        return Ok(if any_disabled { LocalUpdate::Disabled } else { LocalUpdate::NotPresent });
    }
    // Newest first; on equal versions prefer the exact shipped file.
    enabled.sort_by(|a, b| {
        fabric::compare(&b.1.version, &a.1.version)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let sa = vesper_core::hash_file(&a.0).map(|h| h.0 == new_sha1).unwrap_or(false);
                let sb = vesper_core::hash_file(&b.0).map(|h| h.0 == new_sha1).unwrap_or(false);
                sb.cmp(&sa)
            })
    });
    let newest = &enabled[0];
    let cmp = fabric::compare(&newest.1.version, &new_info.version).unwrap_or(std::cmp::Ordering::Less);
    let remove_extra = |keep: &Path| -> Result<()> {
        for (p, _) in enabled.iter().filter(|(p, _)| p != keep) {
            std::fs::remove_file(p).map_err(|e| io(e, p.display()))?;
        }
        Ok(())
    };
    match cmp {
        std::cmp::Ordering::Greater => {
            remove_extra(&newest.0)?;
            Ok(LocalUpdate::NewerKept(newest.1.version.clone()))
        }
        std::cmp::Ordering::Equal => {
            remove_extra(&newest.0)?;
            Ok(LocalUpdate::UpToDate)
        }
        std::cmp::Ordering::Less => {
            let from: Vec<String> = enabled.iter().map(|(_, i)| i.version.clone()).collect();
            for (p, _) in &enabled {
                std::fs::remove_file(p).map_err(|e| io(e, p.display()))?;
            }
            // Drop manifest entries of the removed files, then record the new copy.
            let mut m = Manifest::load(manifest_path);
            let gone: Vec<String> = m.entries.iter().filter(|e| e.kind == ContentKind::Mod && !e.path(inst).exists()).map(|e| e.project_id.clone()).collect();
            for id in gone {
                m.remove(&id);
            }
            m.save(manifest_path)?;
            install_local(inst, manifest_path, bytes, file_name, title)?;
            Ok(LocalUpdate::Updated { from, to: new_info.version })
        }
    }
}

/// Mod ids a jar requires that are not installed, mapped to Modrinth projects (Fabric mod ids and
/// Modrinth slugs agree for the Fabric/Polyfrost libraries). Unknown ids are returned separately.
pub fn requests_for_jar_dependencies(api: &dyn ModrinthApi, jar: &ModInfo, installed: &[ModInfo]) -> (Vec<Request>, Vec<String>) {
    let mut all = installed.to_vec();
    all.push(jar.clone());
    let check = fabric::check(&all);
    let mut reqs = Vec::new();
    let mut unknown = Vec::new();
    for (id, by) in check.missing {
        if by != (if jar.name.is_empty() { jar.id.clone() } else { jar.name.clone() }) {
            continue;
        }
        match api.project(&id) {
            Ok(p) if p.project_type == "mod" => reqs.push(Request::project(&p.id)),
            _ => unknown.push(id),
        }
    }
    (reqs, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DependencyType;
    use crate::resolve::resolve;
    use crate::resolve::tests::{FixtureApi, dep};
    use std::sync::atomic::AtomicUsize;
    use vesper_core::meta::HttpGet;

    struct MemHttp(HashMap<String, Vec<u8>>, AtomicUsize);
    impl HttpGet for MemHttp {
        fn get(&self, url: &str) -> vesper_core::Result<Vec<u8>> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.0.get(url).cloned().ok_or(vesper_core::Error::Http { url: url.into(), message: "404".into(), status: Some(404) })
        }
    }
    impl Http for MemHttp {
        fn post_json(&self, url: &str, _b: &serde_json::Value) -> vesper_core::Result<Vec<u8>> {
            self.get(url)
        }
    }

    #[test]
    fn shipped_mod_is_updated_never_duplicated() {
        let (_d, i, mp) = inst();
        let v = |ver: &str| jar(&format!(r#"{{"id":"vesper","version":"{ver}"}}"#));
        let new = v("0.5.1");
        // Not installed: nothing is added.
        assert_eq!(update_local_mod(&i, &mp, &new, "vesper-1.21.11-0.5.1.jar", "Vesper", "vesper").unwrap(), LocalUpdate::NotPresent);
        assert!(std::fs::read_dir(i.mods()).unwrap().next().is_none());
        // Old managed copy + a hand-placed same-old copy: both replaced by one new jar.
        install_local(&i, &mp, &v("0.4.0"), "vesper-1.21.11-0.4.0.jar", "Vesper").unwrap();
        std::fs::write(i.mods().join("vesper-copy.jar"), v("0.4.0")).unwrap();
        std::fs::write(i.mods().join("other.jar"), jar(r#"{"id":"other","version":"1"}"#)).unwrap();
        let r = update_local_mod(&i, &mp, &new, "vesper-1.21.11-0.5.1.jar", "Vesper", "vesper").unwrap();
        assert_eq!(r, LocalUpdate::Updated { from: vec!["0.4.0".into(), "0.4.0".into()], to: "0.5.1".into() });
        let mut files: Vec<String> = std::fs::read_dir(i.mods()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        assert_eq!(files, vec!["other.jar", "vesper-1.21.11-0.5.1.jar"]);
        let m = Manifest::load(&mp);
        assert_eq!(m.entries.iter().filter(|e| e.source == Source::Vesper).count(), 1);
        assert_eq!(m.get("vesper:vesper").unwrap().version_number, "0.5.1");
        // Same version again: untouched.
        assert_eq!(update_local_mod(&i, &mp, &new, "vesper-1.21.11-0.5.1.jar", "Vesper", "vesper").unwrap(), LocalUpdate::UpToDate);
        // A newer hand-placed copy wins over an older launcher; the older duplicate goes.
        std::fs::write(i.mods().join("vesper-0.6.0.jar"), v("0.6.0")).unwrap();
        assert_eq!(update_local_mod(&i, &mp, &new, "vesper-1.21.11-0.5.1.jar", "Vesper", "vesper").unwrap(), LocalUpdate::NewerKept("0.6.0".into()));
        assert!(!i.mods().join("vesper-1.21.11-0.5.1.jar").exists());
        assert!(i.mods().join("vesper-0.6.0.jar").exists());
        // Turned off by the user: left alone.
        std::fs::rename(i.mods().join("vesper-0.6.0.jar"), i.mods().join("vesper-0.6.0.jar.disabled")).unwrap();
        assert_eq!(update_local_mod(&i, &mp, &new, "vesper-1.21.11-0.5.1.jar", "Vesper", "vesper").unwrap(), LocalUpdate::Disabled);
    }

    fn jar(json: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, json.as_bytes()).unwrap();
        z.finish().unwrap();
        buf
    }

    /// Synthetic API whose files are real jars served by MemHttp.
    fn world() -> (FixtureApi, MemHttp) {
        let mut api = FixtureApi::default();
        let mut files = HashMap::new();
        let mut add = |api: &mut FixtureApi, pid: &str, title: &str, vid: &str, json: &str, deps| {
            api.add_project(pid, &pid.to_lowercase(), title, "mod");
            let bytes = jar(json);
            let mut v = api.add_version(pid, vid, "1.0", "2026-01-01", deps);
            v.files[0].hashes.sha1 = vesper_core::sha1_hex(&bytes);
            v.files[0].hashes.sha512 = vesper_core::sha512_hex(&bytes);
            v.files[0].size = bytes.len() as u64;
            files.insert(v.files[0].url.clone(), bytes);
            api.versions.insert(pid.into(), vec![v]);
        };
        add(&mut api, "LIB", "Lib", "lib1", r#"{"id":"lib","version":"1.0"}"#, vec![]);
        add(&mut api, "APP", "App", "app1", r#"{"id":"app","version":"1.0","depends":{"lib":"*"}}"#, vec![dep(DependencyType::Required, Some("LIB"), None)]);
        add(&mut api, "BRK", "Breaker", "brk1", r#"{"id":"breaker","version":"1.0","breaks":{"app":"*"}}"#, vec![]);
        (api, MemHttp(files, AtomicUsize::new(0)))
    }

    fn inst() -> (tempfile::TempDir, InstanceDirs, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let i = InstanceDirs { root: d.path().join("i") };
        std::fs::create_dir_all(i.mods()).unwrap();
        let m = i.manifest_file();
        (d, i, m)
    }

    #[test]
    fn install_then_uninstall_with_orphans() {
        let (api, http) = world();
        let (_d, i, mp) = inst();
        let t = Target::fabric("1.21.11");
        let plan = resolve(&api, &t, &Manifest::load(&mp), &[Request::project("APP")], &HashSet::new()).unwrap();
        let r = execute(&http, &i, &mp, &plan, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(r.installed.len(), 2);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!(i.mods().join("APP-1.0.jar").is_file() && i.mods().join("LIB-1.0.jar").is_file());
        let m = Manifest::load(&mp);
        assert!(m.get("APP").unwrap().explicit && !m.get("LIB").unwrap().explicit);
        assert!(!i.root.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".staging")));

        // Disable/enable round trip.
        set_enabled(&i, &m, "APP", false).unwrap();
        assert!(i.mods().join("APP-1.0.jar.disabled").is_file());
        assert!(!m.get("APP").unwrap().enabled(&i));
        set_enabled(&i, &m, "APP", true).unwrap();

        let orphans = uninstall(&i, &mp, "APP").unwrap();
        assert_eq!(orphans.iter().map(|e| e.project_id.as_str()).collect::<Vec<_>>(), vec!["LIB"]);
        assert!(!i.mods().join("APP-1.0.jar").exists());
        remove_entries(&i, &mp, &["LIB".into()]).unwrap();
        assert!(Manifest::load(&mp).entries.is_empty());
    }

    #[test]
    fn jar_breaks_stops_install_and_leaves_instance_untouched() {
        let (api, http) = world();
        let (_d, i, mp) = inst();
        let t = Target::fabric("1.21.11");
        let plan = resolve(&api, &t, &Manifest::default(), &[Request::project("APP")], &HashSet::new()).unwrap();
        execute(&http, &i, &mp, &plan, &AtomicBool::new(false), &|_| {}).unwrap();
        let plan = resolve(&api, &t, &Manifest::load(&mp), &[Request::project("BRK")], &HashSet::new()).unwrap();
        assert!(plan.ok(), "Modrinth metadata does not know about the break");
        let e = execute(&http, &i, &mp, &plan, &AtomicBool::new(false), &|_| {}).unwrap_err();
        assert!(e.to_string().contains("does not work with"), "{e}");
        assert!(!i.mods().join("BRK-1.0.jar").exists());
        assert!(Manifest::load(&mp).get("BRK").is_none());
    }

    #[test]
    fn tampered_download_is_rejected() {
        let (api, mut http) = world();
        let (_d, i, mp) = inst();
        let url = api.versions["LIB"][0].files[0].url.clone();
        http.0.insert(url, b"not the jar".to_vec());
        let plan = resolve(&api, &Target::fabric("1.21.11"), &Manifest::default(), &[Request::project("LIB")], &HashSet::new()).unwrap();
        assert!(execute(&http, &i, &mp, &plan, &AtomicBool::new(false), &|_| {}).is_err());
        assert!(i.mods().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn manual_jars_are_detected_by_hash() {
        let (api, http) = world();
        let (_d, i, mp) = inst();
        // User dropped Lib's jar in by hand, plus an unknown jar.
        let lib_url = api.versions["LIB"][0].files[0].url.clone();
        std::fs::write(i.mods().join("lib-manual.jar"), &http.0[&lib_url]).unwrap();
        std::fs::write(i.mods().join("mystery.jar"), jar(r#"{"id":"mystery","version":"3.1","name":"Mystery"}"#)).unwrap();
        let m = sync_folder(&api, &i, &mp).unwrap();
        let lib = m.get("LIB").unwrap();
        assert_eq!((lib.file_name.as_str(), lib.explicit), ("lib-manual.jar", true));
        assert_eq!(m.get("file:mystery.jar").unwrap().title, "Mystery");
        // Lib is now satisfied for App.
        let plan = resolve(&api, &Target::fabric("1.21.11"), &m, &[Request::project("APP")], &HashSet::new()).unwrap();
        assert_eq!(plan.installs.len(), 1);
        // Deleting a file by hand drops its entry on the next sync.
        std::fs::remove_file(i.mods().join("mystery.jar")).unwrap();
        assert!(sync_folder(&api, &i, &mp).unwrap().get("file:mystery.jar").is_none());
    }

    #[test]
    fn updates_and_local_jar() {
        let mut api = FixtureApi::recorded();
        let old = api.versions["AANobbMI"].iter().find(|v| v.id == "rkdTcxoT").unwrap().clone();
        let mut m = Manifest::default();
        m.upsert(Entry {
            project_id: "AANobbMI".into(),
            version_id: old.id.clone(),
            title: "Sodium".into(),
            sha1: old.files[0].hashes.sha1.clone(),
            explicit: true,
            ..Default::default()
        });
        let ups = check_updates(&api, &m, &Target::fabric("1.21.11")).unwrap();
        assert_eq!(ups.len(), 1);
        assert_ne!(ups[0].to.id, "rkdTcxoT");
        assert_eq!(update_requests(&ups)[0].version_id.as_deref(), Some(ups[0].to.id.as_str()));
        api.versions.clear();
        assert!(check_updates(&api, &m, &Target::fabric("1.21.11")).unwrap().is_empty());

        let (_d, i, mp) = inst();
        let bytes = jar(r#"{"id":"vesper","version":"0.4.0","depends":{"fabric-api":"*","polycompose":">=3.1.5"}}"#);
        let e = install_local(&i, &mp, &bytes, "vesper-1.21.11-0.4.0.jar", "Vesper").unwrap();
        assert_eq!(e.version_number, "0.4.0");
        assert!(i.mods().join("vesper-1.21.11-0.4.0.jar").is_file());
        let e2 = install_local(&i, &mp, &bytes, "vesper-1.21.11-0.4.1.jar", "Vesper").unwrap();
        assert!(!i.mods().join("vesper-1.21.11-0.4.0.jar").exists(), "old copy replaced");
        assert_eq!(Manifest::load(&mp).entries.len(), 1);
        assert_eq!(e2.source, Source::Vesper);

        let api = FixtureApi::recorded();
        let info = fabric::parse_mod_json(br#"{"id":"vesper","version":"0.4.0","depends":{"fabric-api":"*","polycompose":">=3.1.5","nonexistent-lib":"*","minecraft":"1.21.11"}}"#).unwrap();
        let (reqs, unknown) = requests_for_jar_dependencies(&api, &info, &[]);
        let mut ids: Vec<_> = reqs.iter().map(|r| r.project_id.clone()).collect();
        ids.sort();
        assert_eq!(ids, vec!["P7dR8mSH", "eHe8QhtD"]);
        assert_eq!(unknown, vec!["nonexistent-lib"]);
    }
}
