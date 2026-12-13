//! "Import from another launcher": the modal's controller. Detection, scanning and the Modrinth
//! lookup run on worker threads (vesper-import); results come back with `invoke_from_event_loop`.

use crate::app::{self, Shared, ss, strings, toast};
use crate::engine::Engine;
use crate::i18n::{self, t};
use crate::{AppWindow, ImportLauncher, ImportRow, ImportSource, Launcher, tf};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vesper_import::detect::{self, Locations};
use vesper_import::options::{self as mcopts, Group};
use vesper_import::run::{self, ImportOptions, SettingsChoice};
use vesper_import::scan::{self, Category, ImportPlan, Warning};
use vesper_import::{DetectedLauncher, ImportError, LauncherKind, SourceInstance, SourceNote, Unsupported};

/// What a review row stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKey {
    Category(Category),
    Group(Group),
    ModConfigs,
}

#[derive(Default)]
pub struct ImportSession {
    pub launchers: Vec<DetectedLauncher>,
    pub launcher: usize,
    pub plan: Option<ImportPlan>,
    pub picked: HashSet<Category>,
    pub groups: HashSet<Group>,
    pub mod_configs: bool,
    pub rows: Vec<RowKey>,
    /// 0 new instance, 1 settings only.
    pub mode: i32,
    /// Settings-only target (instance id) and its name.
    pub target: Option<(String, String)>,
    pub cancel: Option<Arc<AtomicBool>>,
    /// Bumped on every pick/scan so late worker results are dropped.
    pub seq: u64,
}

impl ImportSession {
    fn sources(&self) -> &[SourceInstance] {
        self.launchers.get(self.launcher).map(|l| l.instances.as_slice()).unwrap_or(&[])
    }
}

fn launcher_label(k: LauncherKind) -> String {
    match k {
        LauncherKind::Folder => t("Folder", "Klasör").into(),
        other => other.label().into(),
    }
}

pub fn unsupported_text(u: &Unsupported) -> String {
    match u {
        Unsupported::UnknownVersion => t("Minecraft version unknown", "Minecraft sürümü bilinmiyor").into(),
        Unsupported::Loader(l) => tf!("{} does not run in Vesper (Fabric and vanilla only)", "{} Vesper'de çalışmaz (yalnızca Fabric ve vanilla)", l),
        Unsupported::LegacyFabric(v) => tf!("Fabric on {} needs Legacy Fabric", "{} için Fabric, Legacy Fabric gerektirir", v),
    }
}

fn source_detail(s: &SourceInstance) -> String {
    let what = match &s.game_version {
        Some(v) => format!("{} {v}", s.loader.label()),
        None => t("Unknown version", "Bilinmeyen sürüm").into(),
    };
    let mods = s.mod_count();
    let mut out = tf!("{} · {} mods", "{} · {} mod", what, mods);
    // Modrinth App display names often differ from the folder ("1.21.11" in folder "Midnight").
    let folder = s.game_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if s.launcher == LauncherKind::ModrinthApp && !folder.is_empty() && folder != s.name {
        out.push_str(&tf!(" · folder {}", " · klasör {}", folder));
    }
    if s.last_played.is_some() {
        out.push_str(" · ");
        out.push_str(&i18n::ago(s.last_played));
    }
    out
}

fn warning_text(w: &Warning) -> String {
    match w {
        Warning::LookupFailed(e) => tf!("Modrinth could not be reached ({}); every mod comes over as a local file.", "Modrinth'e ulaşılamadı ({}); bütün modlar yerel dosya olarak gelir.", e),
        Warning::DuplicateProject { title, file } => tf!("{} is there twice; {} stays a local file.", "{} iki kez var; {} yerel dosya olarak kalır.", title, file),
        Warning::OtherGameVersion(list) => {
            let shown: Vec<&str> = list.iter().take(6).map(String::as_str).collect();
            let more = if list.len() > 6 { format!(" +{}", list.len() - 6) } else { String::new() };
            tf!("Built for another Minecraft version: {}{}", "Başka bir Minecraft sürümü için: {}{}", shown.join(", "), more)
        }
        Warning::SecretsSkipped(n) => tf!("{} files that may hold logins are left out.", "Giriş bilgisi tutabilecek {} dosya dışarıda bırakıldı.", n),
        Warning::LinkFailed(d) => tf!("{} could not be linked and was copied instead.", "{} bağlanamadı, kopyalandı.", d),
    }
}

