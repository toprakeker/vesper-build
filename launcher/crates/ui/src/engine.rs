//! Everything Play needs, without UI: account (Microsoft sign-in or the Modrinth App), the default
//! content template, game install and the launch command. Used by the window and by the headless
//! CLI mode (`--create-instance ... --launch`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use vesper_auth::accounts::{self, LaunchStep, Registry};
use vesper_auth::msa::{self, Endpoints, Msa, MsaError, http::UreqTransport};
use vesper_auth::refresh::{self, ModrinthApp, Stage};
use vesper_auth::store::SecretStore;
use vesper_auth::{Account, AccountSource, ModrinthAppSource};
use vesper_core::download::Progress;
use vesper_core::http::UreqHttp;
use vesper_core::install::{Installer, Loader, Prepared, Step};
use vesper_core::instance::{Instance, InstanceConfig, InstanceStore, LoaderKind};
use vesper_core::launch::{LaunchAuth, LaunchCommand, LaunchOptions};
use vesper_core::paths::VesperDirs;
use vesper_core::platform::Platform;
use vesper_core::secret::AccessToken;
use vesper_core::settings::Settings;
use vesper_mods::api::ModrinthClient;
use vesper_mods::manifest::{Manifest, Source};
use vesper_mods::resolve::{self, Plan, Request};
use vesper_mods::{Target, apply, fabric};

/// Projects every new instance starts with (plus whatever they and the Vesper jar require).
pub const TEMPLATE: &[&str] = &["fabric-api", "polycompose"];
const TEMPLATE_MARKER: &str = ".vesper-template";

/// The Vesper client mod built by CI and compiled into the launcher (see build.rs).
pub fn embedded_client() -> Option<(&'static str, &'static [u8])> {
    #[cfg(vesper_client_jar)]
    {
        Some((env!("VESPER_CLIENT_JAR_NAME"), include_bytes!(concat!(env!("OUT_DIR"), "/vesper-client.jar"))))
    }
    #[cfg(not(vesper_client_jar))]
    {
        None
    }
}

#[derive(Clone)]
pub struct Engine {
    pub dirs: VesperDirs,
    pub settings: Settings,
    pub http: UreqHttp,
}

pub fn target_of(cfg: &InstanceConfig) -> Target {
    Target { game_version: cfg.game_version.clone(), loader: cfg.loader.modrinth().into() }
}

impl Engine {
    pub fn new(dirs: VesperDirs, settings: Settings) -> Self {
        Self { dirs, settings, http: UreqHttp::default() }
    }

    pub fn api(&self) -> ModrinthClient<UreqHttp> {
        ModrinthClient::new(self.http.clone())
    }

    pub fn store(&self) -> InstanceStore {
        InstanceStore::new(self.dirs.clone())
    }

    /// Config for a new instance with the launcher defaults applied.
    pub fn new_config(&self, name: &str) -> InstanceConfig {
        let mut cfg = InstanceConfig { name: name.into(), ..Default::default() };
        cfg.memory_mb = self.settings.default_memory_mb;
        let jvm = vesper_core::instance::split_args(&self.settings.default_jvm_args);
        if !jvm.is_empty() {
            cfg.jvm_args = jvm;
        }
        if !self.settings.default_java.trim().is_empty() {
            cfg.java_path = Some(self.settings.default_java.trim().into());
        }
        cfg
    }

    /// The first start creates the single default instance ("Vesper", Fabric 1.21.11).
    pub fn ensure_default_instance(&self) -> vesper_core::Result<()> {
        let store = self.store();
        if store.list().is_empty() {
            store.create(self.new_config("Vesper"))?;
        }
        Ok(())
    }

    pub fn template_done(inst: &Instance) -> bool {
        inst.dirs.root.join(TEMPLATE_MARKER).is_file()
    }

