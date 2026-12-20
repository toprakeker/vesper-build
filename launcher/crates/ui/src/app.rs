//! The window's controller: owns the launcher state on the UI thread, runs network/disk work on
//! worker threads and pushes results back with `invoke_from_event_loop`.

use crate::engine::Engine;
use crate::i18n::{self, t};
use crate::{AppWindow, InstanceData, Launcher, Theme, images, tf};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use vesper_core::instance::Instance;
use vesper_core::paths::VesperDirs;
use vesper_core::run::GameHandle;
use vesper_core::settings::{ACCENTS, Settings, parse_hex_colour};
use vesper_mods::api::{SearchHit, Version};
use vesper_mods::apply::Update;
use vesper_mods::manifest::Manifest;
use vesper_mods::presets::PresetItem;
use vesper_mods::resolve::{Plan, Request};

/// What the open dialog's confirm button does.
#[derive(Debug, Clone)]
pub enum DialogAction {
    Create,
    Rename,
    Duplicate,
    Delete,
    RemoveOrphans(Vec<String>),
    ChangeVersion(String),
    ImportPack,
    RemoveAccount(String),
    Info,
}

/// Where an install review came from (what happens after it is applied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewOrigin {
    Browser,
    Updates,
    Onboarding,
}

pub struct PendingReview {
    pub instance_id: String,
    pub requests: Vec<Request>,
    pub plan: Option<Plan>,
    pub accepted_optional: std::collections::HashSet<String>,
    pub origin: ReviewOrigin,
}

pub struct RunningGame {
    pub handle: GameHandle,
    pub instance_id: String,
    pub started: i64,
}

pub struct State {
    pub engine: Engine,
    pub instances: Vec<Instance>,
    pub selected: usize,
    pub manifest: Manifest,
    pub updates: HashMap<String, Update>,
    pub icons: HashMap<String, Image>,
    pub browse_hits: Vec<SearchHit>,
    pub browse_seq: u64,
    pub versions: Vec<Version>,
    pub review: Option<PendingReview>,
    pub presets: Vec<PresetItem>,
    pub preset_selected: Vec<bool>,
    pub game: Option<RunningGame>,
    /// (line, level) of the current/last game session or the loaded log file.
    pub log: Vec<(String, i32)>,
    pub dialog: Option<DialogAction>,
    pub crash_report: Option<std::path::PathBuf>,
    pub crash_culprit: Option<String>,
    pub cancel: Option<Arc<AtomicBool>>,
    /// Play continues after the onboarding picker closes.
    pub play_after_onboarding: bool,
    pub quick_join_pending: Option<String>,
    pub pending_lines: Arc<Mutex<Vec<String>>>,
    /// The "import from another launcher" modal, while open.
    pub import: Option<crate::import::ImportSession>,
    /// The Microsoft sign-in dialog's running sign-in.
    pub msa: Option<crate::account::MsaSession>,
    pub msa_seq: u64,
}

pub type Shared = Rc<RefCell<State>>;

thread_local! {
    pub static TOAST_TIMER: slint::Timer = slint::Timer::default();
    pub static SEARCH_TIMER: slint::Timer = slint::Timer::default();
    pub static LOG_TIMER: slint::Timer = slint::Timer::default();
}

#[cfg(test)]
mod error_tests {
    use super::explain_error;

    #[test]
    fn raw_errors_become_sentences() {
        crate::i18n::set_language_for_test(false);
        assert!(explain_error("http error for https://api.modrinth.com/v2/search: io: connection refused").starts_with("Could not reach Modrinth"));
        assert!(explain_error("http error for https://piston-meta.mojang.com/x.json: http status: 503").contains("Mojang is having problems right now (error 503)"));
        assert!(explain_error("file error: /x/y: No space left on device (os error 28)").starts_with("The disk is full"));
        assert!(explain_error("file error: /home/a/instances: Permission denied (os error 13)").contains("/home/a/instances"));
        assert_eq!(explain_error("Close the game first."), "Close the game first.");
    }
}

pub fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