fn note_text(n: &SourceNote) -> String {
    match n {
        SourceNote::OptiFine => t("OptiFine is not carried over; Sodium and Iris do its job on Fabric.", "OptiFine taşınmaz; Fabric'te bu işi Sodium ve Iris yapar.").into(),
        SourceNote::Latest(v) => tf!("Follows the latest release: imported as {}.", "En son sürümü izliyor: {} olarak alınır.", v),
    }
}

fn session<R>(shared: &Shared, f: impl FnOnce(&mut ImportSession) -> R) -> Option<R> {
    let mut st = shared.borrow_mut();
    st.import.as_mut().map(f)
}

// ---- Opening and the list ----

pub fn open(app: &AppWindow, shared: &Shared, mode: i32) {
    let l = app.global::<Launcher>();
    if l.get_import_open() && l.get_import_step() == 2 {
        return;
    }
    // From the first-launch picker: close it without starting the game (it shows again next Play).
    if l.get_onboarding_open() {
        l.set_onboarding_open(false);
        shared.borrow_mut().play_after_onboarding = false;
    }
    let target = shared.borrow().current().map(|i| (i.id.clone(), i.config.name.clone()));
    let mut sess = ImportSession { mode, target: target.clone(), seq: 1, ..Default::default() };
    sess.groups = [Group::Keybinds, Group::Video, Group::Sound].into_iter().collect();
    sess.mod_configs = true;
    shared.borrow_mut().import = Some(sess);
    l.set_import_mode(mode);
    l.set_import_target(ss(target.map(|t| t.1).unwrap_or_default()));
    l.set_import_step(0);
    l.set_import_error(ss(""));
    l.set_import_launchers(ModelRc::new(VecModel::from(Vec::<ImportLauncher>::new())));
    l.set_import_sources(ModelRc::new(VecModel::from(Vec::<ImportSource>::new())));
    l.set_import_loading(true);
    l.set_import_open(true);
    let shared2 = crate::UiShared;
    app::spawn(&app.as_weak(), || detect::detect_all(&Locations::current()), move |app, found| {
        let Some(()) = session(&shared2, |s| {
            // Start on the first launcher that has something to import.
            s.launcher = found.iter().position(|l| !l.instances.is_empty()).unwrap_or(0);
            s.launchers = found;
        }) else { return };
        app.global::<Launcher>().set_import_loading(false);
        push_lists(app, &shared2.borrow().import);
    });
}

pub fn push_lists(app: &AppWindow, sess: &Option<ImportSession>) {
    let Some(s) = sess else { return };
    let l = app.global::<Launcher>();
    let launchers: Vec<ImportLauncher> = s
        .launchers
        .iter()
        .map(|d| ImportLauncher {
            name: ss(if d.kind == LauncherKind::Folder { d.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| launcher_label(d.kind)) } else { launcher_label(d.kind) }),
            detail: ss(count_text(d.instances.len(), "instance", "instances", "profil")),
            count: d.instances.len() as i32,
        })
        .collect();
    l.set_import_launchers(ModelRc::new(VecModel::from(launchers)));
    l.set_import_launcher(s.launcher as i32);
    let sources: Vec<ImportSource> = s
        .sources()
        .iter()
        .map(|src| {
            let un = src.unsupported();
            ImportSource {
                name: ss(&src.name),
                detail: ss(source_detail(src)),
                note: ss(un.as_ref().map(unsupported_text).unwrap_or_default()),
                supported: un.is_none(),
            }
        })
        .collect();
    l.set_import_sources(ModelRc::new(VecModel::from(sources)));
}

pub fn select_launcher(app: &AppWindow, shared: &Shared, i: i32) {
    session(shared, |s| {
        if (i as usize) < s.launchers.len() {
            s.launcher = i as usize;
        }
    });
    app.global::<Launcher>().set_import_error(ss(""));
    push_lists(app, &shared.borrow().import);
}

