//! Modrinth content for Vesper instances.
//!
//! - [`api`]: Modrinth v2 API (search, versions, batch hash lookups, batch update checks)
//! - [`resolve`]: dependency resolver (pure: works on the [`api::ModrinthApi`] trait, fixture-tested)
//! - [`manifest`]: what Vesper installed into an instance and why (explicit vs dependency)
//! - [`fabric`]: `fabric.mod.json` reading (ids, provides, breaks/conflicts) and version predicates
//! - [`apply`]: executes a plan (download, sha512, jar-level conflict check, move into place), removal,
//!   orphans, enable/disable, manual-jar detection, update checks
//! - [`mrpack`]: Modrinth modpack export/import
//! - [`presets`]: the curated first-launch picker

pub mod api;
pub mod apply;
pub mod fabric;
pub mod manifest;
pub mod mrpack;
pub mod presets;
pub mod resolve;

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum ModsError {
    #[error(transparent)]
    Core(#[from] vesper_core::Error),
    #[error("Modrinth answered with unexpected data ({0})")]
    Parse(String),
    #[error("no version of {project} works with Minecraft {game} ({loader})")]
    NoCompatibleVersion { project: String, game: String, loader: String },
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, ModsError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ContentKind {
    #[default]
    Mod,
    ResourcePack,
    ShaderPack,
}

impl ContentKind {
    pub fn from_project_type(t: &str) -> Self {
        match t {
            "resourcepack" => ContentKind::ResourcePack,
            "shader" | "shaderpack" => ContentKind::ShaderPack,
            _ => ContentKind::Mod,
        }
    }
    pub fn project_type(&self) -> &'static str {
        match self {
            ContentKind::Mod => "mod",
            ContentKind::ResourcePack => "resourcepack",
            ContentKind::ShaderPack => "shader",
        }
    }
    /// Folder inside the game dir.
    pub fn folder(&self) -> &'static str {
        match self {
            ContentKind::Mod => "mods",
            ContentKind::ResourcePack => "resourcepacks",
            ContentKind::ShaderPack => "shaderpacks",
        }
    }
    pub fn index(&self) -> i32 {
        match self {
            ContentKind::Mod => 0,
            ContentKind::ResourcePack => 1,
            ContentKind::ShaderPack => 2,
        }
    }
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => ContentKind::ResourcePack,
            2 => ContentKind::ShaderPack,
            _ => ContentKind::Mod,
        }
    }
}

/// What a version must match to be installable in an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub game_version: String,
    /// Modrinth loader name: "fabric" (or "minecraft" for vanilla).
    pub loader: String,
}

impl Target {
    pub fn fabric(game: &str) -> Self {
        Self { game_version: game.into(), loader: "fabric".into() }
    }

    /// Loaders a version of this kind may declare to count as compatible.
    pub fn loaders_for(&self, kind: ContentKind) -> Vec<String> {
        match kind {
            ContentKind::Mod => vec![self.loader.clone()],
            ContentKind::ResourcePack => vec!["minecraft".into()],
            ContentKind::ShaderPack => vec!["iris".into(), "optifine".into(), "canvas".into()],
        }
    }
}

pub fn human_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3).replace(".0k", "k"),
        _ => format!("{:.1}M", n as f64 / 1e6).replace(".0M", "M"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts() {
        assert_eq!(super::human_count(950), "950");
        assert_eq!(super::human_count(12_000), "12k");
        assert_eq!(super::human_count(86_976_863), "87.0M".replace(".0M", "M"));
        assert_eq!(super::human_count(2_433_472), "2.4M");
    }
}
