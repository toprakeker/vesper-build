//! Makes a game version playable: version JSON (+ Fabric profile), client jar, libraries, asset
//! index + objects, log config, and a Java runtime. Everything is verified (sha1) and cached under
//! the Vesper meta dir, so a second launch only re-checks sizes/hashes and starts.
//!
//! Metadata that never changes (a version JSON with a known sha1, a pinned Fabric profile) is read
//! from the cache first; lists that change (version manifest, loader list) come from the network with
//! the cache as an offline fallback.

use crate::download::{self, Hash, Job, Progress};
use crate::http::Http;
use crate::java::{JavaLookup, JavaRuntimeIndex, JAVA_RUNTIME_ALL_URL};
use crate::paths::VesperDirs;
use crate::platform::Platform;
use crate::version::{
    FabricLoaderEntry, VERSION_MANIFEST_URL, VersionJson, VersionManifest, fabric_loaders_url, fabric_profile_url,
    latest_stable_loader,
};
use crate::{Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const ASSETS_BASE: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loader {
    Vanilla,
    /// `None` = latest stable loader for the game version.
    Fabric { version: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Metadata,
    Game,
    Assets,
    Java,
}

/// Progress callback: step, fraction of that step (0..1), done/total files.
pub type OnProgress<'a> = &'a (dyn Fn(Step, Progress) + Sync);

#[derive(Debug)]
pub struct Prepared {
    pub version: VersionJson,
    pub loader_version: Option<String>,
    pub java: PathBuf,
}

pub struct Installer<'a> {
    pub http: &'a dyn Http,
    pub dirs: &'a VesperDirs,
    pub platform: Platform,
    pub concurrency: usize,
    pub cancel: &'a AtomicBool,
}

fn read_json<T: for<'de> Deserialize<'de>>(bytes: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|source| Error::Json { what: what.to_owned(), source })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| Error::io(p.display(), e))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| Error::io(tmp.display(), e))?;
    download::replace_file(&tmp, path)
}

impl<'a> Installer<'a> {
    /// Network first, cache as fallback (for lists that change).
    fn fresh_or_cached(&self, url: &str, cache: &Path) -> Result<Vec<u8>> {
        match self.http.get(url) {
            Ok(b) => {
                let _ = write_atomic(cache, &b);
                Ok(b)
            }
            Err(e) => std::fs::read(cache).map_err(|_| e),
        }
    }

    /// Cache first when the cached copy matches `sha1` (or exists, for unhashed immutable files).
    fn immutable(&self, url: &str, cache: &Path, sha1: Option<&str>) -> Result<Vec<u8>> {
        if let Ok(b) = std::fs::read(cache) {
            if sha1.is_none_or(|h| crate::sha1_hex(&b).eq_ignore_ascii_case(h)) {
                return Ok(b);
            }
        }
        let b = self.http.get(url)?;
        if let Some(h) = sha1 {
            let actual = crate::sha1_hex(&b);
            if !actual.eq_ignore_ascii_case(h) {
                return Err(Error::Sha1Mismatch { what: url.to_owned(), expected: h.to_owned(), actual });
            }
        }
        write_atomic(cache, &b)?;
        Ok(b)
    }

    pub fn version_manifest(&self) -> Result<VersionManifest> {
        let b = self.fresh_or_cached(VERSION_MANIFEST_URL, &self.dirs.meta().join("version_manifest_v2.json"))?;
        read_json(&b, "version manifest")
    }

    pub fn vanilla(&self, game: &str) -> Result<VersionJson> {
        let cache = self.dirs.versions().join(game).join(format!("{game}.json"));
        // Offline start: a cached version JSON is trusted when the manifest cannot be fetched.
        let manifest = match self.version_manifest() {
            Ok(m) => m,
            Err(e) => {
                return std::fs::read(&cache).map_err(|_| e).and_then(|b| read_json(&b, game));
            }
        };
        let entry = manifest
            .find(game)
            .ok_or_else(|| Error::NotFound(format!("Minecraft {game} in the version manifest")))?;
        let b = self.immutable(&entry.url, &cache, Some(&entry.sha1))?;
        read_json(&b, game)
    }

    pub fn fabric_loaders(&self, game: &str) -> Result<Vec<FabricLoaderEntry>> {
        let b = self.fresh_or_cached(&fabric_loaders_url(game), &self.dirs.meta().join(format!("fabric-loaders-{game}.json")))?;
        read_json(&b, "Fabric loader list")
    }

