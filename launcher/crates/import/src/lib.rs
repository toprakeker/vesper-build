//! Import from other launchers.
//!
//! - [`detect`]: finds installed launchers and reads their instance lists
//!   ([`modrinth_app`], [`prism`] (also MultiMC/PolyMC), [`curseforge`], [`official`], [`oneclient`])
//! - [`scan`]: what an instance holds (options, servers, configs, packs, worlds, screenshots, mods),
//!   sizes, mod hashes, and the Modrinth lookup that turns known jars into managed entries
//! - [`run`]: carries out an import into a new Vesper instance, or copies only the settings into an
//!   existing one
//! - [`options`]: `options.txt` reading and merging (keybinds, video, sound)
//!
//! The source launcher's files are only ever read: files are opened read-only, databases with
//! `SQLITE_OPEN_READ_ONLY` + `query_only`. "Link" mode creates links inside the Vesper instance that
//! point at the source folders; it never writes into the source.

pub mod curseforge;
pub mod detect;
pub mod modrinth_app;
pub mod official;
pub mod oneclient;
pub mod options;
pub mod prism;
pub mod merge;
pub mod nbt;
pub mod run;
pub mod scan;
mod fsutil;

use std::path::PathBuf;
use vesper_core::instance::LoaderKind;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("file error: {0}")]
    Io(String),
    #[error("{0}")]
    Format(String),
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Core(#[from] vesper_core::Error),
    #[error("{0}")]
    Other(String),
}