pub fn scan_path(app: &AppWindow, _shared: &Shared) {
    let l = app.global::<Launcher>();
    let raw = l.get_import_path().trim().trim_matches('"').to_string();
    if raw.is_empty() {
        return;
    }
    let path = std::path::PathBuf::from(&raw);
    l.set_import_error(ss(""));
    l.set_import_loading(true);
    let shared2 = crate::UiShared;
    app::spawn(&app.as_weak(), move || (detect::detect_path(&path), path), move |app, (found, path)| {
        let l = app.global::<Launcher>();
        l.set_import_loading(false);
        if found.is_empty() {
            l.set_import_error(ss(t("Nothing Vesper can read in that folder. Pick an instance folder or a launcher's data folder.", "Bu klasörde Vesper'in okuyabileceği bir şey yok. Bir profil klasörü ya da launcher veri klasörü seç.")));
        }
        session(&shared2, |s| {
            // One "picked folder" entry, replaced on every scan.
            s.launchers.retain(|d| d.root != path);
            s.launchers.push(DetectedLauncher { kind: LauncherKind::Folder, root: path.clone(), instances: found });
            s.launcher = s.launchers.len() - 1;
        });
        push_lists(app, &shared2.borrow().import);
    });
}

// ---- Review ----

pub fn pick(app: &AppWindow, shared: &Shared, i: i32) {
    let Some((src, seq)) = session(shared, |s| {
        s.seq += 1;
        s.plan = None;
        s.sources().get(i.max(0) as usize).cloned().map(|src| (src, s.seq))
    })
    .flatten() else { return };
    let l = app.global::<Launcher>();
    let full_ok = src.unsupported().is_none();
    if !full_ok {
        session(shared, |s| s.mode = 1);
        l.set_import_mode(1);
    }
    l.set_import_full_ok(full_ok);
    l.set_import_full_note(ss(src.unsupported().map(|u| tf!("{}: only its settings can come over.", "{}: yalnızca ayarları alınabilir.", unsupported_text(&u))).unwrap_or_default()));
    l.set_import_title(ss(tf!("Import {}", "{} içe aktar", src.name)));
    let mut sub = launcher_label(src.launcher);
    if let Some(v) = &src.game_version {
        sub.push_str(&format!(" · {} {v}", src.loader.label()));
    }
    if let Some(lv) = &src.loader_version {
        sub.push_str(&tf!(" · loader {}", " · loader {}", lv));
    }
    l.set_import_subtitle(ss(sub));
    l.set_import_name(ss(&src.name));
    l.set_import_link(false);
    l.set_import_vesper(run::vesper_client_fits(&src, vesper_core::instance::DEFAULT_GAME_VERSION) && crate::engine::embedded_client().is_some());
    l.set_import_rows(ModelRc::new(VecModel::from(Vec::<ImportRow>::new())));
    l.set_import_warnings(strings(Vec::new()));
    l.set_import_total(ss(""));
    l.set_import_loading(true);
    l.set_import_loading_label(ss(t("Reading files and hashing mods", "Dosyalar okunuyor, modların özeti çıkarılıyor")));
    l.set_import_step(1);
    let engine = shared.borrow().engine.clone();
    let weak = app.as_weak();
    let weak2 = weak.clone();
    let shared2 = crate::UiShared;
    app::spawn(
        &weak,
        move || -> Result<ImportPlan, String> {
            let cancel = AtomicBool::new(false);
            let mut plan = scan::scan(&src, &cancel).map_err(|e| e.to_string())?;
            let n = plan.mods.len();
            app::post(&weak2, move |app| {
                app.global::<Launcher>().set_import_loading_label(ss(tf!("Looking up {} mods on Modrinth", "{} mod Modrinth'te aranıyor", n)));
            });
            scan::identify(&mut plan, &engine.api());
            Ok(plan)
        },
        move |app, r| {
            let current = shared2.borrow().import.as_ref().map(|s| s.seq);
            if current != Some(seq) {
                return;
            }
            let l = app.global::<Launcher>();
            l.set_import_loading(false);
            match r {
                Ok(plan) => {
                    session(&shared2, |s| {
                        s.picked = ImportOptions::defaults(&plan).categories;
                        s.plan = Some(plan);
                    });
                    push_review(app, &shared2);
                }
                Err(e) => {
                    l.set_import_step(0);
                    l.set_import_error(ss(e));
                }
            }
        },
    );
}

fn icon_of(c: Category) -> i32 {
    match c {
        Category::Options => 0,
        Category::Servers => 1,
        Category::Config => 2,
        Category::ResourcePacks => 3,
        Category::ShaderPacks => 4,
        Category::Saves => 5,
        Category::Screenshots => 6,
        Category::ModData => 7,
    }
}