    pub fn latest_fabric_loader(&self, game: &str) -> Result<String> {
        let loaders = self.fabric_loaders(game)?;
        latest_stable_loader(&loaders)
            .map(str::to_owned)
            .ok_or_else(|| Error::NotFound(format!("a stable Fabric loader for {game}")))
    }

    /// Vanilla JSON with the loader merged on top; returns the loader version actually used.
    pub fn resolve(&self, game: &str, loader: &Loader) -> Result<(VersionJson, Option<String>)> {
        let vanilla = self.vanilla(game)?;
        match loader {
            Loader::Vanilla => Ok((vanilla, None)),
            Loader::Fabric { version } => {
                let lv = match version {
                    Some(v) => v.clone(),
                    None => self.latest_fabric_loader(game)?,
                };
                let id = format!("fabric-loader-{lv}-{game}");
                let cache = self.dirs.versions().join(&id).join(format!("{id}.json"));
                let b = self.immutable(&fabric_profile_url(game, &lv), &cache, None)?;
                let profile: VersionJson = read_json(&b, "Fabric profile")?;
                Ok((vanilla.merge_child(profile)?, Some(lv)))
            }
        }
    }

    /// Jobs for the client jar, libraries and log config.
    pub fn game_jobs(&self, v: &VersionJson) -> Result<Vec<Job>> {
        let mut jobs = Vec::new();
        let downloads = v.downloads.as_ref().ok_or_else(|| Error::NotFound(format!("client jar of {}", v.id)))?;
        let jar_id = client_jar_id(v);
        let c = &downloads.client;
        jobs.push(Job::new(
            c.url.clone(),
            self.dirs.versions().join(&jar_id).join(format!("{jar_id}.jar")),
            c.sha1.clone().map(Hash::Sha1).unwrap_or(Hash::None),
            c.size,
        ));
        for lib in v.library_files(&self.platform) {
            let dest = lib.local_path(&self.dirs.libraries());
            // Fabric's profile omits sha1 for intermediary + loader; Maven serves it next to the jar.
            let hash = match &lib.sha1 {
                Some(h) => Hash::Sha1(h.clone()),
                None if !dest.is_file() => self
                    .http
                    .get(&format!("{}.sha1", lib.url))
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|s| s.split_whitespace().next().unwrap_or("").to_owned())
                    .filter(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit()))
                    .map(Hash::Sha1)
                    .unwrap_or(Hash::None),
                None => Hash::None,
            };
            jobs.push(Job::new(lib.url.clone(), dest, hash, lib.size));
        }
        if let Some(log) = v.logging.as_ref().and_then(|l| l.client.as_ref()) {
            jobs.push(Job::new(
                log.file.url.clone(),
                self.dirs.assets().join("log_configs").join(&log.file.id),
                Hash::Sha1(log.file.sha1.clone()),
                None,
            ));
        }
        Ok(jobs)
    }

    pub fn asset_jobs(&self, v: &VersionJson) -> Result<Vec<Job>> {
        let idx = v.asset_index.as_ref().ok_or_else(|| Error::NotFound(format!("asset index of {}", v.id)))?;
        let cache = self.dirs.assets().join("indexes").join(format!("{}.json", idx.id));
        let b = self.immutable(&idx.url, &cache, Some(&idx.sha1))?;
        let index: AssetIndex = read_json(&b, "asset index")?;
        Ok(index
            .objects
            .values()
            .map(|o| {
                let prefix = &o.hash[..2.min(o.hash.len())];
                let mut j = Job::new(
                    format!("{ASSETS_BASE}/{prefix}/{}", o.hash),
                    self.dirs.assets().join("objects").join(prefix).join(&o.hash),
                    Hash::Sha1(o.hash.clone()),
                    Some(o.size),
                );
                j.trust_size = true;
                j
            })
            .collect())
    }

    fn run_jobs(&self, step: Step, jobs: Vec<Job>, on: OnProgress) -> Result<()> {
        download::run(self.http, jobs, self.concurrency, self.cancel, &|p| on(step, p))
    }

    /// Java for this version: the override if given (must exist), else Mojang's runtime, else Adoptium.
    pub fn ensure_java(&self, v: &VersionJson, java_override: Option<&Path>, on: OnProgress) -> Result<PathBuf> {
        if let Some(p) = java_override {
            if p.is_file() {
                return Ok(p.to_path_buf());
            }
            return Err(Error::NotFound(format!("Java at {}", p.display())));
        }
        let (component, major) = v
            .java_version
            .as_ref()
            .map(|j| (j.component.clone(), j.major_version))
            .unwrap_or(("java-runtime-delta".into(), 21));
        let all = self.fresh_or_cached(JAVA_RUNTIME_ALL_URL, &self.dirs.java().join("all.json"));
        let lookup_owned;
        let lookup = match &all {
            Ok(b) => {
                lookup_owned = read_json::<JavaRuntimeIndex>(b, "Java runtime index")?;
                lookup_owned.lookup(&self.platform, &component, major)
            }
            Err(_) => JavaLookup::Adoptium { major },
        };
        match lookup {
            JavaLookup::Mojang(build) => self.mojang_runtime(&component, &build.manifest.url, &build.manifest.sha1, on),
            JavaLookup::Adoptium { major } => self.adoptium_runtime(major, on),
        }
    }

    fn mojang_runtime(&self, component: &str, url: &str, sha1: &str, on: OnProgress) -> Result<PathBuf> {
        let root = self.dirs.java().join(component);
        let marker = root.join(".vesper-runtime");
        if std::fs::read_to_string(&marker).ok().as_deref() == Some(sha1) {
            if let Some(bin) = find_java_binary(&root, &self.platform) {
                return Ok(bin);
            }
        }
        let b = self.immutable(url, &self.dirs.java().join(format!("{component}.manifest.json")), Some(sha1))?;
        let manifest: RuntimeFiles = read_json(&b, "Java runtime manifest")?;
        let mut jobs = Vec::new();
        let mut links = Vec::new();
        for (rel, f) in &manifest.files {
            let dest = crate::http::safe_join(&root, rel).ok_or_else(|| Error::Other(format!("bad runtime path {rel}")))?;
            match f.kind.as_str() {
                "directory" => {
                    std::fs::create_dir_all(&dest).map_err(|e| Error::io(dest.display(), e))?;
                }
                "file" => {
                    if let Some(raw) = f.downloads.as_ref().and_then(|d| d.raw.as_ref()) {
                        let mut j = Job::new(raw.url.clone(), dest, Hash::Sha1(raw.sha1.clone()), Some(raw.size));
                        j.executable = f.executable;
                        jobs.push(j);
                    }
                }
                "link" => {
                    if let Some(t) = &f.target {
                        links.push((dest, t.clone()));
                    }
                }
                _ => {}
            }
        }
        self.run_jobs(Step::Java, jobs, on)?;
        #[cfg(unix)]
        for (dest, target) in links {
            let _ = std::fs::remove_file(&dest);
            let _ = std::os::unix::fs::symlink(target, dest);
        }
        #[cfg(not(unix))]
        drop(links);
        let bin = find_java_binary(&root, &self.platform)
            .ok_or_else(|| Error::NotFound(format!("java binary in {}", root.display())))?;
        write_atomic(&marker, sha1.as_bytes())?;
        Ok(bin)
    }

    fn adoptium_runtime(&self, major: u32, on: OnProgress) -> Result<PathBuf> {
        let root = self.dirs.java().join(format!("adoptium-{major}"));
        if let Some(bin) = find_java_binary(&root, &self.platform) {
            return Ok(bin);
        }
        let url = crate::java::adoptium_url(&self.platform, major);
        let archive = self.dirs.java().join(format!("adoptium-{major}.download"));
        let job = Job::new(url, archive.clone(), Hash::None, None);
        self.run_jobs(Step::Java, vec![job], on)?;
        let bytes = std::fs::read(&archive).map_err(|e| Error::io(archive.display(), e))?;
        let _ = std::fs::remove_dir_all(&root);
        extract_archive(&bytes, &root, 1)?;
        let _ = std::fs::remove_file(&archive);
        find_java_binary(&root, &self.platform).ok_or_else(|| Error::NotFound(format!("java binary in {}", root.display())))
    }

    /// Everything needed to launch `game` with `loader`.
    pub fn prepare(&self, game: &str, loader: &Loader, java_override: Option<&Path>, on: OnProgress) -> Result<Prepared> {
        on(Step::Metadata, Progress::default());
        let (version, loader_version) = self.resolve(game, loader)?;
        let jobs = self.game_jobs(&version)?;
        self.run_jobs(Step::Game, jobs, on)?;
        let assets = self.asset_jobs(&version)?;
        self.run_jobs(Step::Assets, assets, on)?;
        let java = self.ensure_java(&version, java_override, on)?;
        Ok(Prepared { version, loader_version, java })
    }
}

