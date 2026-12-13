//! Modrinth modpacks (`.mrpack`): export an instance, import a pack into a new instance.
//! Format: <https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack>

use crate::manifest::{Manifest, Source};
use crate::{ModsError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use vesper_core::download::{self, Hash, Job, Progress};
use vesper_core::http::{Http, safe_join};
use vesper_core::paths::InstanceDirs;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub files: Vec<PackFile>,
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub path: String,
    pub hashes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

/// Hosts the format allows downloads from.
const ALLOWED_HOSTS: &[&str] = &["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

fn host_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', ':']).next().unwrap_or("");
    ALLOWED_HOSTS.contains(&host)
}

/// Folders/files copied as overrides when present.
pub const DEFAULT_OVERRIDES: &[&str] = &["config", "options.txt", "servers.dat", "resourcepacks", "shaderpacks", "mods"];

fn zerr(e: impl std::fmt::Display) -> ModsError {
    ModsError::Other(format!("modpack: {e}"))
}

pub fn export(
    inst: &InstanceDirs,
    name: &str,
    version: &str,
    game_version: &str,
    loader_version: Option<&str>,
    out: &Path,
) -> Result<PackIndex> {
    let manifest = Manifest::load(&inst.manifest_file());
    let mut files = Vec::new();
    let mut listed = std::collections::HashSet::new();
    for e in &manifest.entries {
        if e.source != Source::Modrinth || e.url.is_empty() || !e.enabled(inst) {
            continue;
        }
        let path = format!("{}/{}", e.kind.folder(), e.file_name);
        listed.insert(path.clone());
        files.push(PackFile {
            path,
            hashes: BTreeMap::from([("sha1".into(), e.sha1.clone()), ("sha512".into(), e.sha512.clone())]),
            env: Some(BTreeMap::from([("client".into(), "required".into()), ("server".into(), "unsupported".into())])),
            downloads: vec![e.url.clone()],
            file_size: e.size,
        });
    }
    let mut deps = BTreeMap::from([("minecraft".to_string(), game_version.to_string())]);
    if let Some(l) = loader_version {
        deps.insert("fabric-loader".into(), l.into());
    }
    let index = PackIndex {
        format_version: 1,
        game: "minecraft".into(),
        version_id: version.into(),
        name: name.into(),
        summary: Some("Exported from Vesper".into()),
        files,
        dependencies: deps,
    };

    let f = std::fs::File::create(out).map_err(zerr)?;
    let mut z = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("modrinth.index.json", opts).map_err(zerr)?;
    z.write_all(&serde_json::to_vec_pretty(&index).map_err(zerr)?).map_err(zerr)?;
    let game = inst.game();
    for top in DEFAULT_OVERRIDES {
        let p = game.join(top);
        if p.is_file() {
            add_file(&mut z, &p, &format!("overrides/{top}"), opts)?;
        } else if p.is_dir() {
            add_dir(&mut z, &game, &p, opts, &listed)?;
        }
    }
    z.finish().map_err(zerr)?;
    Ok(index)
}

fn add_file<W: Write + std::io::Seek>(z: &mut zip::ZipWriter<W>, p: &Path, name: &str, opts: zip::write::SimpleFileOptions) -> Result<()> {
    z.start_file(name, opts).map_err(zerr)?;
    let mut f = std::fs::File::open(p).map_err(zerr)?;
    std::io::copy(&mut f, z).map_err(zerr)?;
    Ok(())
}

fn add_dir<W: Write + std::io::Seek>(
    z: &mut zip::ZipWriter<W>,
    game: &Path,
    dir: &Path,
    opts: zip::write::SimpleFileOptions,
    skip: &std::collections::HashSet<String>,
) -> Result<()> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in rd.flatten() {
        let p = e.path();
        let rel = p.strip_prefix(game).unwrap_or(&p).to_string_lossy().replace('\\', "/");
        if p.is_dir() {
            add_dir(z, game, &p, opts, skip)?;
        } else if p.is_file() && !skip.contains(&rel) && !rel.ends_with(".disabled") {
            add_file(z, &p, &format!("overrides/{rel}"), opts)?;
        }
    }
    Ok(())
}

pub fn read_index(pack: &Path) -> Result<PackIndex> {
    let f = std::fs::File::open(pack).map_err(zerr)?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(zerr)?;
    let mut s = String::new();
    z.by_name("modrinth.index.json").map_err(zerr)?.read_to_string(&mut s).map_err(zerr)?;
    let idx: PackIndex = serde_json::from_str(&s).map_err(zerr)?;
    if idx.game != "minecraft" {
        return Err(zerr(format!("unsupported game {}", idx.game)));
    }
    Ok(idx)
}

