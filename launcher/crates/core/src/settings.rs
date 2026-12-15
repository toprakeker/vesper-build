//! Launcher-wide settings (`settings.json` in the Vesper root). Unknown/missing fields take defaults,
//! so older files keep loading.

use crate::paths::VesperDirs;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchBehaviour {
    KeepOpen,
    #[default]
    Minimise,
    Close,
}

impl LaunchBehaviour {
    pub fn index(&self) -> i32 {
        match self {
            LaunchBehaviour::KeepOpen => 0,
            LaunchBehaviour::Minimise => 1,
            LaunchBehaviour::Close => 2,
        }
    }
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => LaunchBehaviour::KeepOpen,
            2 => LaunchBehaviour::Close,
            _ => LaunchBehaviour::Minimise,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "tr" (default) or "en".
    pub language: String,
    /// Accent colour, `#rrggbb`.
    pub accent: String,
    pub launch_behaviour: LaunchBehaviour,
    pub reopen_on_exit: bool,
    pub start_with_os: bool,
    pub check_updates: bool,
    /// "stable" or "beta".
    pub update_channel: String,
    pub default_memory_mb: u32,
    pub default_jvm_args: String,
    pub default_java: String,
    pub download_concurrency: u32,
    /// Empty = `<root>/meta`.
    pub cache_dir: String,
    /// Empty = `<root>/instances`.
    pub instances_dir: String,
    pub animations: bool,
    pub reduce_motion: bool,
    pub discord_presence: bool,
    /// Start the Modrinth App briefly when the login has run out.
    pub auto_refresh_login: bool,
    pub selected_instance: String,
    /// Show the log viewer while the game runs.
    pub open_log_on_launch: bool,
    /// Vesper's own Microsoft Entra app (client) id; overrides the one built in
    /// (`VESPER_MSA_CLIENT_ID`). Empty = use the build's. Not a secret (public client).
    pub msa_client_id: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "tr".into(),
            accent: "#3347F5".into(),
            launch_behaviour: LaunchBehaviour::Minimise,
            reopen_on_exit: true,
            start_with_os: false,
            check_updates: true,
            update_channel: "stable".into(),
            default_memory_mb: crate::instance::DEFAULT_MEMORY_MB,
            default_jvm_args: crate::instance::DEFAULT_JVM_ARGS.join(" "),
            default_java: String::new(),
            download_concurrency: 8,
            cache_dir: String::new(),
            instances_dir: String::new(),
            animations: true,
            reduce_motion: false,
            discord_presence: false,
            auto_refresh_login: true,
            selected_instance: String::new(),
            open_log_on_launch: false,
            msa_client_id: String::new(),
        }
    }
}

impl Settings {
    pub fn load(dirs: &VesperDirs) -> Settings {
        std::fs::read(dirs.settings_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .map(|s| s.sanitized())
            .unwrap_or_default()
    }

    pub fn save(&self, dirs: &VesperDirs) -> Result<()> {
        std::fs::create_dir_all(&dirs.root).map_err(|e| Error::io(dirs.root.display(), e))?;
        let json = serde_json::to_vec_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        let tmp = dirs.root.join("settings.json.tmp");
        std::fs::write(&tmp, json).map_err(|e| Error::io(tmp.display(), e))?;
        crate::download::replace_file(&tmp, &dirs.settings_file())
    }

    /// Clamp values a hand-edited file could break.
    pub fn sanitized(mut self) -> Self {
        if !matches!(self.language.as_str(), "tr" | "en") {
            self.language = "tr".into();
        }
        self.download_concurrency = self.download_concurrency.clamp(1, 16);
        self.default_memory_mb = self.default_memory_mb.clamp(1024, 65536);
        if let Some((_, new)) = OLD_ACCENTS.iter().find(|(old, _)| old.eq_ignore_ascii_case(&self.accent)) {
            self.accent = (*new).into();
        }
        if parse_hex_colour(&self.accent).is_none() {
            self.accent = Settings::default().accent;
        }
        self
    }

    /// Directories with the folder overrides applied.
    pub fn apply_dirs(&self, dirs: VesperDirs) -> VesperDirs {
        dirs.with_overrides(Some(&self.instances_dir), Some(&self.cache_dir))
    }
}

/// `#rrggbb` -> (r, g, b).
pub fn parse_hex_colour(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Accent presets offered in Settings (electric blue first).
/// Accent colours. Each keeps white text on it at 4.5:1 or more (Play, selected tabs, badges).
pub const ACCENTS: &[(&str, &str)] = &[
    ("Electric blue", "#3347F5"),
    ("Violet", "#6D45F5"),
    ("Sky", "#0B76C2"),
    ("Mint", "#0E8558"),
    ("Amber", "#B45309"),
    ("Rose", "#D02550"),
];

/// Accents of older versions that were too light for white text, mapped to their new shade.
const OLD_ACCENTS: &[(&str, &str)] = &[("#7C5CFF", "#6D45F5"), ("#1E9BF0", "#0B76C2"), ("#19B67A", "#0E8558"), ("#F59E0B", "#B45309"), ("#F0446C", "#D02550")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = VesperDirs::at(dir.path());
        let s = Settings::load(&dirs);
        assert_eq!(s.language, "tr");
        assert_eq!(s.default_memory_mb, 4096);
        assert!(!s.default_jvm_args.contains("UseCompactObjectHeaders"));
        let mut s2 = s.clone();
        s2.language = "en".into();
        s2.launch_behaviour = LaunchBehaviour::Close;
        s2.save(&dirs).unwrap();
        assert_eq!(Settings::load(&dirs), s2);
    }

    #[test]
    fn bad_values_are_clamped() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = VesperDirs::at(dir.path());
        std::fs::write(dirs.settings_file(), br##"{"language":"xx","download_concurrency":99,"accent":"blue"}"##).unwrap();
        let s = Settings::load(&dirs);
        assert_eq!((s.language.as_str(), s.download_concurrency), ("tr", 16));
        assert_eq!(s.accent, "#3347F5");
        assert_eq!(parse_hex_colour("#3347F5"), Some((0x33, 0x47, 0xF5)));
        assert_eq!(LaunchBehaviour::from_index(LaunchBehaviour::Close.index()), LaunchBehaviour::Close);
    }
}