    /// Resolves the default content (Fabric API + PolyCompose + the Vesper jar and everything they
    /// require) for an instance. Returns the plan (possibly empty) and notes for the log.
    pub fn template_plan(&self, inst: &Instance, extra: &[Request]) -> Result<(Plan, Vec<String>), String> {
        let api = self.api();
        let target = target_of(&inst.config);
        let mut notes = Vec::new();
        let manifest_path = inst.dirs.manifest_file();
        if inst.config.vesper_client {
            match embedded_client() {
                Some((name, bytes)) => {
                    let m = Manifest::load(&manifest_path);
                    let have = m.entries.iter().any(|e| e.source == Source::Vesper && e.sha1 == vesper_core::sha1_hex(bytes));
                    if !have {
                        apply::install_local(&inst.dirs, &manifest_path, bytes, name, "Vesper").map_err(|e| e.to_string())?;
                        notes.push(format!("Vesper client mod {name} installed"));
                    }
                }
                None => notes.push("This launcher build carries no Vesper client jar".into()),
            }
        }
        let manifest = apply::sync_folder(&api, &inst.dirs, &manifest_path).map_err(|e| e.to_string())?;
        // Template projects already present as jars (managed or local, e.g. from an import) are not
        // asked for again: their mod ids equal the slugs, and a second copy would crash Fabric.
        let on_disk = apply::installed_mod_infos(&inst.dirs, &HashSet::new());
        let has_mod = |id: &str| on_disk.iter().any(|m| m.id == id || m.provides.iter().any(|p| p == id));
        let mut requests: Vec<Request> = TEMPLATE.iter().filter(|s| !has_mod(s)).map(|s| Request::project(s)).collect();
        requests.extend(extra.iter().cloned());
        // Whatever the Vesper jar's fabric.mod.json requires (e.g. OneConfig), mapped to Modrinth.
        if let Some(vesper) = manifest.entries.iter().find(|e| e.source == Source::Vesper) {
            if let Some(info) = fabric::read_jar(&vesper.path(&inst.dirs)) {
                let others = apply::installed_mod_infos(&inst.dirs, &[vesper.file_name.clone()].into_iter().collect());
                let (reqs, unknown) = apply::requests_for_jar_dependencies(&api, &info, &others);
                requests.extend(reqs);
                for u in unknown {
                    notes.push(format!("Vesper needs \"{u}\", which is not on Modrinth"));
                }
            }
        }
        let mut plan = resolve::resolve(&api, &target, &manifest, &requests, &HashSet::new()).map_err(|e| e.to_string())?;
        // An imported instance keeps the versions it came with: the template only adds what is missing.
        if inst.dirs.root.join(vesper_import::run::PROVENANCE_FILE).is_file() {
            let before = plan.installs.len();
            plan.installs.retain(|p| p.replaces.is_none());
            if plan.installs.len() != before {
                notes.push(format!("{} update(s) of imported mods left out", before - plan.installs.len()));
            }
        }
        Ok((plan, notes))
    }

    pub fn apply_plan(&self, inst: &Instance, plan: &Plan, cancel: &AtomicBool, progress: &(dyn Fn(Progress) + Sync)) -> Result<apply::ApplyReport, String> {
        apply::execute(&self.http, &inst.dirs, &inst.dirs.manifest_file(), plan, cancel, progress).map_err(|e| e.to_string())
    }

    /// Keeps the Vesper client jar in an existing instance at the version this launcher carries:
    /// an older copy is replaced (never two Vesper jars side by side); a removed or turned-off one is
    /// left alone, a newer hand-placed one is kept. Returns a note for the log when something changed.
    pub fn ensure_client_current(inst: &Instance) -> Option<String> {
        let (name, bytes) = embedded_client()?;
        let r = apply::update_local_mod(&inst.dirs, &inst.dirs.manifest_file(), bytes, name, "Vesper", "vesper");
        match r {
            Ok(apply::LocalUpdate::Updated { from, to }) => Some(format!("Vesper client updated {} -> {to}", from.join(", "))),
            Ok(apply::LocalUpdate::NewerKept(v)) => Some(format!("Vesper client {v} kept (newer than the launcher's)")),
            Ok(_) => None,
            Err(e) => Some(format!("Vesper client update skipped: {e}")),
        }
    }

    pub fn mark_template_done(inst: &Instance) {
        let _ = std::fs::write(inst.dirs.root.join(TEMPLATE_MARKER), b"1");
    }

    /// Installs the game files for an instance; pins the loader version on first use.
    pub fn prepare(&self, inst: &mut Instance, cancel: &AtomicBool, on: &(dyn Fn(Step, Progress) + Sync)) -> Result<Prepared, String> {
        let installer = Installer {
            http: &self.http,
            dirs: &self.dirs,
            platform: Platform::current(),
            concurrency: self.settings.download_concurrency as usize,
            cancel,
        };
        let loader = match inst.config.loader {
            LoaderKind::Vanilla => Loader::Vanilla,
            LoaderKind::Fabric => Loader::Fabric { version: inst.config.loader_version.clone() },
        };
        let java = inst.config.java_override();
        let prepared = installer.prepare(&inst.config.game_version, &loader, java.as_deref(), on).map_err(|e| e.to_string())?;
        if inst.config.loader_version.is_none() && prepared.loader_version.is_some() {
            inst.config.loader_version = prepared.loader_version.clone();
            let _ = inst.save();
        }
        Ok(prepared)
    }

