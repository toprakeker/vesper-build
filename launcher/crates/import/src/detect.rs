//! Where each launcher keeps its data, and a reader for any folder the user points at.
//!
//! | Launcher | Windows | macOS | Linux |
//! |---|---|---|---|
//! | Modrinth App | `%APPDATA%\ModrinthApp` | `~/Library/Application Support/ModrinthApp` | `~/.local/share/ModrinthApp` (+ Flatpak) |
//! | Prism / PolyMC / MultiMC | `%APPDATA%\PrismLauncher` ... | `.../PrismLauncher` | `~/.local/share/PrismLauncher` (+ Flatpak) |
//! | CurseForge | `%USERPROFILE%\curseforge\minecraft\Instances` | `~/Documents/curseforge/minecraft/Instances` | — |
//! | Minecraft Launcher | `%APPDATA%\.minecraft` | `.../minecraft` | `~/.minecraft` |
//! | OneClient | `%APPDATA%\Polyfrost\OneClient\clusters` | `.../Polyfrost/OneClient/clusters` | `~/.local/share/Polyfrost/OneClient/clusters` |

use crate::{DetectedLauncher, LauncherKind, SourceInstance, curseforge, modrinth_app, official, oneclient, prism};
use std::path::{Path, PathBuf};
use vesper_core::platform::{Os, Platform};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    /// `%APPDATA%`, `~/Library/Application Support`, `$XDG_DATA_HOME`.
    pub data_dir: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub os: Os,
    /// `THESEUS_CONFIG_DIR` (Modrinth's own override).
    pub modrinth_override: Option<PathBuf>,
}

impl Locations {
    pub fn current() -> Self {
        let base = directories::BaseDirs::new();
        let user = directories::UserDirs::new();
        Self {
            data_dir: base.as_ref().map(|b| b.data_dir().to_path_buf()),
            home: base.as_ref().map(|b| b.home_dir().to_path_buf()),
            documents: user.as_ref().and_then(|u| u.document_dir().map(Path::to_path_buf)),
            os: Platform::current().os,
            modrinth_override: std::env::var_os("THESEUS_CONFIG_DIR").map(PathBuf::from),
        }
    }