impl ImportError {
    pub fn io(what: impl std::fmt::Display, e: std::io::Error) -> Self {
        ImportError::Io(format!("{what}: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, ImportError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LauncherKind {
    ModrinthApp,
    Prism,
    MultiMc,
    CurseForge,
    Official,
    OneClient,
    /// A plain game folder picked by hand (`.minecraft`-like).
    Folder,
}

impl LauncherKind {
    pub fn label(&self) -> &'static str {
        match self {
            LauncherKind::ModrinthApp => "Modrinth App",
            LauncherKind::Prism => "Prism Launcher",
            LauncherKind::MultiMc => "MultiMC",
            LauncherKind::CurseForge => "CurseForge",
            LauncherKind::Official => "Minecraft Launcher",
            LauncherKind::OneClient => "OneClient",
            LauncherKind::Folder => "Folder",
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            LauncherKind::ModrinthApp => "modrinth",
            LauncherKind::Prism => "prism",
            LauncherKind::MultiMc => "multimc",
            LauncherKind::CurseForge => "curseforge",
            LauncherKind::Official => "official",
            LauncherKind::OneClient => "oneclient",
            LauncherKind::Folder => "folder",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceLoader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    Other(String),
}

impl SourceLoader {
    /// Accepts the spellings the launchers use ("fabric", "Fabric", "net.fabricmc.fabric-loader",
    /// "fabric-loader", "vanilla", "minecraft", "neoforge", ...).
    pub fn parse(s: &str) -> Self {
        let l = s.trim().to_ascii_lowercase();
        match l.as_str() {
            "" | "vanilla" | "minecraft" | "none" => SourceLoader::Vanilla,
            "fabric" | "fabric-loader" | "fabricloader" | "net.fabricmc.fabric-loader" => SourceLoader::Fabric,
            "quilt" | "quilt-loader" | "org.quiltmc.quilt-loader" => SourceLoader::Quilt,
            "forge" | "minecraftforge" | "net.minecraftforge" => SourceLoader::Forge,
            "neoforge" | "neo-forge" | "net.neoforged" | "net.neoforged.neoforge" => SourceLoader::NeoForge,
            _ => SourceLoader::Other(s.trim().to_owned()),
        }
    }

    pub fn label(&self) -> String {
        match self {
            SourceLoader::Vanilla => "Vanilla".into(),
            SourceLoader::Fabric => "Fabric".into(),
            SourceLoader::Quilt => "Quilt".into(),
            SourceLoader::Forge => "Forge".into(),
            SourceLoader::NeoForge => "NeoForge".into(),
            SourceLoader::Other(s) => s.clone(),
        }
    }

    /// The Vesper loader this maps to, if Vesper can run it.
    pub fn vesper(&self) -> Option<LoaderKind> {
        match self {
            SourceLoader::Fabric => Some(LoaderKind::Fabric),
            SourceLoader::Vanilla => Some(LoaderKind::Vanilla),
            _ => None,
        }
    }
}

/// Why an instance can only give its settings, not be imported as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsupported {
    UnknownVersion,
    /// Forge, NeoForge, Quilt, ...
    Loader(String),
    /// Fabric below 1.14 means Legacy Fabric, which Vesper's installer does not handle.
    LegacyFabric(String),
}

/// Extra facts about a source instance shown in the review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceNote {
    /// The official launcher profile runs OptiFine (not carried over; Iris/Sodium are the Fabric way).
    OptiFine,
    /// The profile follows "latest release/snapshot"; resolved to this version.
    Latest(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceInstance {
    pub launcher: LauncherKind,
    /// Stable id inside its launcher (folder name, profile key).
    pub id: String,
    pub name: String,
    /// What Minecraft uses as `--gameDir` there.
    pub game_dir: PathBuf,
    pub game_version: Option<String>,
    pub loader: SourceLoader,
    pub loader_version: Option<String>,
    pub memory_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub last_played: Option<i64>,
    pub notes: Vec<SourceNote>,
}

impl SourceInstance {
    pub fn new(launcher: LauncherKind, id: &str, name: &str, game_dir: PathBuf) -> Self {
        Self {
            launcher,
            id: id.to_owned(),
            name: name.to_owned(),
            game_dir,
            game_version: None,
            loader: SourceLoader::Vanilla,
            loader_version: None,
            memory_mb: None,
            jvm_args: Vec::new(),
            last_played: None,
            notes: Vec::new(),
        }
    }

    /// `None` when the whole instance can become a Vesper instance.
    pub fn unsupported(&self) -> Option<Unsupported> {
        let Some(v) = self.game_version.as_deref().filter(|v| !v.trim().is_empty()) else {
            return Some(Unsupported::UnknownVersion);
        };
        if self.loader.vesper().is_none() {
            return Some(Unsupported::Loader(self.loader.label()));
        }
        if self.loader == SourceLoader::Fabric && is_pre_fabric(v) {
            return Some(Unsupported::LegacyFabric(v.to_owned()));
        }
        None
    }

    /// Number of top-level `.jar` / `.jar.disabled` files in `mods/` (cheap; for the list view).
    pub fn mod_count(&self) -> usize {
        std::fs::read_dir(self.game_dir.join("mods"))
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        n.ends_with(".jar") || n.ends_with(".jar.disabled")
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}

/// Minecraft releases before 1.14 (Fabric's first supported version). New-style versions
/// (`26.1`) and snapshots are not "old".
pub fn is_pre_fabric(version: &str) -> bool {
    let mut parts = version.split(['.', '-', ' ']);
    match (parts.next(), parts.next()) {
        (Some("1"), Some(minor)) => minor.parse::<u32>().is_ok_and(|m| m < 14),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedLauncher {
    pub kind: LauncherKind,
    /// The launcher's data folder (what was found on disk).
    pub root: PathBuf,
    pub instances: Vec<SourceInstance>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_spellings() {
        assert_eq!(SourceLoader::parse("Fabric"), SourceLoader::Fabric);
        assert_eq!(SourceLoader::parse("net.fabricmc.fabric-loader"), SourceLoader::Fabric);
        assert_eq!(SourceLoader::parse("neoforge"), SourceLoader::NeoForge);
        assert_eq!(SourceLoader::parse(""), SourceLoader::Vanilla);
        assert_eq!(SourceLoader::parse("liteloader"), SourceLoader::Other("liteloader".into()));
        assert_eq!(SourceLoader::Forge.vesper(), None);
    }

    #[test]
    fn support_rules() {
        let mut s = SourceInstance::new(LauncherKind::Folder, "x", "x", PathBuf::from("/nope"));
        assert_eq!(s.unsupported(), Some(Unsupported::UnknownVersion));
        s.game_version = Some("1.21.11".into());
        s.loader = SourceLoader::Fabric;
        assert_eq!(s.unsupported(), None);
        s.game_version = Some("1.8.9".into());
        assert_eq!(s.unsupported(), Some(Unsupported::LegacyFabric("1.8.9".into())));
        s.loader = SourceLoader::Vanilla;
        assert_eq!(s.unsupported(), None, "vanilla 1.8.9 runs");
        s.loader = SourceLoader::Forge;
        assert_eq!(s.unsupported(), Some(Unsupported::Loader("Forge".into())));
        assert!(!is_pre_fabric("26.1.2"));
        assert!(!is_pre_fabric("1.14"));
        assert!(is_pre_fabric("1.7.10"));
    }
}