pub fn strings(v: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// Which service a URL belongs to, in words a player knows.
fn service_of(url: &str) -> String {
    let host = url.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_string();
    let named = [
        ("modrinth.com", "Modrinth"),
        ("mojang.com", "Mojang"),
        ("minecraft.net", "Mojang"),
        ("fabricmc.net", "Fabric"),
        ("adoptium.net", "Adoptium (Java)"),
        ("microsoftonline.com", "Microsoft"),
        ("xboxlive.com", "Xbox Live"),
        ("minecraftservices.com", "Minecraft"),
        ("github.com", "GitHub"),
        ("mclo.gs", "mclo.gs"),
    ];
    named.iter().find(|(h, _)| host.ends_with(h)).map(|(_, n)| n.to_string()).unwrap_or(host)
}

/// Turns a raw error (`http error for <url>: ...`, `file error: ...`) into a sentence a player can act
/// on. Text that is already friendly comes back unchanged.
pub fn explain_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if let Some(rest) = raw.find("http error for ").map(|i| &raw[i + "http error for ".len()..]) {
        let (url, msg) = rest.split_once(": ").unwrap_or((rest, ""));
        let svc = service_of(url);
        let m = msg.to_ascii_lowercase();
        let status = m.split(|c: char| !c.is_ascii_digit()).find(|w| w.len() == 3).and_then(|w| w.parse::<u16>().ok());
        return match status {
            Some(429) => tf!("{} is busy (too many requests). Wait a minute and try again.", "{} şu an çok meşgul (çok fazla istek). Bir dakika bekleyip tekrar dene.", svc),
            Some(s) if s >= 500 => tf!("{} is having problems right now (error {}). Try again in a few minutes.", "{} şu an sorun yaşıyor (hata {}). Birkaç dakika sonra tekrar dene.", svc, s),
            Some(404) => tf!("{} does not have this file any more (error 404).", "{} bu dosyayı artık sunmuyor (hata 404).", svc),
            Some(s) if (400..500).contains(&s) => tf!("{} refused the request (error {}).", "{} isteği reddetti (hata {}).", svc, s),
            _ => tf!("Could not reach {}. Check your internet connection and try again.", "{} sunucusuna ulaşılamadı. İnternet bağlantını kontrol edip tekrar dene.", svc),
        };
    }
    if lower.contains("no space left") || lower.contains("os error 28") || lower.contains("os error 112") || lower.contains("not enough space") {
        return t("The disk is full. Free some space and try again.", "Disk dolu. Biraz yer açıp tekrar dene.").into();
    }
    if lower.contains("permission denied") || lower.contains("access is denied") || lower.contains("os error 13") || lower.contains("os error 5)") || lower.contains("read-only file system") {
        let path = raw.split(": ").nth(1).filter(|p| p.contains('/') || p.contains('\\')).unwrap_or("");
        return if path.is_empty() {
            t("Vesper is not allowed to write there. Check the folder's permissions.", "Vesper oraya yazamıyor. Klasör izinlerini kontrol et.").into()
        } else {
            tf!("Vesper is not allowed to write to {}. Check the folder's permissions or pick another folder in Settings.", "Vesper {} konumuna yazamıyor. Klasör izinlerini kontrol et ya da Ayarlar'dan başka bir klasör seç.", path)
        };
    }
    if lower.contains("sha1 mismatch") || lower.contains("checksum mismatch") {
        return t("A download arrived damaged. Try again; Vesper downloads it fresh.", "Bir indirme bozuk geldi. Tekrar dene; Vesper dosyayı yeniden indirir.").into();
    }
    if let Some(rest) = raw.find("file error: ").map(|i| &raw[i + "file error: ".len()..]) {
        return tf!("Could not read or write a file: {}", "Bir dosya okunamadı ya da yazılamadı: {}", rest);
    }
    raw.to_string()
}

/// Shows a toast (0 success, 1 warning, 2 info) for a few seconds.
pub fn toast(app: &AppWindow, kind: i32, title: &str, body: &str) {
    let body = if kind == 1 { explain_error(body) } else { body.to_string() };
    app.set_toast_kind(kind);
    app.set_toast_title(ss(title));
    app.set_toast_body(ss(body));
    app.set_toast_visible(true);
    let weak = app.as_weak();
    TOAST_TIMER.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(if kind == 1 { 8 } else { 5 }), move || {
            if let Some(app) = weak.upgrade() {
                app.set_toast_visible(false);
            }
        })
    });
}

/// Runs `work` on a worker thread and `done` with its result on the UI thread.
pub fn spawn<T: Send + 'static>(
    weak: &Weak<AppWindow>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&AppWindow, T) + Send + 'static,
) {
    let weak = weak.clone();
    std::thread::spawn(move || {
        let r = work();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = weak.upgrade() {
                done(&app, r);
            }
        });
    });
}

