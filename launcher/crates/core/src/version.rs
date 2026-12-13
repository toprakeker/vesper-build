//! Mojang version manifest, version JSON, and the Fabric loader profile merged on top.

use crate::platform::Platform;
use crate::rules::{self, Features, Rule};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

// ---------------------------------------------------------------- manifest

#[derive(Debug, Clone, Deserialize)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
}

impl VersionManifest {
    pub fn find(&self, id: &str) -> Option<&ManifestEntry> {
        self.versions.iter().find(|v| v.id == id)
    }
}

// ---------------------------------------------------------------- version JSON

#[derive(Debug, Clone, Deserialize)]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    #[serde(default)]
    pub arguments: Arguments,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(rename = "assetIndex")]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(default)]
    pub assets: Option<String>,
    pub downloads: Option<VersionDownloads>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaVersion>,
    pub logging: Option<Logging>,
    #[serde(rename = "inheritsFrom")]
    pub inherits_from: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Conditional { rules: Vec<Rule>, value: OneOrMany },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl Argument {
    /// The argument strings that apply on this platform with these features.
    pub fn resolve(&self, platform: &Platform, features: &Features) -> Vec<String> {
        match self {
            Argument::Plain(s) => vec![s.clone()],
            Argument::Conditional { rules: r, value } => {
                if !rules::allowed(Some(r), platform, features) {
                    return Vec::new();
                }
                match value {
                    OneOrMany::One(s) => vec![s.clone()],
                    OneOrMany::Many(v) => v.clone(),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Library {
    /// Maven coordinate `group:artifact:version[:classifier]`.
    pub name: String,
    pub downloads: Option<LibraryDownloads>,
    /// Maven repository base (Fabric style libraries).
    pub url: Option<String>,
    pub rules: Option<Vec<Rule>>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    /// Pre-1.19 style natives map. Not supported (Vesper only targets modern versions).
    pub natives: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LibraryDownloads {
    pub artifact: Option<Artifact>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Artifact {
    pub path: Option<String>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionDownloads {
    pub client: Artifact,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JavaVersion {
    pub component: String,
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Logging {
    pub client: Option<LoggingClient>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoggingClient {
    pub argument: String,
    pub file: LoggingFile,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoggingFile {
    pub id: String,
    pub sha1: String,
    pub url: String,
}

/// A resolved library file: where it goes and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryFile {
    /// Relative to the libraries dir, `/`-separated.
    pub path: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

impl LibraryFile {
    pub fn local_path(&self, libraries_dir: &Path) -> PathBuf {
        self.path.split('/').fold(libraries_dir.to_path_buf(), |p, seg| p.join(seg))
    }
}

/// `group:artifact:version[:classifier][@ext]` -> `group/path/artifact/version/artifact-version[-classifier].ext`
pub fn maven_path(coord: &str) -> Option<String> {
    let (coord, ext) = match coord.split_once('@') {
        Some((c, e)) => (c, e),
        None => (coord, "jar"),
    };
    let mut parts = coord.split(':');
    let group = parts.next()?;
    let artifact = parts.next()?;
    let version = parts.next()?;
    let classifier = parts.next();
    if group.is_empty() || artifact.is_empty() || version.is_empty() {
        return None;
    }
    let file = match classifier {
        Some(c) => format!("{artifact}-{version}-{c}.{ext}"),
        None => format!("{artifact}-{version}.{ext}"),
    };
    Some(format!("{}/{artifact}/{version}/{file}", group.replace('.', "/")))
}

/// `group:artifact[:classifier]` without the version: two libraries with the same key conflict.
fn library_key(coord: &str) -> String {
    let parts: Vec<&str> = coord.split('@').next().unwrap_or(coord).split(':').collect();
    match parts.as_slice() {
        [g, a, _v, c, ..] => format!("{g}:{a}:{c}"),
        [g, a, ..] => format!("{g}:{a}"),
        _ => coord.to_owned(),
    }
}

impl Library {
    pub fn applies(&self, platform: &Platform) -> bool {
        self.natives.is_none() && rules::allowed(self.rules.as_deref(), platform, &Features::default())
    }

    pub fn file(&self) -> Option<LibraryFile> {
        if let Some(a) = self.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
            let path = a.path.clone().or_else(|| maven_path(&self.name))?;
            return Some(LibraryFile { path, url: a.url.clone(), sha1: a.sha1.clone(), size: a.size });
        }
        let path = maven_path(&self.name)?;
        let base = self.url.as_deref().unwrap_or("https://libraries.minecraft.net/");
        let base = base.trim_end_matches('/');
        Some(LibraryFile {
            url: format!("{base}/{path}"),
            path,
            sha1: self.sha1.clone(),
            size: self.size,
        })
    }
}

impl VersionJson {
    /// Library files to download and put on the classpath, in classpath order.
    pub fn library_files(&self, platform: &Platform) -> Vec<LibraryFile> {
        self.libraries
            .iter()
            .filter(|l| l.applies(platform))
            .filter_map(Library::file)
            .collect()
    }

    /// Put a loader profile (Fabric) on top of its parent version.
    ///
    /// The child's libraries come first and win on `group:artifact[:classifier]` conflicts;
    /// its main class replaces the parent's; its arguments are appended.
    pub fn merge_child(mut self, child: VersionJson) -> crate::Result<VersionJson> {
        if let Some(parent) = &child.inherits_from {
            if parent != &self.id {
                return Err(crate::Error::NotFound(format!(
                    "{} inherits from {parent}, not {}",
                    child.id, self.id
                )));
            }
        }
        let child_keys: std::collections::HashSet<String> =
            child.libraries.iter().map(|l| library_key(&l.name)).collect();
        self.libraries.retain(|l| !child_keys.contains(&library_key(&l.name)));
        let mut libs = child.libraries;
        libs.append(&mut self.libraries);
        self.libraries = libs;
        self.main_class = child.main_class;
        self.arguments.jvm.extend(child.arguments.jvm);
        self.arguments.game.extend(child.arguments.game);
        self.id = child.id;
        self.inherits_from = None;
        Ok(self)
    }
}

// ---------------------------------------------------------------- Fabric meta

pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

#[derive(Debug, Clone, Deserialize)]
pub struct FabricLoaderEntry {
    pub loader: FabricComponent,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FabricComponent {
    pub version: String,
    pub stable: bool,
}

/// Latest stable loader from `/v2/versions/loader/<game>` (list is newest first).
pub fn latest_stable_loader(entries: &[FabricLoaderEntry]) -> Option<&str> {
    entries.iter().find(|e| e.loader.stable).map(|e| e.loader.version.as_str())
}

pub fn fabric_loaders_url(game: &str) -> String {
    format!("{FABRIC_META}/versions/loader/{game}")
}

pub fn fabric_profile_url(game: &str, loader: &str) -> String {
    format!("{FABRIC_META}/versions/loader/{game}/{loader}/profile/json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Arch, Os};

    pub(crate) const MANIFEST: &str = include_str!("../tests/fixtures/version_manifest_v2.json");
    pub(crate) const V1_21_11: &str = include_str!("../tests/fixtures/1.21.11.json");
    pub(crate) const FABRIC: &str = include_str!("../tests/fixtures/fabric_profile_1.21.11.json");
    const LOADERS: &str = include_str!("../tests/fixtures/fabric_loaders_1.21.11.json");

    const WIN: Platform = Platform { os: Os::Windows, arch: Arch::X86_64 };
    const MAC: Platform = Platform { os: Os::MacOs, arch: Arch::Aarch64 };
    const LINUX: Platform = Platform { os: Os::Linux, arch: Arch::X86_64 };

    #[test]
    fn manifest_lookup_and_checksum() {
        let m: VersionManifest = serde_json::from_str(MANIFEST).unwrap();
        let e = m.find("1.21.11").unwrap();
        assert_eq!(e.kind, "release");
        // The recorded version JSON is byte-identical to what Mojang served.
        assert_eq!(crate::sha1_hex(V1_21_11.as_bytes()), e.sha1);
        assert!(m.find("0.0.0").is_none());
    }

    #[test]
    fn version_json_parses() {
        let v: VersionJson = serde_json::from_str(V1_21_11).unwrap();
        assert_eq!(v.main_class, "net.minecraft.client.main.Main");
        assert_eq!(v.java_version.as_ref().unwrap().major_version, 21);
        assert_eq!(v.java_version.as_ref().unwrap().component, "java-runtime-delta");
        assert!(v.arguments.game.len() > 10);
    }

    #[test]
    fn natives_are_per_os() {
        let v: VersionJson = serde_json::from_str(V1_21_11).unwrap();
        let has = |p: &Platform, needle: &str| v.library_files(p).iter().any(|f| f.path.contains(needle));
        assert!(has(&LINUX, "natives-linux"));
        assert!(!has(&LINUX, "natives-windows"));
        assert!(has(&WIN, "lwjgl-3.3.3-natives-windows.jar"));
        assert!(!has(&WIN, "natives-macos"));
        assert!(has(&MAC, "natives-macos-arm64"));
        assert!(has(&MAC, "java-objc-bridge"));
        assert!(!has(&LINUX, "java-objc-bridge"));
    }

    #[test]
    fn maven_paths() {
        assert_eq!(
            maven_path("net.fabricmc:fabric-loader:0.20.1").unwrap(),
            "net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar"
        );
        assert_eq!(maven_path("a:b:1@zip").unwrap(), "a/b/1/b-1.zip");
        assert!(maven_path("broken").is_none());
    }

    #[test]
    fn fabric_merge() {
        let vanilla: VersionJson = serde_json::from_str(V1_21_11).unwrap();
        let fabric: VersionJson = serde_json::from_str(FABRIC).unwrap();
        let vanilla_libs = vanilla.library_files(&LINUX).len();
        let fabric_libs = fabric.libraries.len();
        let merged = vanilla.merge_child(fabric).unwrap();
        assert_eq!(merged.main_class, "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert!(merged.id.starts_with("fabric-loader-"));
        let files = merged.library_files(&LINUX);
        assert_eq!(files.len(), vanilla_libs + fabric_libs, "no conflicts expected for 1.21.11");
        assert!(files[0].url.starts_with("https://maven.fabricmc.net/org/ow2/asm/"));
        assert!(files.iter().any(|f| f.path.contains("fabric-loader")));
        assert!(merged.arguments.jvm.iter().any(|a| matches!(a, Argument::Plain(s) if s.contains("FabricMcEmu"))));
        assert!(merged.asset_index.is_some(), "parent fields survive");
    }

    #[test]
    fn fabric_merge_rejects_wrong_parent() {
        let mut vanilla: VersionJson = serde_json::from_str(V1_21_11).unwrap();
        vanilla.id = "1.20.1".into();
        let fabric: VersionJson = serde_json::from_str(FABRIC).unwrap();
        assert!(vanilla.merge_child(fabric).is_err());
    }

    #[test]
    fn child_library_wins_conflict() {
        let parent: VersionJson = serde_json::from_str(
            r#"{"id":"p","mainClass":"A","libraries":[{"name":"org.ow2.asm:asm:9.1","url":"https://x/"},{"name":"g:keep:1"}]}"#,
        ).unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"c","inheritsFrom":"p","mainClass":"B","libraries":[{"name":"org.ow2.asm:asm:9.10.1","url":"https://y/"}]}"#,
        ).unwrap();
        let m = parent.merge_child(child).unwrap();
        let names: Vec<_> = m.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["org.ow2.asm:asm:9.10.1", "g:keep:1"]);
    }

    #[test]
    fn stable_loader() {
        let l: Vec<FabricLoaderEntry> = serde_json::from_str(LOADERS).unwrap();
        let v = latest_stable_loader(&l).unwrap();
        assert!(v.starts_with("0."));
        assert_eq!(fabric_profile_url("1.21.11", v), format!("https://meta.fabricmc.net/v2/versions/loader/1.21.11/{v}/profile/json"));
    }
}