    pub fn launch_command(&self, inst: &Instance, prepared: &Prepared, auth: LaunchAuth, quick_join: Option<String>) -> Result<LaunchCommand, String> {
        let cfg = &inst.config;
        let opts = LaunchOptions {
            java: prepared.java.clone(),
            max_memory_mb: cfg.memory_mb.max(512),
            min_memory_mb: cfg.min_memory_mb,
            extra_jvm_args: cfg.effective_jvm_args(),
            extra_game_args: cfg.game_args.clone(),
            fullscreen: cfg.fullscreen,
            resolution: match (cfg.width, cfg.height) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
                _ => None,
            },
            quick_play_server: quick_join,
            ..Default::default()
        };
        std::fs::create_dir_all(inst.dirs.natives()).map_err(|e| e.to_string())?;
        vesper_core::launch::build(&prepared.version, &Platform::current(), &self.dirs, &inst.dirs, auth, &opts).map_err(|e| e.to_string())
    }
}

/// The secure store for Microsoft sign-ins (probed once per process; see `vesper_auth::store`).
pub fn secret_store(root: &Path) -> Arc<dyn SecretStore> {
    static STORE: OnceLock<Arc<dyn SecretStore>> = OnceLock::new();
    STORE.get_or_init(|| Arc::from(vesper_auth::store::open_default(root))).clone()
}

/// Vesper's Microsoft sign-in client, or `NotConfigured` when neither the build nor settings.json
/// has a client id.
pub fn msa_client(settings: &Settings) -> Result<Msa<UreqTransport>, MsaError> {
    match msa::client_id(&settings.msa_client_id) {
        None => Err(MsaError::NotConfigured),
        Some(Err(e)) => Err(e),
        Some(Ok((id, _))) => Ok(Msa::new(UreqTransport::default(), Endpoints::live(), id)),
    }
}

/// "Title. What to do" in the UI language.
pub fn msa_message(e: &MsaError) -> String {
    let m = e.user_message(crate::i18n::is_turkish());
    format!("{}. {}", m.title, m.body)
}

/// The account Play uses (Accounts page selection): a Microsoft account (silent refresh when the
/// token has < 10 min left) or the Modrinth App account. `on` gets progress lines for the UI.
pub fn account_for_play(engine: &Engine, on: &dyn Fn(String)) -> Result<Account, String> {
    let root = &engine.dirs.root;
    let reg = Registry::load(root);
    match reg.active_entry() {
        Some(e) if e.source == accounts::Source::Microsoft => {
            let client = msa_client(&engine.settings).ok();
            let store = secret_store(root);
            accounts::launch_microsoft(root, store.as_ref(), client.as_ref(), &e.uuid, vesper_core::now_unix(), false, &|step| {
                on(match step {
                    LaunchStep::UsingStoredToken => crate::tf!("Signed in as {}", "{} olarak giriş yapıldı", e.name),
                    LaunchStep::RefreshingMicrosoft => crate::i18n::t("Renewing the Microsoft sign-in", "Microsoft girişi yenileniyor").into(),
                    LaunchStep::SigningInToXbox => crate::i18n::t("Signing in to Xbox Live and Minecraft", "Xbox Live ve Minecraft'a giriş yapılıyor").into(),
                })
            })
            .map_err(|err| msa_message(&err))
        }
        Some(_) => modrinth_for_play(engine.settings.auto_refresh_login, &|stage| {
            on(match stage {
                Stage::ClosingRunningApp => crate::i18n::t("Restarting the Modrinth App to renew your login", "Girişi yenilemek için Modrinth App yeniden başlatılıyor").to_string(),
                Stage::StartingApp => crate::i18n::t("Opening the Modrinth App minimised to renew your login", "Girişi yenilemek için Modrinth App küçültülmüş açılıyor").to_string(),
                Stage::Waiting { waited_secs } => crate::tf!("Waiting for the Modrinth App to renew the login ({} s)", "Modrinth App'in girişi yenilemesi bekleniyor ({} sn)", waited_secs),
                Stage::ClosingApp => crate::i18n::t("Login renewed, closing the Modrinth App", "Giriş yenilendi, Modrinth App kapatılıyor").to_string(),
            })
        }),
        None => Err(crate::i18n::t("No account is selected. Add one on the Accounts page.", "Seçili hesap yok. Hesaplar sayfasından bir hesap ekle.").into()),
    }
}

