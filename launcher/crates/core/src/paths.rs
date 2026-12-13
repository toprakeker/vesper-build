//! Where Vesper keeps its files.
//!
//! | OS      | Root                                       |
//! |---------|--------------------------------------------|
//! | Windows | `%APPDATA%\Vesper`                         |
//! | macOS   | `~/Library/Application Support/Vesper`     |
//! | Linux   | `$XDG_DATA_HOME/vesper` (`~/.local/share`) |

use crate::platform::{Os, Platform};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VesperDirs {
    pub root: PathBuf,
    /// Settings override for the instances folder (default `<root>/instances`).
    pub instances_dir: Option<PathBuf>,
    /// Settings override for the download cache (versions, libraries, assets; default `<root>/meta`).
    pub meta_dir: Option<PathBuf>,
}

impl VesperDirs {
    /// Root for the current user and OS. `VESPER_HOME` overrides it (tests, portable installs).
    pub fn discover() -> crate::Result<Self> {
        if let Some(p) = std::env::var_os("VESPER_HOME") {
            return Ok(Self::at(PathBuf::from(p)));
        }
        let base = directories::BaseDirs::new().ok_or(crate::Error::NoDataDir)?;
        Ok(Self::under(base.data_dir(), Platform::current().os))
    }

    /// Root below an OS data dir (`%APPDATA%`, `~/Library/Application Support`, XDG data home).
    pub fn under(data_dir: &Path, os: Os) -> Self {
        let name = if os == Os::Linux { "vesper" } else { "Vesper" };
        Self::at(data_dir.join(name))
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), instances_dir: None, meta_dir: None }
    }

    /// Applies folder overrides from the launcher settings (empty = default).
    pub fn with_overrides(mut self, instances: Option<&str>, meta: Option<&str>) -> Self {
        self.instances_dir = instances.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
        self.meta_dir = meta.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
        self
    }

    /// Shared game metadata: versions, libraries, assets.
    pub fn meta(&self) -> PathBuf {
        self.meta_dir.clone().unwrap_or_else(|| self.root.join("meta"))
    }
    pub fn versions(&self) -> PathBuf {
        self.meta().join("versions")
    }
    pub fn libraries(&self) -> PathBuf {
        self.meta().join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.meta().join("assets")
    }
    /// Downloaded Java runtimes, one dir per Mojang component (e.g. `java-runtime-delta`).
    pub fn java(&self) -> PathBuf {
        self.root.join("java")
    }
    pub fn instances(&self) -> PathBuf {
        self.instances_dir.clone().unwrap_or_else(|| self.root.join("instances"))
    }
    /// Small caches that are safe to delete (mod icons, search results).
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn instance(&self, name: &str) -> InstanceDirs {
        InstanceDirs { root: self.instances().join(sanitize(name)) }
    }
}

/// One game instance. `game` is what Minecraft calls `--gameDir` (mods, config, saves...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceDirs {
    pub root: PathBuf,
}

impl InstanceDirs {
    pub fn game(&self) -> PathBuf {
        self.root.join("minecraft")
    }
    pub fn mods(&self) -> PathBuf {
        self.game().join("mods")
    }
    pub fn natives(&self) -> PathBuf {
        self.root.join("natives")
    }
    pub fn config_file(&self) -> PathBuf {
        self.root.join("instance.json")
    }
    /// Vesper's record of installed content (see the mods crate).
    pub fn manifest_file(&self) -> PathBuf {
        self.root.join("vesper-content.json")
    }
    pub fn resourcepacks(&self) -> PathBuf {
        self.game().join("resourcepacks")
    }
    pub fn shaderpacks(&self) -> PathBuf {
        self.game().join("shaderpacks")
    }
    pub fn saves(&self) -> PathBuf {
        self.game().join("saves")
    }
    pub fn screenshots(&self) -> PathBuf {
        self.game().join("screenshots")
    }
    pub fn logs(&self) -> PathBuf {
        self.game().join("logs")
    }
    pub fn crash_reports(&self) -> PathBuf {
        self.game().join("crash-reports")
    }
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
    /// Directory name (the instance id).
    pub fn id(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Folder-safe instance name: keeps letters, digits, `-`, `_`, `.`, space; never empty, never `..`.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_owned();
    if trimmed.is_empty() { "instance".to_owned() } else { trimmed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_names_per_os() {
        let d = Path::new("/data");
        assert_eq!(VesperDirs::under(d, Os::Linux).root, PathBuf::from("/data/vesper"));
        assert_eq!(VesperDirs::under(d, Os::Windows).root, PathBuf::from("/data/Vesper"));
        assert_eq!(VesperDirs::under(d, Os::MacOs).root, PathBuf::from("/data/Vesper"));
    }

    #[test]
    fn layout() {
        let v = VesperDirs::under(Path::new("/d"), Os::Linux);
        assert_eq!(v.libraries(), PathBuf::from("/d/vesper/meta/libraries"));
        let i = v.instance("Vesper 1.21.11");
        assert_eq!(i.mods(), PathBuf::from("/d/vesper/instances/Vesper 1.21.11/minecraft/mods"));
        assert_eq!(i.natives(), PathBuf::from("/d/vesper/instances/Vesper 1.21.11/natives"));
    }

    #[test]
    fn overrides() {
        let v = VesperDirs::at("/r").with_overrides(Some("/games"), Some(""));
        assert_eq!(v.instances(), PathBuf::from("/games"));
        assert_eq!(v.meta(), PathBuf::from("/r/meta"));
        assert_eq!(v.instance("a").manifest_file(), PathBuf::from("/games/a/vesper-content.json"));
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("../../etc"), "_.._etc");
        assert_eq!(sanitize(".."), "instance");
        assert_eq!(sanitize("a/b:c"), "a_b_c");
        assert_eq!(sanitize("Güz"), "Güz");
    }
}