/// Posts a closure to the UI thread from a worker.
pub fn post(weak: &Weak<AppWindow>, f: impl FnOnce(&AppWindow) + Send + 'static) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = weak.upgrade() {
            f(&app);
        }
    });
}

pub fn set_busy(app: &AppWindow, title: &str, detail: &str, progress: f32, cancellable: bool) {
    let l = app.global::<Launcher>();
    l.set_busy(true);
    l.set_busy_title(ss(title));
    l.set_busy_detail(ss(detail));
    l.set_busy_progress(progress);
    l.set_busy_cancellable(cancellable);
}

pub fn clear_busy(app: &AppWindow) {
    let l = app.global::<Launcher>();
    l.set_busy(false);
    l.set_busy_progress(0.0);
    app.set_launching(false);
    app.set_launch_progress(0.0);
}

impl State {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            instances: Vec::new(),
            selected: 0,
            manifest: Manifest::default(),
            updates: HashMap::new(),
            icons: HashMap::new(),
            browse_hits: Vec::new(),
            browse_seq: 0,
            versions: Vec::new(),
            review: None,
            presets: Vec::new(),
            preset_selected: Vec::new(),
            game: None,
            log: Vec::new(),
            dialog: None,
            crash_report: None,
            crash_culprit: None,
            cancel: None,
            play_after_onboarding: false,
            quick_join_pending: None,
            pending_lines: Arc::new(Mutex::new(Vec::new())),
            import: None,
            msa: None,
            msa_seq: 0,
        }
    }

    pub fn dirs(&self) -> &VesperDirs {
        &self.engine.dirs
    }

    pub fn current(&self) -> Option<&Instance> {
        self.instances.get(self.selected)
    }

    pub fn current_mut(&mut self) -> Option<&mut Instance> {
        self.instances.get_mut(self.selected)
    }

    pub fn reload_instances(&mut self) {
        let keep = self.current().map(|i| i.id.clone()).or_else(|| Some(self.engine.settings.selected_instance.clone()));
        self.instances = self.engine.store().list();
        self.selected = keep.and_then(|id| self.instances.iter().position(|i| i.id == id)).unwrap_or(0);
    }

    pub fn save_settings(&self) {
        let _ = self.engine.settings.save(&self.engine.dirs);
    }
}

pub fn instance_data(inst: &Instance, running: bool) -> InstanceData {
    let cover = Some(inst.config.art.as_str()).filter(|a| a.contains('/') || a.contains('\\')).map(std::path::Path::new);
    let (art, backdrop) = images::art_pair(&inst.config.art, cover);
    let mods = std::fs::read_dir(inst.dirs.mods())
        .map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".jar")).count())
        .unwrap_or(0);
    let cfg = &inst.config;
    InstanceData {
        id: ss(&inst.id),
        name: ss(&cfg.name),
        version: ss(&cfg.game_version),
        loader: ss(cfg.loader.label()),
        loader_version: ss(cfg.loader_version.clone().unwrap_or_default()),
        subtitle: ss(if cfg.subtitle.is_empty() {
            tf!("{} · {} mods", "{} · {} mod", format!("{} {}", cfg.loader.label(), cfg.game_version), mods)
        } else {
            cfg.subtitle.clone()
        }),
        description: ss(&cfg.subtitle),
        art,
        backdrop,
        mods: mods as i32,
        memory: ss(format!("{:.1} GB", cfg.memory_mb as f32 / 1024.0).replace(".0 GB", " GB")),
        last_played: ss(i18n::ago(cfg.last_played)),
        playtime: ss(if cfg.playtime_secs == 0 { "—".to_string() } else { i18n::duration(cfg.playtime_secs as i64) }),
        running,
    }
}