/// The vanilla id whose jar is the client (`fabric-loader-x-1.21.11` -> `1.21.11`).
pub fn client_jar_id(v: &VersionJson) -> String {
    if v.id.starts_with("fabric-loader-") {
        if let Some((_, game)) = v.id.rsplit_once('-') {
            return game.to_owned();
        }
    }
    v.id.clone()
}

#[derive(Debug, Deserialize)]
struct AssetIndex {
    objects: BTreeMap<String, AssetObject>,
}

#[derive(Debug, Deserialize)]
struct AssetObject {
    hash: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct RuntimeFiles {
    files: BTreeMap<String, RuntimeFile>,
}

#[derive(Debug, Deserialize)]
struct RuntimeFile {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    executable: bool,
    downloads: Option<RuntimeDownloads>,
    target: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RuntimeDownloads {
    raw: Option<RuntimeRaw>,
}

#[derive(Debug, Deserialize)]
struct RuntimeRaw {
    sha1: String,
    size: u64,
    url: String,
}

/// `bin/javaw.exe` (Windows), `jre.bundle/Contents/Home/bin/java` or `Contents/Home/bin/java` (macOS),
/// `bin/java` elsewhere.
pub fn find_java_binary(root: &Path, platform: &Platform) -> Option<PathBuf> {
    let name = platform.java_binary();
    let candidates = [
        root.join("bin").join(name),
        root.join("jre.bundle/Contents/Home/bin").join(name),
        root.join("Contents/Home/bin").join(name),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

/// Extracts a zip or tar.gz, dropping the first `strip` path components.
pub fn extract_archive(bytes: &[u8], dest: &Path, strip: usize) -> Result<()> {
    std::fs::create_dir_all(dest).map_err(|e| Error::io(dest.display(), e))?;
    let rel_of = |name: &str| -> Option<String> {
        let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        if parts.len() <= strip { None } else { Some(parts[strip..].join("/")) }
    };
    if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| Error::Other(e.to_string()))?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| Error::Other(e.to_string()))?;
            let Some(rel) = rel_of(f.name()) else { continue };
            let out = crate::http::safe_join(dest, &rel).ok_or_else(|| Error::Other(format!("bad path {rel}")))?;
            if f.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| Error::io(out.display(), e))?;
                continue;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| Error::io(p.display(), e))?;
            }
            let mut w = std::fs::File::create(&out).map_err(|e| Error::io(out.display(), e))?;
            std::io::copy(&mut f, &mut w).map_err(|e| Error::io(out.display(), e))?;
            #[cfg(unix)]
            if let Some(mode) = f.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
            }
        }
        Ok(())
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        let gz = flate2::read::GzDecoder::new(bytes);
        let mut tar = tar::Archive::new(gz);
        for entry in tar.entries().map_err(|e| Error::Other(e.to_string()))? {
            let mut entry = entry.map_err(|e| Error::Other(e.to_string()))?;
            let path = entry.path().map_err(|e| Error::Other(e.to_string()))?.to_string_lossy().into_owned();
            let Some(rel) = rel_of(&path) else { continue };
            let out = crate::http::safe_join(dest, &rel).ok_or_else(|| Error::Other(format!("bad path {rel}")))?;
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| Error::io(p.display(), e))?;
            }
            entry.unpack(&out).map_err(|e| Error::io(out.display(), e))?;
        }
        Ok(())
    } else {
        Err(Error::Other("unknown archive format".into()))
    }
}