fn count_text(n: usize, one_en: &'static str, many_en: &'static str, tr: &'static str) -> String {
    let unit = if i18n::is_turkish() { tr } else if n == 1 { one_en } else { many_en };
    format!("{n} {unit}")
}

pub fn push_review(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let link = l.get_import_link();
    let st = shared.borrow();
    let Some(s) = st.import.as_ref() else { return };
    let Some(plan) = s.plan.as_ref() else { return };
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    if s.mode == 0 {
        for c in Category::ALL.into_iter().filter(|c| plan.has(*c)) {
            let tot = plan.totals(c);
            let (title, detail) = match c {
                Category::Options => (t("Options and keybinds", "Seçenekler ve tuşlar"), "options.txt".to_string()),
                Category::Servers => (t("Server list", "Sunucu listesi"), "servers.dat".to_string()),
                Category::Config => (t("Mod configs", "Mod ayarları"), format!("config/ · {}", count_text(tot.files as usize, "file", "files", "dosya"))),
                Category::ResourcePacks => (t("Resource packs", "Kaynak paketleri"), count_text(tot.entries, "pack", "packs", "paket")),
                Category::ShaderPacks => (t("Shader packs", "Gölgelendirici paketleri"), count_text(tot.entries, "pack", "packs", "paket")),
                Category::Saves => (t("Worlds", "Dünyalar"), count_text(tot.entries, "world", "worlds", "dünya")),
                Category::Screenshots => (t("Screenshots", "Ekran görüntüleri"), count_text(tot.files as usize, "image", "images", "görsel")),
                Category::ModData => {
                    let names: Vec<&str> = plan.items.iter().filter(|i| i.category == c).map(|i| i.dest.as_str()).collect();
                    let shown = names.iter().take(4).copied().collect::<Vec<_>>().join(", ");
                    let more = if names.len() > 4 { format!(" +{}", names.len() - 4) } else { String::new() };
                    (t("Other mod data", "Diğer mod verileri"), format!("{shown}{more}"))
                }
            };
            let linked = link && c.linkable();
            let detail = if linked { format!("{detail} · {}", t("linked", "bağlı")) } else { detail };
            rows.push(ImportRow {
                title: ss(title),
                detail: ss(detail),
                size: ss(if linked { "—".to_string() } else { i18n::bytes(tot.size) }),
                icon: icon_of(c),
                checked: s.picked.contains(&c),
                enabled: true,
            });
            keys.push(RowKey::Category(c));
        }
        let picked_bytes = plan.copy_bytes(&s.picked, link);
        let linked = if link { s.picked.iter().filter(|c| c.linkable() && plan.has(**c)).count() } else { 0 };
        l.set_import_total(ss(if linked > 0 {
            tf!("{} to copy · {} folders linked", "{} kopyalanacak · {} klasör bağlanacak", i18n::bytes(picked_bytes), linked)
        } else {
            tf!("{} to copy, mods included", "{} kopyalanacak (modlar dahil)", i18n::bytes(picked_bytes))
        }));
    } else {
        let opts_text = std::fs::read_to_string(plan.source.game_dir.join("options.txt")).unwrap_or_default();
        for (g, title, icon) in [
            (Group::Keybinds, t("Keybinds", "Tuş atamaları"), 0),
            (Group::Video, t("Video settings", "Görüntü ayarları"), 8),
            (Group::Sound, t("Sound", "Ses"), 2),
        ] {
            let n = mcopts::count(&opts_text, g);
            rows.push(ImportRow {
                title: ss(title),
                detail: ss(count_text(n, "setting", "settings", "ayar")),
                size: ss(""),
                icon,
                checked: n > 0 && s.groups.contains(&g),
                enabled: n > 0,
            });
            keys.push(RowKey::Group(g));
        }
        let cfg = plan.totals(Category::Config);
        rows.push(ImportRow {
            title: ss(t("Mod configs", "Mod ayarları")),
            detail: ss(format!("config/ · {}", count_text(cfg.files as usize, "file", "files", "dosya"))),
            size: ss(i18n::bytes(cfg.size)),
            icon: 7,
            checked: cfg.files > 0 && s.mod_configs,
            enabled: cfg.files > 0,
        });
        keys.push(RowKey::ModConfigs);
        l.set_import_total(ss(tf!("Only {} changes; a backup of what is replaced is kept.", "Yalnızca {} değişir; değişenlerin yedeği tutulur.", s.target.as_ref().map(|t| t.1.clone()).unwrap_or_default())));
    }
    let c = plan.mod_counts();
    l.set_import_mods_total(c.total as i32);
    l.set_import_mods_found(c.identified as i32);
    l.set_import_mods_local(c.local as i32);
    l.set_import_mods_disabled(c.disabled as i32);
    l.set_import_mods_skipped(c.skipped as i32);
    l.set_import_mods_deps(c.dependencies as i32);
    let mut warns: Vec<String> = if s.mode == 0 { plan.source.notes.iter().map(note_text).collect() } else { Vec::new() };
    // Settings only: mod notes do not apply.
    warns.extend(plan.warnings.iter().filter(|w| s.mode == 0 || matches!(w, Warning::SecretsSkipped(_))).map(warning_text));
    l.set_import_warnings(strings(warns));
    l.set_import_rows(ModelRc::new(VecModel::from(rows)));
    drop(st);
    session(shared, |s| s.rows = keys);
}