/// Pushes the instance list, selection and the selected instance's settings fields to the UI.
pub fn push_instances(app: &AppWindow, st: &State) {
    let l = app.global::<Launcher>();
    let running = st.game.as_ref().map(|g| g.instance_id.clone());
    let data: Vec<InstanceData> = st.instances.iter().map(|i| instance_data(i, running.as_deref() == Some(&i.id))).collect();
    l.set_instances(ModelRc::new(VecModel::from(data)));
    l.set_selected(st.selected as i32);
    if let Some(inst) = st.current() {
        let cfg = &inst.config;
        l.set_i_name(ss(&cfg.name));
        l.set_i_subtitle(ss(&cfg.subtitle));
        let custom = cfg.art.contains('/') || cfg.art.contains('\\');
        l.set_i_art(if custom { 0 } else { images::art_index(&cfg.art) });
        l.set_i_cover(ss(if custom { cfg.art.clone() } else { String::new() }));
        l.set_i_version(ss(&cfg.game_version));
        l.set_i_loader_version(ss(cfg.loader_version.clone().unwrap_or_default()));
        l.set_i_memory(cfg.memory_mb as i32);
        l.set_i_jvm(ss(vesper_core::instance::join_args(&cfg.jvm_args)));
        l.set_i_game_args(ss(vesper_core::instance::join_args(&cfg.game_args)));
        l.set_i_java(ss(cfg.java_path.clone().unwrap_or_default()));
        l.set_i_java_missing(cfg.java_path.as_deref().is_some_and(|p| !p.trim().is_empty() && !std::path::Path::new(p.trim()).is_file()));
        l.set_i_width(ss(cfg.width.map(|w| w.to_string()).unwrap_or_default()));
        l.set_i_height(ss(cfg.height.map(|w| w.to_string()).unwrap_or_default()));
        l.set_i_fullscreen(cfg.fullscreen);
        l.set_i_env(ss(cfg.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n")));
        l.set_i_pre(ss(&cfg.pre_launch));
        l.set_i_post(ss(&cfg.post_exit));
        l.set_i_quick_join(ss(cfg.quick_join.clone().unwrap_or_default()));
        l.set_quick_join(ss(cfg.quick_join.clone().unwrap_or_default()));
        l.set_i_dir(ss(crate::breakable_path(&inst.dirs.game().display().to_string())));
        app.set_instance_dir(ss(crate::breakable_path(&inst.dirs.game().display().to_string())));
        let versions: Vec<String> = (0..l.get_game_versions().row_count()).filter_map(|i| l.get_game_versions().row_data(i)).map(|s| s.to_string()).collect();
        l.set_game_version_index(versions.iter().position(|v| v == &cfg.game_version).map(|i| i as i32).unwrap_or(-1));
    }
}

/// Settings -> UI fields, theme and language.
pub fn push_settings(app: &AppWindow, s: &Settings) {
    let l = app.global::<Launcher>();
    l.set_s_language(if s.language == "en" { 1 } else { 0 });
    let accent_idx = ACCENTS.iter().position(|(_, hex)| hex.eq_ignore_ascii_case(&s.accent)).unwrap_or(0);
    l.set_s_accent(accent_idx as i32);
    l.set_accents(ModelRc::new(VecModel::from(
        ACCENTS
            .iter()
            .filter_map(|(_, hex)| parse_hex_colour(hex))
            .map(|(r, g, b)| slint::Color::from_rgb_u8(r, g, b))
            .collect::<Vec<_>>(),
    )));
    l.set_s_launch_behaviour(s.launch_behaviour.index());
    l.set_s_reopen(s.reopen_on_exit);
    l.set_s_start_with_os(s.start_with_os);
    l.set_s_check_updates(s.check_updates);
    l.set_s_channel(if s.update_channel == "beta" { 1 } else { 0 });
    l.set_s_default_memory(s.default_memory_mb as i32);
    l.set_s_default_jvm(ss(&s.default_jvm_args));
    l.set_s_default_java(ss(&s.default_java));
    l.set_s_concurrency(s.download_concurrency as i32);
    l.set_s_cache_dir(ss(&s.cache_dir));
    l.set_s_instances_dir(ss(&s.instances_dir));
    l.set_s_animations(s.animations);
    l.set_s_reduce_motion(s.reduce_motion);
    l.set_s_discord(s.discord_presence);
    l.set_s_open_log(s.open_log_on_launch);
    apply_look(app, s);
}

pub fn apply_look(app: &AppWindow, s: &Settings) {
    i18n::set_language(&s.language);
    if let Some((r, g, b)) = parse_hex_colour(&s.accent) {
        app.global::<Theme>().set_accent(slint::Color::from_rgb_u8(r, g, b));
    }
    app.global::<Theme>().set_motion(if s.animations && !s.reduce_motion { 1.0 } else { 0.0 });
    app.set_reduce_motion(s.reduce_motion || !s.animations);
}

/// UI fields -> Settings.
pub fn read_settings(app: &AppWindow, s: &mut Settings) {
    let l = app.global::<Launcher>();
    s.language = if l.get_s_language() == 1 { "en".into() } else { "tr".into() };
    s.accent = ACCENTS.get(l.get_s_accent().max(0) as usize).map(|(_, h)| h.to_string()).unwrap_or_else(|| s.accent.clone());
    s.launch_behaviour = vesper_core::settings::LaunchBehaviour::from_index(l.get_s_launch_behaviour());
    s.reopen_on_exit = l.get_s_reopen();
    s.start_with_os = l.get_s_start_with_os();
    s.check_updates = l.get_s_check_updates();
    s.update_channel = if l.get_s_channel() == 1 { "beta".into() } else { "stable".into() };
    s.default_memory_mb = l.get_s_default_memory().max(1024) as u32;
    s.default_jvm_args = l.get_s_default_jvm().to_string();
    s.default_java = l.get_s_default_java().to_string();
    s.download_concurrency = l.get_s_concurrency().clamp(1, 16) as u32;
    s.cache_dir = l.get_s_cache_dir().to_string();
    s.instances_dir = l.get_s_instances_dir().to_string();
    s.animations = l.get_s_animations();
    s.reduce_motion = l.get_s_reduce_motion();
    s.discord_presence = l.get_s_discord();
    s.open_log_on_launch = l.get_s_open_log();
}

/// Keywords for each settings section, used by the settings search.
pub fn settings_keywords() -> [&'static str; 12] {
    [
        "general genel language dil accent renk color theme tema animation animasyon motion hareket shortcut kısayol",
        "launch başlat minimise küçült close kapat reopen log discord start computer bilgisayar",
        "account hesap login giriş modrinth microsoft xbox sign in refresh yenile token",
        "java runtime memory bellek ram jvm argument",
        "download indirme cache önbellek folder klasör storage depolama instances data veri import içe aktar launcher prism curseforge modrinth oneclient",
        "update güncelleme channel kanal beta stable version sürüm",
        "about hakkında licence lisans open source",
        "profile profil name ad subtitle cover kapak art image resim server sunucu quick join folder duplicate export delete sil import keybind tuş ayar settings",
        "version sürüm minecraft fabric loader",
        "memory bellek ram jvm java argument",
        "window pencere resolution çözünürlük fullscreen tam ekran width height",
        "advanced gelişmiş game argument environment ortam hook before after komut",
    ]
}

/// Lower case that also folds Turkish capitals: `to_lowercase` turns "İ" into "i̇" (i + combining
/// dot), so "İndirme" never matched "indirme"; dotless ı and I count as i.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            'İ' | 'I' | 'ı' => vec!['i'],
            c => c.to_lowercase().collect(),
        })
        .filter(|c| *c != '\u{307}')
        .collect()
}