/// Downloads the pack's files (hash-checked, allowed hosts only) and extracts overrides into the
/// instance's game dir. The caller creates the instance from the index's dependencies first.
pub fn import(
    http: &dyn Http,
    pack: &Path,
    inst: &InstanceDirs,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<PackIndex> {
    let idx = read_index(pack)?;
    let game = inst.game();
    let mut jobs = Vec::new();
    for f in &idx.files {
        if f.env.as_ref().and_then(|e| e.get("client")).is_some_and(|c| c == "unsupported") {
            continue;
        }
        let dest = safe_join(&game, &f.path).ok_or_else(|| zerr(format!("unsafe path {}", f.path)))?;
        let url = f.downloads.iter().find(|u| host_allowed(u)).ok_or_else(|| zerr(format!("no allowed download for {}", f.path)))?;
        let hash = f
            .hashes
            .get("sha512")
            .map(|h| Hash::Sha512(h.clone()))
            .or_else(|| f.hashes.get("sha1").map(|h| Hash::Sha1(h.clone())))
            .ok_or_else(|| zerr(format!("no hash for {}", f.path)))?;
        jobs.push(Job::new(url.clone(), dest, hash, Some(f.file_size)));
    }
    download::run(http, jobs, crate::apply::MODRINTH_CONCURRENCY, cancel, progress)?;

    let file = std::fs::File::open(pack).map_err(zerr)?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(zerr)?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(zerr)?;
        let name = entry.name().to_owned();
        let rel = name.strip_prefix("overrides/").or_else(|| name.strip_prefix("client-overrides/"));
        let Some(rel) = rel else { continue };
        if rel.is_empty() || entry.is_dir() {
            continue;
        }
        let out = safe_join(&game, rel).ok_or_else(|| zerr(format!("unsafe path {rel}")))?;
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(zerr)?;
        }
        let mut w = std::fs::File::create(&out).map_err(zerr)?;
        std::io::copy(&mut entry, &mut w).map_err(zerr)?;
    }
    Ok(idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ContentKind;
    use crate::manifest::Entry;
    use std::collections::HashMap;
    use vesper_core::meta::HttpGet;

    struct MemHttp(HashMap<String, Vec<u8>>);
    impl HttpGet for MemHttp {
        fn get(&self, url: &str) -> vesper_core::Result<Vec<u8>> {
            self.0.get(url).cloned().ok_or(vesper_core::Error::Http { url: url.into(), message: "404".into(), status: Some(404) })
        }
    }
    impl Http for MemHttp {
        fn post_json(&self, url: &str, _: &serde_json::Value) -> vesper_core::Result<Vec<u8>> {
            self.get(url)
        }
    }

    #[test]
    fn export_import_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let src = InstanceDirs { root: d.path().join("src") };
        std::fs::create_dir_all(src.mods()).unwrap();
        std::fs::create_dir_all(src.game().join("config")).unwrap();
        std::fs::write(src.game().join("config/sodium.json"), b"{}").unwrap();
        std::fs::write(src.game().join("options.txt"), b"fov:90").unwrap();
        let jar = b"modrinth jar".to_vec();
        std::fs::write(src.mods().join("sodium.jar"), &jar).unwrap();
        std::fs::write(src.mods().join("own.jar"), b"manual").unwrap();
        let url = "https://cdn.modrinth.com/data/AANobbMI/versions/x/sodium.jar".to_string();
        let mut m = Manifest::default();
        m.upsert(Entry {
            project_id: "AANobbMI".into(),
            kind: ContentKind::Mod,
            file_name: "sodium.jar".into(),
            sha1: vesper_core::sha1_hex(&jar),
            sha512: vesper_core::sha512_hex(&jar),
            url: url.clone(),
            size: jar.len() as u64,
            explicit: true,
            ..Default::default()
        });
        m.save(&src.manifest_file()).unwrap();

        let pack = d.path().join("p.mrpack");
        let idx = export(&src, "Vesper", "1.0.0", "1.21.11", Some("0.19.5"), &pack).unwrap();
        assert_eq!(idx.files.len(), 1);
        assert_eq!(idx.dependencies["fabric-loader"], "0.19.5");

        let dst = InstanceDirs { root: d.path().join("dst") };
        let http = MemHttp(HashMap::from([(url, jar.clone())]));
        let back = import(&http, &pack, &dst, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(back, read_index(&pack).unwrap());
        assert_eq!(std::fs::read(dst.mods().join("sodium.jar")).unwrap(), jar);
        assert_eq!(std::fs::read(dst.mods().join("own.jar")).unwrap(), b"manual", "manual jar rides along as an override");
        assert_eq!(std::fs::read(dst.game().join("options.txt")).unwrap(), b"fov:90");
        assert!(dst.game().join("config/sodium.json").is_file());
    }

    #[test]
    fn hosts_are_checked() {
        assert!(host_allowed("https://cdn.modrinth.com/data/x"));
        assert!(!host_allowed("http://cdn.modrinth.com/data/x"));
        assert!(!host_allowed("https://evil.example/cdn.modrinth.com"));
    }
}