pub fn toggle(app: &AppWindow, shared: &Shared, i: i32, v: bool) {
    session(shared, |s| match s.rows.get(i.max(0) as usize).copied() {
        Some(RowKey::Category(c)) => {
            if v {
                s.picked.insert(c);
            } else {
                s.picked.remove(&c);
            }
        }
        Some(RowKey::Group(g)) => {
            if v {
                s.groups.insert(g);
            } else {
                s.groups.remove(&g);
            }
        }
        Some(RowKey::ModConfigs) => s.mod_configs = v,
        None => {}
    });
    push_review(app, shared);
}

pub fn set_mode(app: &AppWindow, shared: &Shared, mode: i32) {
    session(shared, |s| s.mode = mode);
    app.global::<Launcher>().set_import_mode(mode);
    push_review(app, shared);
}

pub fn back(app: &AppWindow, shared: &Shared) {
    session(shared, |s| {
        s.seq += 1;
        s.plan = None;
    });
    let l = app.global::<Launcher>();
    l.set_import_loading(false);
    l.set_import_step(0);
}

pub fn cancel(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    if l.get_import_step() == 2 {
        if let Some(c) = shared.borrow().import.as_ref().and_then(|s| s.cancel.clone()) {
            c.store(true, Ordering::Relaxed);
        }
        l.set_import_progress_label(ss(t("Cancelling", "İptal ediliyor")));
        return;
    }
    shared.borrow_mut().import = None;
    l.set_import_open(false);
    l.set_import_loading(false);
}

fn finish(app: &AppWindow, shared: &Shared) {
    shared.borrow_mut().import = None;
    let l = app.global::<Launcher>();
    l.set_import_open(false);
    l.set_import_step(0);
    app::clear_busy(app);
}

// ---- Running ----