pub fn settings_matches(query: &str) -> Vec<bool> {
    let q = fold(query.trim());
    let labels_en = [
        "General", "Launching", "Account", "Java", "Downloads & storage", "Updates", "About", "Profile", "Version", "Memory & Java",
        "Game window", "Advanced",
    ];
    // A word matches a keyword it starts with, or that it extends ("güncellemeler" -> "güncelleme",
    // "updates" -> "update"), so plurals and suffixes still find the section.
    let word_hits = |words: &str, w: &str| words.split_whitespace().any(|k| k.contains(w) || (k.chars().count() >= 4 && w.starts_with(k)));
    settings_keywords()
        .iter()
        .zip(labels_en)
        .map(|(k, l)| {
            let k = fold(k);
            let l = fold(l);
            q.is_empty() || k.contains(&q) || l.contains(&q) || q.split_whitespace().all(|w| word_hits(&k, w) || word_hits(&l, w))
        })
        .collect()
}

pub fn bools(v: Vec<bool>) -> ModelRc<bool> {
    ModelRc::new(VecModel::from(v))
}

#[allow(dead_code)]
pub fn msg_working() -> &'static str {
    t("Working", "Çalışıyor")
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_search() {
        let m = super::settings_matches("ram");
        assert!(m[3] && m[9]);
        assert!(!m[6]);
        assert!(super::settings_matches("").iter().all(|b| *b));
        assert!(super::settings_matches("dil")[0]);
        // Turkish capitals and plurals.
        assert!(super::settings_matches("İndirme")[4]);
        assert!(super::settings_matches("Güncellemeler")[5]);
        assert!(super::settings_matches("JAVA")[3]);
        assert!(!super::settings_matches("zzzz").iter().any(|b| *b));
    }
}