/// Installed Java runtimes (for the settings page).
#[derive(Debug, Clone)]
pub struct RuntimeInfo {
    pub name: String,
    pub path: PathBuf,
    pub binary: Option<PathBuf>,
    pub size_bytes: u64,
}

pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub fn list_runtimes(dirs: &VesperDirs, platform: &Platform) -> Vec<RuntimeInfo> {
    let Ok(rd) = std::fs::read_dir(dirs.java()) else { return Vec::new() };
    let mut out: Vec<RuntimeInfo> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| {
            let path = e.path();
            RuntimeInfo {
                name: e.file_name().to_string_lossy().into_owned(),
                binary: find_java_binary(&path, platform),
                size_bytes: dir_size(&path),
                path,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn remove_runtime(dirs: &VesperDirs, name: &str) -> Result<()> {
    let p = dirs.java().join(crate::paths::sanitize(name));
    if p.starts_with(dirs.java()) && p != dirs.java() {
        std::fs::remove_dir_all(&p).map_err(|e| Error::io(p.display(), e))?;
    }
    Ok(())
}

/// Human-readable step name key (the UI translates it).
pub fn step_key(step: Step) -> &'static str {
    match step {
        Step::Metadata => "metadata",
        Step::Game => "game",
        Step::Assets => "assets",
        Step::Java => "java",
    }
}

/// Weight of each step in the overall Play progress bar.
pub fn overall_fraction(step: Step, p: &Progress) -> f32 {
    let (start, span) = match step {
        Step::Metadata => (0.0, 0.04),
        Step::Game => (0.04, 0.26),
        Step::Assets => (0.30, 0.45),
        Step::Java => (0.75, 0.25),
    };
    start + span * p.fraction()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::tests::MemHttp;
    use crate::platform::{Arch, Os};
    use std::collections::HashMap;
    use std::sync::atomic::AtomicUsize;

    fn fixtures() -> MemHttp {
        let mut files: HashMap<String, Vec<u8>> = HashMap::new();
        let manifest = include_bytes!("../tests/fixtures/version_manifest_v2.json").to_vec();
        let m: VersionManifest = serde_json::from_slice(&manifest).unwrap();
        files.insert(VERSION_MANIFEST_URL.into(), manifest);
        files.insert(m.find("1.21.11").unwrap().url.clone(), include_bytes!("../tests/fixtures/1.21.11.json").to_vec());
        let loaders = include_bytes!("../tests/fixtures/fabric_loaders_1.21.11.json").to_vec();
        let l: Vec<FabricLoaderEntry> = serde_json::from_slice(&loaders).unwrap();
        let lv = latest_stable_loader(&l).unwrap().to_owned();
        files.insert(fabric_loaders_url("1.21.11"), loaders);
        files.insert(fabric_profile_url("1.21.11", &lv), include_bytes!("../tests/fixtures/fabric_profile_1.21.11.json").to_vec());
        MemHttp { files, hits: AtomicUsize::new(0) }
    }

    #[test]
    fn resolves_fabric_and_lists_jobs_per_os() {
        let http = fixtures();
        let dir = tempfile::tempdir().unwrap();
        let dirs = VesperDirs::at(dir.path());
        let cancel = AtomicBool::new(false);
        for platform in [
            Platform { os: Os::Windows, arch: Arch::X86_64 },
            Platform { os: Os::Linux, arch: Arch::X86_64 },
            Platform { os: Os::MacOs, arch: Arch::Aarch64 },
        ] {
            let inst = Installer { http: &http, dirs: &dirs, platform, concurrency: 4, cancel: &cancel };
            let (v, lv) = inst.resolve("1.21.11", &Loader::Fabric { version: None }).unwrap();
            assert!(lv.is_some());
            assert!(v.id.starts_with("fabric-loader-"));
            let jobs = inst.game_jobs(&v).unwrap();
            assert!(jobs[0].dest.ends_with("versions/1.21.11/1.21.11.jar"));
            assert!(jobs.iter().filter(|j| !j.url.contains("maven.fabricmc.net")).all(|j| j.hash != Hash::None), "every Mojang file has a sha1");
            assert!(jobs.iter().any(|j| j.dest.to_string_lossy().contains("fabric-loader")));
            assert!(jobs.iter().any(|j| j.dest.to_string_lossy().contains("log_configs")));
        }
        // Cached now: works with the network gone.
        let offline = MemHttp { files: HashMap::new(), hits: AtomicUsize::new(0) };
        let inst = Installer { http: &offline, dirs: &dirs, platform: Platform::current(), concurrency: 1, cancel: &cancel };
        let lv = inst.latest_fabric_loader("1.21.11").unwrap();
        let (v, _) = inst.resolve("1.21.11", &Loader::Fabric { version: Some(lv) }).unwrap();
        assert_eq!(v.main_class, "net.fabricmc.loader.impl.launch.knot.KnotClient");
    }

    #[test]
    fn extracts_zip_with_strip() {
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let o: zip::write::SimpleFileOptions = Default::default();
            z.start_file("jdk-21/bin/java", o).unwrap();
            std::io::Write::write_all(&mut z, b"#!").unwrap();
            z.start_file("x/../../evil", o).unwrap();
            z.finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let r = extract_archive(&buf, dir.path(), 1);
        assert!(r.is_err(), "zip-slip entry must be refused");
        assert!(dir.path().join("bin/java").is_file());
        let p = Platform { os: Os::Linux, arch: Arch::X86_64 };
        assert_eq!(find_java_binary(dir.path(), &p), Some(dir.path().join("bin/java")));
    }

    #[test]
    fn progress_weights_cover_the_bar() {
        let full = Progress { done_files: 1, total_files: 1, done_bytes: 1, total_bytes: 1 };
        assert!((overall_fraction(Step::Java, &full) - 1.0).abs() < 1e-6);
        assert!(overall_fraction(Step::Metadata, &Progress::default()) <= 0.04);
    }
}