pub fn start(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let Some((plan, mode, picked, groups, mod_configs, target)) =
        session(shared, |s| s.plan.clone().map(|p| (p, s.mode, s.picked.clone(), s.groups.clone(), s.mod_configs, s.target.clone()))).flatten()
    else {
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    session(shared, |s| s.cancel = Some(cancel.clone()));
    let engine = shared.borrow().engine.clone();
    let weak = app.as_weak();
    let weak2 = weak.clone();
    let shared2 = crate::UiShared;

    if mode == 1 {
        let Some((target_id, target_name)) = target else { return };
        if shared.borrow().game.as_ref().is_some_and(|g| g.instance_id == target_id) {
            toast(app, 1, t("Close the game first", "Önce oyunu kapat"), t("Settings can be brought over when Minecraft is closed.", "Ayarlar Minecraft kapalıyken aktarılabilir."));
            return;
        }
        let Ok(inst) = engine.store().load(&target_id) else { return };
        let choice = SettingsChoice {
            groups: [Group::Keybinds, Group::Video, Group::Sound].into_iter().filter(|g| groups.contains(g)).collect(),
            mod_configs,
        };
        l.set_import_title(ss(tf!("Bringing settings into {}", "Ayarlar {} profiline aktarılıyor", target_name)));
        l.set_import_progress(0.0);
        l.set_import_progress_label(ss(launcher_label(plan.source.launcher) + " · " + &plan.source.name));
        l.set_import_progress_detail(ss(""));
        l.set_import_step(2);
        let src = plan.source.clone();
        app::spawn(&weak, move || run::import_settings(&src, &inst.dirs, &choice, &cancel), move |app, r| {
            finish(app, &shared2);
            match r {
                Ok(rep) => {
                    let mut body = tf!("{} options, {} config files.", "{} seçenek, {} ayar dosyası.", rep.keys, rep.config_files);
                    if rep.config_linked {
                        body.push(' ');
                        body.push_str(t("Its config folder is linked to another launcher, so configs were left alone.", "Config klasörü başka bir launcher'a bağlı, bu yüzden mod ayarlarına dokunulmadı."));
                    }
                    if rep.backup.is_some() {
                        body.push(' ');
                        body.push_str(t("The old files are in the backups folder.", "Eski dosyalar yedek klasöründe."));
                    }
                    toast(app, 0, &tf!("Settings brought into {}", "Ayarlar {} profiline aktarıldı", target_name), &body);
                    crate::content::load_content(app, &shared2);
                }
                Err(ImportError::Cancelled) => toast(app, 2, t("Cancelled", "İptal edildi"), ""),
                Err(e) => toast(app, 1, t("Could not bring the settings over", "Ayarlar aktarılamadı"), &e.to_string()),
            }
        });
        return;
    }

    let opts = ImportOptions { name: l.get_import_name().trim().to_string(), categories: picked, link: l.get_import_link(), vesper_client: l.get_import_vesper() };
    let name = if opts.name.is_empty() { plan.source.name.clone() } else { opts.name.clone() };
    l.set_import_title(ss(tf!("Importing {}", "{} içe aktarılıyor", name)));
    l.set_import_progress(0.0);
    l.set_import_progress_label(ss(t("Preparing", "Hazırlanıyor")));
    l.set_import_progress_detail(ss(""));
    l.set_import_step(2);
    app::set_busy(app, &tf!("Importing {}", "{} içe aktarılıyor", name), "", 0.0, true);
    shared.borrow_mut().cancel = Some(cancel.clone());
    app::spawn(
        &weak,
        move || {
            let base = engine.new_config(&name);
            run::import_instance(&plan, &opts, &engine.store(), base, &cancel, &move |done, total, file| {
                let f = if total == 0 { 1.0 } else { done as f32 / total as f32 };
                let label = tf!("{} of {}", "{} / {}", i18n::bytes(done), i18n::bytes(total));
                let file = file.to_string();
                app::post(&weak2, move |app| {
                    let l = app.global::<Launcher>();
                    l.set_import_progress(f.max(0.01));
                    l.set_import_progress_label(ss(&label));
                    l.set_import_progress_detail(ss(&file));
                    l.set_busy_progress(f);
                    l.set_busy_detail(ss(&label));
                });
            })
            .map(|rep| {
                if !opts.vesper_client {
                    Engine::mark_template_done(&rep.instance);
                }
                rep
            })
        },
        move |app, r| {
            shared2.borrow_mut().cancel = None;
            match r {
                Ok(rep) => {
                    finish(app, &shared2);
                    let mut body = tf!(
                        "{} mods from Modrinth, {} local files, {} copied.",
                        "Modrinth'ten {} mod, {} yerel dosya, {} kopyalandı.",
                        rep.mods.identified,
                        rep.mods.local,
                        i18n::bytes(rep.bytes)
                    );
                    if !rep.linked.is_empty() {
                        body.push(' ');
                        body.push_str(&tf!("{} folders linked.", "{} klasör bağlandı.", rep.linked.len()));
                    }
                    for w in &rep.warnings {
                        body.push(' ');
                        body.push_str(&warning_text(w));
                    }
                    toast(app, 0, &tf!("{} imported", "{} içe aktarıldı", rep.instance.config.name), &body);
                    crate::callbacks::after_instances_changed(app, &shared2, Some(rep.instance.id.clone()));
                    app.set_page(1);
                }
                Err(e) => {
                    app::clear_busy(app);
                    let l = app.global::<Launcher>();
                    l.set_import_step(1);
                    match e {
                        ImportError::Cancelled => toast(app, 2, t("Import cancelled", "İçe aktarma iptal edildi"), t("Nothing was left behind.", "Geride bir şey kalmadı.")),
                        e => toast(app, 1, t("Import failed", "İçe aktarma başarısız"), &e.to_string()),
                    }
                }
            }
        },
    );
}