    /// Every place to look, per launcher, in order (the first existing one wins).
    pub fn candidates(&self) -> Vec<(LauncherKind, Vec<PathBuf>)> {
        let data = |p: &str| self.data_dir.as_ref().map(|d| d.join(p));
        let home = |p: &str| self.home.as_ref().map(|d| d.join(p));
        let flat = |v: Vec<Option<PathBuf>>| v.into_iter().flatten().collect::<Vec<_>>();
        let linux = self.os == Os::Linux;
        vec![
            (
                LauncherKind::ModrinthApp,
                flat(vec![
                    self.modrinth_override.clone(),
                    data(modrinth_app::APP_DIR),
                    if linux { home(".var/app/com.modrinth.ModrinthApp/data/ModrinthApp") } else { None },
                ]),
            ),
            (
                LauncherKind::Prism,
                flat(vec![
                    data("PrismLauncher"),
                    if linux { home(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher") } else { None },
                    data("PolyMC"),
                ]),
            ),
            (LauncherKind::MultiMc, flat(vec![data("MultiMC"), data("multimc"), home("MultiMC")])),
            (
                LauncherKind::CurseForge,
                flat(vec![
                    home("curseforge/minecraft/Instances"),
                    self.documents.as_ref().map(|d| d.join("curseforge/minecraft/Instances")),
                    self.documents.as_ref().map(|d| d.join("Curse/Minecraft/Instances")),
                ]),
            ),
            (
                LauncherKind::Official,
                flat(vec![match self.os {
                    Os::Windows => data(".minecraft"),
                    Os::MacOs => data("minecraft"),
                    Os::Linux => home(".minecraft"),
                }]),
            ),
            (LauncherKind::OneClient, flat(vec![self.data_dir.as_ref().map(|d| d.join("Polyfrost").join("OneClient").join("clusters"))])),
        ]
    }
}

fn read_root(kind: LauncherKind, root: &Path) -> Vec<SourceInstance> {
    match kind {
        LauncherKind::ModrinthApp => modrinth_app::read_root(root),
        LauncherKind::Prism | LauncherKind::MultiMc => prism::read_root(root, kind),
        LauncherKind::CurseForge => curseforge::read_root(root),
        LauncherKind::Official => official::read_root(root),
        LauncherKind::OneClient => oneclient::read_root(root),
        LauncherKind::Folder => detect_path(root),
    }
}

fn root_present(kind: LauncherKind, root: &Path) -> bool {
    match kind {
        LauncherKind::Official => root.join("launcher_profiles.json").is_file() || root.join("launcher_profiles_microsoft_store.json").is_file(),
        LauncherKind::ModrinthApp => root.join("profiles").is_dir() || root.join("app.db").is_file(),
        LauncherKind::Prism | LauncherKind::MultiMc => prism::instances_dir(root).is_dir(),
        _ => root.is_dir(),
    }
}

/// Installed launchers with their instances.
pub fn detect_all(loc: &Locations) -> Vec<DetectedLauncher> {
    let mut out = Vec::new();
    for (kind, paths) in loc.candidates() {
        if let Some(root) = paths.into_iter().find(|p| root_present(kind, p)) {
            let instances = read_root(kind, &root);
            out.push(DetectedLauncher { kind, root, instances });
        }
    }
    out
}

fn is_game_dir(p: &Path) -> bool {
    ["mods", "saves", "config", "resourcepacks"].iter().any(|d| p.join(d).is_dir()) || p.join("options.txt").is_file()
}

/// Reads whatever `p` is: one instance of any supported launcher, a launcher's data folder, or a
/// plain game folder (Minecraft version unknown: settings-only).
pub fn detect_path(p: &Path) -> Vec<SourceInstance> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let in_multimc = p.ancestors().any(|a| a.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("multimc")));
    let prism_kind = if in_multimc { LauncherKind::MultiMc } else { LauncherKind::Prism };
    // A single instance.
    if p.join("instance.cfg").is_file() {
        return prism::read_instance(p, prism_kind).into_iter().collect();
    }
    if p.join("minecraftinstance.json").is_file() {
        return curseforge::read_instance(p).into_iter().collect();
    }
    if p.join(".instance.json").is_file() {
        return oneclient::read_instance(p).into_iter().collect();
    }
    if p.parent().is_some_and(|pp| pp.file_name().is_some_and(|n| n == "profiles")) {
        if let Some(s) = modrinth_app::read_profile(p) {
            return vec![s];
        }
    }
    // The game dir of a Prism instance (".minecraft" / "minecraft" inside the instance).
    if (name == ".minecraft" || name == "minecraft") && p.parent().is_some_and(|pp| pp.join("instance.cfg").is_file()) {
        return p.parent().and_then(|pp| prism::read_instance(pp, prism_kind)).into_iter().collect();
    }
    // A launcher root.
    if p.join("launcher_profiles.json").is_file() || p.join("launcher_profiles_microsoft_store.json").is_file() {
        return official::read_root(p);
    }
    if p.join("app.db").is_file() && p.join("profiles").is_dir() {
        return modrinth_app::read_root(p);
    }
    if prism::instances_dir(p).is_dir() && (p.join("prismlauncher.cfg").is_file() || p.join("multimc.cfg").is_file() || p.join("polymc.cfg").is_file()) {
        return prism::read_root(p, prism_kind);
    }
    if p.join("clusters").is_dir() {
        return oneclient::read_root(&p.join("clusters"));
    }
    if name == "clusters" {
        return oneclient::read_root(p);
    }
    if p.join("Instances").is_dir() {
        return curseforge::read_root(&p.join("Instances"));
    }
    if name.eq_ignore_ascii_case("instances") {
        let cf = curseforge::read_root(p);
        if !cf.is_empty() {
            return cf;
        }
        let pr: Vec<SourceInstance> = std::fs::read_dir(p)
            .map(|rd| rd.flatten().filter_map(|e| prism::read_instance(&e.path(), prism_kind)).collect())
            .unwrap_or_default();
        if !pr.is_empty() {
            return pr;
        }
    }
    if is_game_dir(p) {
        return vec![SourceInstance::new(LauncherKind::Folder, &name, if name.is_empty() { "Minecraft" } else { name.as_str() }, p.to_path_buf())];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    #[test]
    fn finds_every_fixture_launcher_windows_layout() {
        // Lay the fixtures out the way they sit on Windows: %APPDATA% = fixtures, home = fixtures.
        let f = fixtures();
        let d = tempfile::tempdir().unwrap();
        let appdata = d.path().join("AppData/Roaming");
        std::fs::create_dir_all(&appdata).unwrap();
        let cp = |from: &str, to: &Path| vesper_core::copy_dir(&f.join(from), to, &|_| false).unwrap();
        cp("PrismLauncher", &appdata.join("PrismLauncher"));
        cp("dot-minecraft", &appdata.join(".minecraft"));
        cp("Polyfrost", &appdata.join("Polyfrost"));
        cp("curseforge", &d.path().join("curseforge"));
        let mr = appdata.join("ModrinthApp");
        std::fs::create_dir_all(mr.join("profiles/Midnight/mods")).unwrap();
        crate::modrinth_app::tests::new_schema_db(&mr.join("app.db"), &[("Midnight", "Midnight", "1.21.11", "fabric", Some("0.18.4"), Some(5))]);
        let loc = Locations { data_dir: Some(appdata.clone()), home: Some(d.path().to_path_buf()), documents: None, os: Os::Windows, modrinth_override: None };
        let found = detect_all(&loc);
        let kinds: Vec<LauncherKind> = found.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, vec![LauncherKind::ModrinthApp, LauncherKind::Prism, LauncherKind::CurseForge, LauncherKind::Official, LauncherKind::OneClient]);
        assert!(found.iter().all(|l| !l.instances.is_empty()), "{found:#?}");

        // Pointing at single instances works too.
        assert_eq!(detect_path(&mr.join("profiles/Midnight"))[0].launcher, LauncherKind::ModrinthApp);
        assert_eq!(detect_path(&appdata.join("PrismLauncher/instances/Fabric PvP"))[0].name, "PvP 1.21.11");
        assert_eq!(detect_path(&appdata.join("PrismLauncher/instances/Fabric PvP/minecraft"))[0].name, "PvP 1.21.11");
        assert_eq!(detect_path(&appdata.join("Polyfrost/OneClient/clusters/midnight"))[0].launcher, LauncherKind::OneClient);
        assert_eq!(detect_path(&appdata.join(".minecraft")).len(), 4);
        let cf = detect_path(&d.path().join("curseforge/minecraft/Instances"));
        assert_eq!(cf.len(), 2);
        let plain = d.path().join("plain");
        std::fs::create_dir_all(plain.join("mods")).unwrap();
        let p = detect_path(&plain);
        assert_eq!(p[0].launcher, LauncherKind::Folder);
        assert!(p[0].unsupported().is_some());
        assert!(detect_path(&d.path().join("nothing-here")).is_empty());
    }
}