/// Reads the Modrinth App login; refreshes it through the Modrinth App when needed and allowed.
pub fn modrinth_for_play(auto_refresh: bool, on: &dyn Fn(Stage)) -> Result<Account, String> {
    let src = ModrinthAppSource::discover().map_err(|e| e.to_string())?;
    let acc = src.active_account().map_err(|e| e.to_string())?;
    let now = vesper_core::now_unix();
    match acc {
        Some(a) if !refresh::needs_refresh(&a, now) => Ok(a),
        Some(a) if !auto_refresh => {
            if a.freshness(now).can_launch() {
                Ok(a)
            } else {
                Err(crate::i18n::t(
                    "Your login has run out. Turn on automatic refresh in Settings or open the Modrinth App once.",
                    "Girişin süresi doldu. Ayarlar'da otomatik yenilemeyi aç ya da Modrinth App'i bir kez aç.",
                )
                .into())
            }
        }
        Some(a) => {
            let app = ModrinthApp::discover().ok_or_else(|| {
                crate::i18n::t(
                    "The Modrinth App is not installed, so the login cannot be refreshed.",
                    "Modrinth App kurulu değil, giriş yenilenemiyor.",
                )
                .to_string()
            })?;
            match refresh::refresh_with(&src, &app, &vesper_core::now_unix, std::time::Duration::from_secs(60), std::time::Duration::from_secs(1), on) {
                Ok(fresh) => Ok(fresh),
                // Still usable for a little while: play, but say so.
                Err(_) if a.freshness(vesper_core::now_unix()).can_launch() => Ok(a),
                Err(e) => Err(crate::tf!(
                    "Could not refresh the login ({}). Open the Modrinth App, check you are signed in, then press Play again.",
                    "Giriş yenilenemedi ({}). Modrinth App'i açıp giriş yaptığını kontrol et, sonra tekrar Oyna'ya bas.",
                    e
                )),
            }
        }
        None => Err(crate::i18n::t(
            "No Minecraft account is selected in the Modrinth App. Sign in there once.",
            "Modrinth App'te seçili Minecraft hesabı yok. Orada bir kez giriş yap.",
        )
        .into()),
    }
}

/// Offline account for automated tests (singleplayer only; never used by the window).
pub fn offline_auth(name: &str) -> LaunchAuth {
    // Same UUID scheme as vanilla's offline players: md5-based v3 of "OfflinePlayer:<name>".
    let digest = md5_like(format!("OfflinePlayer:{name}").as_bytes());
    LaunchAuth {
        username: name.into(),
        uuid: digest,
        xuid: None,
        access_token: AccessToken::new("0".into()),
    }
}

/// A stable 32-hex-digit id from a name (sha1-based; offline servers do not check it).
fn md5_like(bytes: &[u8]) -> String {
    let h = vesper_core::sha1_hex(bytes);
    let mut s: Vec<char> = h[..32].chars().collect();
    s[12] = '3';
    s.into_iter().collect()
}

pub fn game_log_path(dirs: &VesperDirs, inst: &Instance) -> PathBuf {
    dirs.logs().join(format!("{}-{}.log", vesper_core::paths::sanitize(&inst.id), vesper_core::now_unix()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_instances_take_launcher_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.default_memory_mb = 6144;
        s.default_jvm_args = "-XX:+UseG1GC -XX:+UseCompactObjectHeaders".into();
        let e = Engine::new(VesperDirs::at(dir.path()), s);
        let cfg = e.new_config("X");
        assert_eq!(cfg.memory_mb, 6144);
        assert_eq!(cfg.effective_jvm_args(), vec!["-XX:+UseG1GC".to_string()]);
        e.ensure_default_instance().unwrap();
        e.ensure_default_instance().unwrap();
        let list = e.store().list();
        assert_eq!(list.len(), 1, "exactly one default instance");
        assert_eq!(list[0].config.name, "Vesper");
        assert_eq!(list[0].config.game_version, "1.21.11");
        assert!(!Engine::template_done(&list[0]));
    }

    #[test]
    fn offline_auth_is_stable() {
        let a = offline_auth("VesperCI");
        assert_eq!(a.uuid.len(), 32);
        assert_eq!(a.uuid, offline_auth("VesperCI").uuid);
    }
}
