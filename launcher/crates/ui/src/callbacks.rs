//! Wires every UI callback to the controller and loads the initial state.

use crate::app::{self, DialogAction, Shared, State, push_instances, set_busy, ss, strings, toast};
use crate::engine::Engine;
use crate::i18n::t;
use crate::{AppWindow, Launcher, RuntimeData, content, play, system, tf};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use vesper_core::instance::split_args;
use vesper_core::paths::VesperDirs;
use vesper_core::platform::Platform;
use vesper_core::settings::Settings;

macro_rules! on {
    ($app:expr, $shared:expr, $method:ident, |$a:ident, $s:ident $(, $arg:ident : $ty:ty)*| $body:block) => {{
        let weak = $app.as_weak();
        let shared = $shared.clone();
        $app.global::<Launcher>().$method(move |$($arg : $ty),*| {
            let Some(app) = weak.upgrade() else { return };
            let $a = &app;
            let $s = &shared;
            $body
        });
    }};
}

pub fn setup(app: &AppWindow) -> Result<(), Box<dyn std::error::Error>> {
    let base = VesperDirs::discover()?;
    let first_start = !base.settings_file().exists();
    let mut settings = Settings::load(&base);
    if first_start {
        // A new user: the system language, not the Turkish default existing installs keep.
        settings.language = system::system_language().into();
        let _ = settings.save(&base);
    }
    let dirs = settings.apply_dirs(base);
    let engine = Engine::new(dirs.clone(), settings.clone());
    let _ = engine.ensure_default_instance();
    let shared: Shared = Rc::new(RefCell::new(State::new(engine)));
    crate::SHARED.with(|s| *s.borrow_mut() = Some(shared.clone()));
    crate::set_ui_shared(&shared);

    app::push_settings(app, &settings);
    {
        let mut st = shared.borrow_mut();
        st.reload_instances();
        push_instances(app, &st);
    }
    let l = app.global::<Launcher>();
    l.set_system_memory_mb(system::total_memory_mb() as i32);
    l.set_data_dir(ss(crate::breakable_path(&dirs.root.display().to_string())));
    l.set_game_versions(strings(vec!["1.21.11".to_string()]));
    crate::load_account_async(app);
    content::load_content(app, &shared);
    content::check_updates(app, &shared, true);
    load_game_versions(app, &shared);
    refresh_runtimes(app, &shared);
    if settings.check_updates {
        check_launcher_update(app, &shared, true);
    }

    // ---- Play / game ----
    let weak = app.as_weak();
    let sh = shared.clone();
    app.on_play(move || {
        if let Some(app) = weak.upgrade() {
            play::play(&app, &sh, None);
        }
    });
    on!(app, shared, on_play, |a, s| { play::play(a, s, None); });
    on!(app, shared, on_join_quick, |a, s| {
        let qj = s.borrow().current().and_then(|i| i.config.quick_join.clone());
        play::play(a, s, qj);
    });
    on!(app, shared, on_kill_game, |_a, s| { play::kill_game(s); });
    on!(app, shared, on_cancel_busy, |_a, s| {
        if let Some(c) = s.borrow().cancel.as_ref() {
            c.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });

    // ---- Instances ----
    on!(app, shared, on_select_instance, |a, s, i: i32| { select(a, s, i.max(0) as usize); });
    on!(app, shared, on_create_instance, |a, s| {
        let n = s.borrow().instances.len() + 1;
        prompt(a, s, DialogAction::Create, t("New instance", "Yeni profil"), t("Fabric 1.21.11 with Fabric API, PolyCompose and the Vesper mod. You pick extras before the first start.", "Fabric API, PolyCompose ve Vesper moduyla Fabric 1.21.11. Ekstraları ilk açılıştan önce seçersin."), &format!("Vesper {n}"), t("Create", "Oluştur"));
    });
    on!(app, shared, on_rename_instance, |a, s| {
        let name = s.borrow().current().map(|i| i.config.name.clone()).unwrap_or_default();
        prompt(a, s, DialogAction::Rename, t("Rename instance", "Profili yeniden adlandır"), "", &name, t("Rename", "Yeniden adlandır"));
    });
    on!(app, shared, on_duplicate_instance, |a, s| {
        let name = s.borrow().current().map(|i| tf!("{} copy", "{} kopya", i.config.name)).unwrap_or_default();
        prompt(a, s, DialogAction::Duplicate, t("Duplicate instance", "Profili çoğalt"), t("Copies mods, worlds and settings.", "Modları, dünyaları ve ayarları kopyalar."), &name, t("Duplicate", "Çoğalt"));
    });
    on!(app, shared, on_delete_instance, |a, s| {
        let name = s.borrow().current().map(|i| i.config.name.clone()).unwrap_or_default();
        confirm(a, s, DialogAction::Delete, &tf!("Delete {}?", "{} silinsin mi?", name), t("Its mods, worlds, screenshots and settings are removed from this computer. This cannot be undone.", "Modları, dünyaları, ekran görüntüleri ve ayarları bu bilgisayardan silinir. Geri alınamaz."), t("Delete", "Sil"), true, Vec::new());
    });
    on!(app, shared, on_export_instance, |a, s| { export_instance(a, s); });
    on!(app, shared, on_import_pack, |a, s| {
        let newest = newest_mrpack().map(|p| p.display().to_string()).unwrap_or_default();
        prompt(a, s, DialogAction::ImportPack, t("Import a Modrinth pack", "Modrinth paketi içe aktar"), t("Path to a .mrpack file (the newest one in Downloads is filled in).", ".mrpack dosyasının yolu (İndirilenler'deki en yenisi yazıldı)."), &newest, t("Import", "İçe aktar"));
    });
    on!(app, shared, on_open_folder, |a, s, what: slint::SharedString| { open_folder(a, s, what.as_str()); });
    let weak = app.as_weak();
    let sh = shared.clone();
    app.on_open_folder(move || {
        if let Some(app) = weak.upgrade() {
            open_folder(&app, &sh, "game");
        }
    });

    // ---- Content ----
    on!(app, shared, on_set_content_tab, |a, s, tab: i32| { content::set_tab(a, s, tab); });
    on!(app, shared, on_toggle_content, |a, s, id: slint::SharedString, v: bool| { content::toggle(a, s, &id, v); });
    on!(app, shared, on_remove_content, |a, s, id: slint::SharedString| { content::remove(a, s, &id); });
    on!(app, shared, on_update_all, |a, s| { content::update_all(a, s); });
    on!(app, shared, on_check_updates, |a, s| { content::check_updates(a, s, false); });
    on!(app, shared, on_refresh_content, |a, s| { content::push_content(a, &s.borrow()); });
    on!(app, shared, on_open_browser, |a, s| { content::open_browser(a, s); });
    on!(app, shared, on_browse_search, |a, s| { content::search_debounced(a, s); });
    on!(app, shared, on_browse_select, |a, s, i: i32| { content::select_hit(a, s, i); });
    on!(app, shared, on_browse_install, |a, s| { content::install_selected(a, s); });
    on!(app, shared, on_toggle_optional, |a, s, i: i32, v: bool| { content::toggle_optional(a, s, i, v); });
    on!(app, shared, on_review_confirm, |a, s| { content::confirm_review(a, s); });
    on!(app, shared, on_review_cancel, |a, s| { content::cancel_review(a, s); });
    on!(app, shared, on_toggle_preset, |a, s, i: i32, v: bool| { content::toggle_preset(a, s, i, v); });
    on!(app, shared, on_onboarding_install, |a, s| { content::onboarding_install(a, s); });
    on!(app, shared, on_onboarding_skip, |a, s| { content::onboarding_skip(a, s); });
    on!(app, shared, on_open_world, |_a, _s, folder: slint::SharedString| { let _ = system::open_path(std::path::Path::new(folder.as_str())); });
    on!(app, shared, on_backup_world, |a, _s, folder: slint::SharedString| { content::backup_world(a, &folder); });
    on!(app, shared, on_open_shot, |_a, _s, p: slint::SharedString| { let _ = system::open_path(std::path::Path::new(p.as_str())); });
    on!(app, shared, on_copy_shot, |a, _s, p: slint::SharedString| {
        match system::copy_image(std::path::Path::new(p.as_str())) {
            Ok(()) => toast(a, 0, t("Screenshot copied", "Ekran görüntüsü kopyalandı"), ""),
            Err(e) => toast(a, 1, t("Could not copy", "Kopyalanamadı"), &e),
        }
    });

    // ---- Logs ----
    on!(app, shared, on_open_logs, |a, s| {
        a.global::<Launcher>().set_content_tab(5);
        a.set_page(2);
        play::load_last_log(a, s);
    });
    on!(app, shared, on_log_filter_changed, |a, s| { play::push_log(a, &s.borrow()); });
    on!(app, shared, on_copy_logs, |a, s| {
        let text: String = s.borrow().log.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>().join("\n");
        match system::copy_text(&text) {
            Ok(()) => toast(a, 0, t("Log copied", "Günlük kopyalandı"), ""),
            Err(e) => toast(a, 1, t("Could not copy", "Kopyalanamadı"), &e),
        }
    });
    on!(app, shared, on_upload_logs, |a, s| { play::upload_log(a, s); });

    // ---- Dialogs ----
    on!(app, shared, on_dialog_accept, |a, s| { dialog_accept(a, s); });
    on!(app, shared, on_dialog_cancel, |a, s| {
        s.borrow_mut().dialog = None;
        a.global::<Launcher>().set_dialog(0);
    });
    on!(app, shared, on_open_crash_report, |a, s| {
        if let Some(p) = s.borrow().crash_report.clone() {
            let _ = system::open_path(&p);
        } else {
            toast(a, 2, t("No crash report", "Çökme raporu yok"), t("Minecraft did not write one; the log has the details.", "Minecraft rapor yazmadı; ayrıntılar günlükte."));
        }
    });
    on!(app, shared, on_disable_culprit, |a, s| { disable_culprit(a, s); });

    // ---- Settings ----
    on!(app, shared, on_settings_changed, |a, s| { settings_changed(a, s); });
    on!(app, shared, on_instance_settings_changed, |a, s| { instance_settings_changed(a, s); });
    on!(app, shared, on_settings_search, |a, _s, q: slint::SharedString| {
        let m = app::settings_matches(&q);
        // Keep the open section in view only while it matches; otherwise show the first match.
        let cur = a.get_settings_section().max(0) as usize;
        if !m.get(cur).copied().unwrap_or(false)
            && let Some(first) = m.iter().position(|x| *x)
        {
            a.set_settings_section(first as i32);
        }
        a.global::<Launcher>().set_settings_matches(app::bools(m));
    });
    on!(app, shared, on_change_version, |a, s| { change_version(a, s); });
    on!(app, shared, on_java_download, |a, s| { java_download(a, s); });
    on!(app, shared, on_java_remove, |a, s, name: slint::SharedString| {
        let dirs = s.borrow().dirs().clone();
        if let Err(e) = vesper_core::install::remove_runtime(&dirs, &name) {
            toast(a, 1, t("Could not remove it", "Kaldırılamadı"), &e.to_string());
        }
        refresh_runtimes(a, s);
    });
    on!(app, shared, on_clear_cache, |a, s| {
        let dir = s.borrow().dirs().cache();
        let _ = std::fs::remove_dir_all(&dir);
        s.borrow_mut().icons.clear();
        refresh_runtimes(a, s);
        toast(a, 0, t("Cache cleared", "Önbellek temizlendi"), "");
    });
    on!(app, shared, on_check_launcher_update, |a, s| { check_launcher_update(a, s, false); });
    on!(app, shared, on_pick_cover, |_a, _s| {});
    on!(app, shared, on_refresh_login, |a, s| { refresh_login(a, s); });

    // ---- Accounts + Microsoft sign-in ----
    on!(app, shared, on_msa_start, |a, s| { crate::account::start_sign_in(a, s); });
    on!(app, shared, on_msa_cancel, |a, s| { crate::account::close_sign_in(a, s); });
    on!(app, shared, on_msa_copy_code, |a, s| { crate::account::copy_code(a, s); });
    on!(app, shared, on_msa_open_link, |a, s| { crate::account::open_link(a, s); });
    on!(app, shared, on_account_activate, |a, s, id: slint::SharedString| { crate::account::activate(a, s, &id); });
    on!(app, shared, on_account_remove, |a, s, id: slint::SharedString| { crate::account::ask_remove(a, s, &id); });
    on!(app, shared, on_account_sign_in_again, |a, s, _id: slint::SharedString| { crate::account::start_sign_in(a, s); });
    on!(app, shared, on_open_changelog, |a, _s| {
        if let Err(e) = system::open_url(RELEASES_PAGE) {
            toast(a, 1, t("Could not open the browser", "Tarayıcı açılamadı"), &e.to_string());
        }
    });

    // ---- Import from another launcher ----
    on!(app, shared, on_open_import, |a, s, mode: i32| { crate::import::open(a, s, mode); });
    on!(app, shared, on_import_select_launcher, |a, s, i: i32| { crate::import::select_launcher(a, s, i); });
    on!(app, shared, on_import_scan_path, |a, s| { crate::import::scan_path(a, s); });
    on!(app, shared, on_import_pick, |a, s, i: i32| { crate::import::pick(a, s, i); });
    on!(app, shared, on_import_toggle, |a, s, i: i32, v: bool| { crate::import::toggle(a, s, i, v); });
    on!(app, shared, on_import_set_mode, |a, s, m: i32| { crate::import::set_mode(a, s, m); });
    on!(app, shared, on_import_options_changed, |a, s| { crate::import::push_review(a, s); });
    on!(app, shared, on_import_start, |a, s| { crate::import::start(a, s); });
    on!(app, shared, on_import_back, |a, s| { crate::import::back(a, s); });
    on!(app, shared, on_import_cancel, |a, s| { crate::import::cancel(a, s); });

    let weak = app.as_weak();
    app.on_refresh_account(move || {
        if let Some(app) = weak.upgrade() {
            crate::load_account_async(&app);
        }
    });
    let weak = app.as_weak();
    app.on_dismiss_toast(move || {
        if let Some(app) = weak.upgrade() {
            app.set_toast_visible(false);
        }
    });
    let weak = app.as_weak();
    let sh = shared.clone();
    app.on_check_updates(move || {
        if let Some(app) = weak.upgrade() {
            content::check_updates(&app, &sh, false);
        }
    });
    Ok(())
}

fn select(app: &AppWindow, shared: &Shared, i: usize) {
    {
        let mut st = shared.borrow_mut();
        if i >= st.instances.len() {
            return;
        }
        st.selected = i;
        let id = st.instances[i].id.clone();
        st.engine.settings.selected_instance = id;
        st.save_settings();
        st.updates.clear();
        st.manifest = Default::default();
        st.log.clear();
        push_instances(app, &st);
    }
    let l = app.global::<Launcher>();
    l.set_content_filter(ss(""));
    content::load_content(app, shared);
    content::check_updates(app, shared, true);
    let tab = l.get_content_tab();
    if tab >= 3 {
        content::set_tab(app, shared, tab);
    }
    shared.borrow_mut().browse_hits.clear();
    shared.borrow_mut().presets.clear();
}

fn prompt(app: &AppWindow, shared: &Shared, action: DialogAction, title: &str, body: &str, value: &str, confirm_label: &str) {
    let l = app.global::<Launcher>();
    l.set_dialog_title(ss(title));
    l.set_dialog_body(ss(body));
    l.set_dialog_input(ss(value));
    l.set_dialog_confirm(ss(confirm_label));
    l.set_dialog_danger(false);
    l.set_dialog_list(strings(Vec::new()));
    l.set_dialog(1);
    shared.borrow_mut().dialog = Some(action);
}

fn confirm(app: &AppWindow, shared: &Shared, action: DialogAction, title: &str, body: &str, confirm_label: &str, danger: bool, list: Vec<String>) {
    let l = app.global::<Launcher>();
    l.set_dialog_title(ss(title));
    l.set_dialog_body(ss(body));
    l.set_dialog_confirm(ss(confirm_label));
    l.set_dialog_danger(danger);
    l.set_dialog_list(strings(list));
    l.set_dialog(2);
    shared.borrow_mut().dialog = Some(action);
}

/// Confirm dialog for other modules (accounts).
pub(crate) fn confirm_dialog(app: &AppWindow, shared: &Shared, action: DialogAction, title: &str, body: &str, confirm_label: &str, danger: bool) {
    confirm(app, shared, action, title, body, confirm_label, danger, Vec::new());
}

fn close_dialog(app: &AppWindow, shared: &Shared) {
    shared.borrow_mut().dialog = None;
    app.global::<Launcher>().set_dialog(0);
}

pub(crate) fn after_instances_changed(app: &AppWindow, shared: &Shared, select_id: Option<String>) {
    {
        let mut st = shared.borrow_mut();
        st.reload_instances();
        if let Some(id) = select_id {
            if let Some(i) = st.instances.iter().position(|x| x.id == id) {
                st.selected = i;
            }
        }
    }
    let i = shared.borrow().selected;
    select(app, shared, i);
}

fn dialog_accept(app: &AppWindow, shared: &Shared) {
    let action = shared.borrow().dialog.clone();
    let input = app.global::<Launcher>().get_dialog_input().trim().to_string();
    // A name made of spaces: keep the dialog open (the button is already off for an empty field).
    if input.is_empty() && matches!(action, Some(DialogAction::Create | DialogAction::Rename | DialogAction::Duplicate)) {
        return;
    }
    close_dialog(app, shared);
    let Some(action) = action else { return };
    let store = shared.borrow().engine.store();
    let current = shared.borrow().current().cloned();
    let fail_title = match &action {
        DialogAction::Create => t("Could not create the instance", "Profil oluşturulamadı"),
        DialogAction::Rename => t("Could not rename the instance", "Profil yeniden adlandırılamadı"),
        DialogAction::Duplicate => t("Could not duplicate the instance", "Profil çoğaltılamadı"),
        DialogAction::Delete => t("Could not delete the instance", "Profil silinemedi"),
        _ => t("That did not work", "Bu işlem yapılamadı"),
    };
    let res: Result<Option<String>, String> = match action {
        DialogAction::Create => {
            let cfg = shared.borrow().engine.new_config(&input);
            store.create(cfg).map(|i| Some(i.id)).map_err(|e| e.to_string())
        }
        DialogAction::Rename => match &current {
            Some(c) if shared.borrow().game.as_ref().is_some_and(|g| g.instance_id == c.id) => Err(t("Close the game first.", "Önce oyunu kapat.").into()),
            Some(c) => store.rename(&c.id, &input).map(|i| Some(i.id)).map_err(|e| e.to_string()),
            None => Ok(None),
        },
        DialogAction::Duplicate => match &current {
            Some(c) => store.duplicate(&c.id, &input).map(|i| Some(i.id)).map_err(|e| e.to_string()),
            None => Ok(None),
        },
        DialogAction::Delete => match &current {
            Some(c) if shared.borrow().game.as_ref().is_some_and(|g| g.instance_id == c.id) => Err(t("Close the game first.", "Önce oyunu kapat.").into()),
            Some(c) => store.delete(&c.id).map(|_| None).map_err(|e| e.to_string()),
            None => Ok(None),
        },
        DialogAction::RemoveOrphans(ids) => {
            content::remove_orphans(app, shared, ids);
            return;
        }
        DialogAction::ChangeVersion(v) => {
            apply_version_change(app, shared, v);
            return;
        }
        DialogAction::ImportPack => {
            import_pack(app, shared, input);
            return;
        }
        DialogAction::RemoveAccount(id) => {
            crate::account::remove_confirmed(app, shared, &id);
            return;
        }
        DialogAction::Info => return,
    };
    match res {
        Ok(id) => {
            // Never leave Vesper without an instance.
            let _ = shared.borrow().engine.ensure_default_instance();
            after_instances_changed(app, shared, id);
        }
        Err(e) => toast(app, 1, fail_title, &e),
    }
}

fn open_folder(app: &AppWindow, shared: &Shared, what: &str) {
    let st = shared.borrow();
    let inst = st.current();
    let path = match (what, inst) {
        ("data", _) => Some(st.dirs().root.clone()),
        ("launcher-logs", _) | ("logs", _) => Some(st.dirs().logs()),
        ("java", _) => Some(st.dirs().java()),
        ("game", Some(i)) => Some(i.dirs.game()),
        ("mods", Some(i)) => Some(i.dirs.mods()),
        ("resourcepacks", Some(i)) => Some(i.dirs.resourcepacks()),
        ("shaderpacks", Some(i)) => Some(i.dirs.shaderpacks()),
        ("screenshots", Some(i)) => Some(i.dirs.screenshots()),
        ("crash", Some(i)) => Some(i.dirs.crash_reports()),
        _ => None,
    };
    if let Some(p) = path {
        if let Err(e) = system::open_path(&p) {
            toast(app, 1, t("Could not open the folder", "Klasör açılamadı"), &e.to_string());
        }
    }
}

fn settings_changed(app: &AppWindow, shared: &Shared) {
    let mut st = shared.borrow_mut();
    let before = st.engine.settings.clone();
    let mut s = before.clone();
    app::read_settings(app, &mut s);
    let s = s.sanitized();
    if s == before {
        return;
    }
    if s.start_with_os != before.start_with_os {
        if let Err(e) = system::set_start_with_os(s.start_with_os) {
            toast(app, 1, t("Could not change start-up", "Başlangıç ayarı değiştirilemedi"), &e);
        }
    }
    st.engine.settings = s.clone();
    st.save_settings();
    app::apply_look(app, &s);
    if s.language != before.language {
        push_instances(app, &st);
        content::push_content(app, &st);
        drop(st);
        crate::load_account_async(app);
        refresh_runtimes(app, shared);
        shared.borrow_mut().presets.clear();
        // Rust-made texts (Settings > Updates) in the new language.
        if s.check_updates || !app.global::<Launcher>().get_update_status().is_empty() {
            // Right away in the new language; the quiet re-check fills in the result.
            app.global::<Launcher>().set_update_status(ss(t("Checking for updates…", "Güncellemeler denetleniyor…")));
            check_launcher_update(app, shared, true);
        }
    }
}

fn instance_settings_changed(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let mut st = shared.borrow_mut();
    let running = st.game.as_ref().map(|g| g.instance_id.clone());
    let Some(inst) = st.current_mut() else { return };
    let cfg = &mut inst.config;
    let new_name = l.get_i_name().trim().to_string();
    cfg.subtitle = l.get_i_subtitle().to_string();
    let cover = l.get_i_cover().trim().to_string();
    cfg.art = if !cover.is_empty() && std::path::Path::new(&cover).is_file() {
        cover
    } else {
        crate::images::ART_KEYS.get(l.get_i_art().max(0) as usize).unwrap_or(&"vesper").to_string()
    };
    cfg.memory_mb = l.get_i_memory().clamp(512, 65536) as u32;
    cfg.jvm_args = split_args(&l.get_i_jvm());
    cfg.game_args = split_args(&l.get_i_game_args());
    let java = l.get_i_java().trim().to_string();
    l.set_i_java_missing(!java.is_empty() && !std::path::Path::new(&java).is_file());
    cfg.java_path = (!java.is_empty()).then_some(java);
    cfg.width = l.get_i_width().trim().parse().ok();
    cfg.height = l.get_i_height().trim().parse().ok();
    cfg.fullscreen = l.get_i_fullscreen();
    cfg.env = l
        .get_i_env()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect();
    cfg.pre_launch = l.get_i_pre().to_string();
    cfg.post_exit = l.get_i_post().to_string();
    let qj = l.get_i_quick_join().trim().to_string();
    cfg.quick_join = (!qj.is_empty()).then_some(qj.clone());
    let _ = inst.save();
    let id = inst.id.clone();
    let rename = !new_name.is_empty() && new_name != inst.config.name;
    l.set_quick_join(ss(qj));
    // Refresh the list (art, name) without overwriting fields being edited.
    let data: Vec<crate::InstanceData> = st.instances.iter().map(|i| app::instance_data(i, running.as_deref() == Some(&i.id))).collect();
    l.set_instances(ModelRc::new(VecModel::from(data)));
    drop(st);
    if rename {
        if running.as_deref() == Some(id.as_str()) {
            toast(app, 1, t("Close the game first", "Önce oyunu kapat"), t("The instance can be renamed when Minecraft is closed.", "Minecraft kapalıyken yeniden adlandırılabilir."));
            return;
        }
        let store = shared.borrow().engine.store();
        match store.rename(&id, &new_name) {
            Ok(i) => after_instances_changed(app, shared, Some(i.id)),
            Err(e) => toast(app, 1, t("Could not rename", "Yeniden adlandırılamadı"), &e.to_string()),
        }
    }
}

fn load_game_versions(app: &AppWindow, shared: &Shared) {
    let engine = shared.borrow().engine.clone();
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let inst = vesper_core::install::Installer { http: &engine.http, dirs: &engine.dirs, platform: Platform::current(), concurrency: 1, cancel: &cancel };
            inst.version_manifest()
                .map(|m| {
                    m.versions
                        .iter()
                        .filter(|v| v.kind == "release")
                        .take_while(|v| v.id != "1.19.4")
                        .map(|v| v.id.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        },
        move |app, versions| {
            if versions.is_empty() {
                return;
            }
            app.global::<Launcher>().set_game_versions(strings(versions));
            push_instances(app, &shared2.borrow());
        },
    );
}

fn change_version(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let new_v = l.get_i_version().to_string();
    let st = shared.borrow();
    let Some(inst) = st.current().cloned() else { return };
    if new_v == inst.config.game_version {
        return;
    }
    let manifest = st.manifest.clone();
    let engine = st.engine.clone();
    drop(st);
    // Put the selector back until the user confirms (Cancel, a failed check: it stays right).
    l.set_i_version(ss(&inst.config.game_version));
    let versions = l.get_game_versions();
    if let Some(i) = (0..versions.row_count()).find(|&i| versions.row_data(i).is_some_and(|v| v == inst.config.game_version.as_str())) {
        l.set_game_version_index(i as i32);
    }
    set_busy(app, t("Checking mods for the new version", "Modlar yeni sürüm için kontrol ediliyor"), &new_v, 0.0, false);
    let shared2 = crate::UiShared;
    let nv = new_v.clone();
    app::spawn(
        &app.as_weak(),
        move || {
            let mut target = crate::engine::target_of(&inst.config);
            target.game_version = nv;
            vesper_mods::apply::check_updates(&engine.api(), &manifest, &target).map(|ups| {
                let have: std::collections::HashSet<String> = ups.iter().map(|u| u.project_id.clone()).collect();
                let missing: Vec<String> = manifest
                    .entries
                    .iter()
                    .filter(|e| e.is_modrinth() && e.kind == vesper_mods::ContentKind::Mod && !have.contains(&e.project_id))
                    .map(|e| e.title.clone())
                    .collect();
                missing
            })
        },
        move |app, r| {
            app::clear_busy(app);
            match r {
                Ok(missing) => {
                    let body = if missing.is_empty() {
                        tf!("Every Modrinth mod has a version for {}. They are updated after the switch.", "Her Modrinth modunun {} için sürümü var. Geçişten sonra güncellenirler.", new_v)
                    } else {
                        tf!("These have no version for {} and will be turned off:", "Bunların {} için sürümü yok, kapatılacaklar:", new_v)
                    };
                    confirm(app, &shared2, DialogAction::ChangeVersion(new_v.clone()), &tf!("Switch to Minecraft {}?", "Minecraft {} sürümüne geçilsin mi?", new_v), &body, t("Switch", "Geç"), !missing.is_empty(), missing);
                }
                Err(e) => toast(app, 1, t("Check failed", "Kontrol başarısız"), &e.to_string()),
            }
        },
    );
}

fn apply_version_change(app: &AppWindow, shared: &Shared, version: String) {
    let (inst, manifest, engine) = {
        let mut st = shared.borrow_mut();
        let manifest = st.manifest.clone();
        let Some(inst) = st.current_mut() else { return };
        inst.config.game_version = version.clone();
        inst.config.loader_version = None;
        let _ = inst.save();
        let inst = inst.clone();
        let engine = st.engine.clone();
        st.reload_instances();
        // Search results were filtered for the old version.
        st.browse_hits.clear();
        push_instances(app, &st);
        (inst, manifest, engine)
    };
    // The Modrinth check runs on a worker: on the UI thread it froze the window for the whole request.
    set_busy(app, t("Checking mods for the new version", "Modlar yeni sürüm için kontrol ediliyor"), &version, 0.0, false);
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let target = crate::engine::target_of(&inst.config);
            let ups = vesper_mods::apply::check_updates(&engine.api(), &manifest, &target).map_err(|e| e.to_string())?;
            let have: std::collections::HashSet<String> = ups.iter().map(|u| u.project_id.clone()).collect();
            for e in manifest.entries.iter().filter(|e| e.is_modrinth() && e.kind == vesper_mods::ContentKind::Mod && !have.contains(&e.project_id)) {
                let _ = vesper_mods::apply::set_enabled(&inst.dirs, &manifest, &e.project_id, false);
            }
            Ok::<_, String>(ups)
        },
        move |app, r| {
            app::clear_busy(app);
            match r {
                Ok(ups) => {
                    let reqs = vesper_mods::apply::update_requests(&ups);
                    if !reqs.is_empty() {
                        content::start_review(app, &shared2, reqs, app::ReviewOrigin::Updates, tf!("Update mods for {}", "Modları {} için güncelle", version));
                    }
                }
                // No answer: nothing was turned off; the mods can be updated later from Mods.
                Err(e) => toast(app, 1, t("Switched, but the mods were not checked", "Sürüm değişti ama modlar kontrol edilemedi"), &e),
            }
            content::load_content(app, &shared2);
        },
    );
}

fn refresh_runtimes(app: &AppWindow, shared: &Shared) {
    let dirs = shared.borrow().dirs().clone();
    app::spawn(
        &app.as_weak(),
        move || {
            let rts = vesper_core::install::list_runtimes(&dirs, &Platform::current());
            let cache = vesper_core::install::dir_size(&dirs.cache());
            (rts, cache)
        },
        |app, (rts, cache)| {
            let l = app.global::<Launcher>();
            l.set_runtimes(ModelRc::new(VecModel::from(
                rts.into_iter()
                    .map(|r| RuntimeData {
                        name: ss(&r.name),
                        detail: ss(format!(
                            "{} · {}",
                            crate::i18n::bytes(r.size_bytes),
                            r.binary.map(|b| b.display().to_string()).unwrap_or_else(|| t("incomplete", "eksik").into())
                        )),
                    })
                    .collect::<Vec<_>>(),
            )));
            l.set_cache_size(ss(crate::i18n::bytes(cache)));
        },
    );
}

fn java_download(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let engine = st.engine.clone();
    let game = st.current().map(|i| i.config.game_version.clone()).unwrap_or_else(|| "1.21.11".into());
    drop(st);
    set_busy(app, t("Downloading Java", "Java indiriliyor"), &game, 0.0, false);
    let weak = app.as_weak();
    let weak2 = weak.clone();
    let shared2 = crate::UiShared;
    app::spawn(
        &weak,
        move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let inst = vesper_core::install::Installer { http: &engine.http, dirs: &engine.dirs, platform: Platform::current(), concurrency: 8, cancel: &cancel };
            let v = inst.vanilla(&game).map_err(|e| e.to_string())?;
            inst.ensure_java(&v, None, &move |_, p| {
                let f = p.fraction();
                app::post(&weak2, move |app| app.global::<Launcher>().set_busy_progress(f));
            })
            .map_err(|e| e.to_string())
        },
        move |app, r| {
            app::clear_busy(app);
            match r {
                Ok(p) => toast(app, 0, t("Java is ready", "Java hazır"), &p.display().to_string()),
                Err(e) => toast(app, 1, t("Java download failed", "Java indirilemedi"), &e),
            }
            refresh_runtimes(app, &shared2);
        },
    );
}

/// The start-up check has shown the "new version" toast already.
static UPDATE_TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Public releases (GitHub API base of the repository that publishes launcher builds).
const RELEASES_API: &str = "https://api.github.com/repos/toprakeker/vesper-build";
/// Where users read the changelog and download releases.
pub const RELEASES_PAGE: &str = "https://github.com/toprakeker/vesper-build/releases";

fn check_launcher_update(app: &AppWindow, shared: &Shared, quiet: bool) {
    let http = shared.borrow().engine.http.clone();
    let beta = shared.borrow().engine.settings.update_channel == "beta";
    if !quiet {
        app.global::<Launcher>().set_update_status(ss(t("Checking for updates…", "Güncellemeler denetleniyor…")));
    }
    app::spawn(
        &app.as_weak(),
        move || {
            use vesper_core::meta::HttpGet;
            let url = if beta { format!("{RELEASES_API}/releases") } else { format!("{RELEASES_API}/releases/latest") };
            let url = url.as_str();
            match http.get(url) {
                Ok(b) => {
                    let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
                    let rel = if v.is_array() { v.get(0).cloned().unwrap_or_default() } else { v };
                    let tag = rel.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").trim_start_matches("launcher-v").trim_start_matches('v').to_string();
                    Ok(tag)
                }
                Err(e) => Err(e),
            }
        },
        move |app, r: vesper_core::Result<String>| {
            let current = env!("CARGO_PKG_VERSION");
            let status = match r {
                Ok(tag) if !tag.is_empty() && vesper_mods::fabric::compare(&tag, current) == Some(std::cmp::Ordering::Greater) => {
                    // Also on the quiet start-up check (once per session): otherwise only
                    // Settings > Updates ever said so.
                    if !quiet || !UPDATE_TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        toast(app, 2, &tf!("Vesper {} is available", "Vesper {} çıktı", tag), t("Get it from the releases page (Settings → Updates → Changelog).", "Sürümler sayfasından indir (Ayarlar → Güncellemeler → Değişiklikler)."));
                    }
                    tf!("Vesper {} is available (you have {}).", "Vesper {} çıktı (sende {} var).", tag, current)
                }
                Ok(_) => tf!("Up to date ({}).", "Güncel ({}).", current),
                Err(e) if e.is_not_found() => tf!("No launcher release is published yet (you have {}).", "Henüz yayınlanmış launcher sürümü yok (sende {} var).", current),
                Err(_) => t("Could not check for updates: no connection to GitHub.", "Güncellemeler denetlenemedi: GitHub'a bağlanılamadı.").into(),
            };
            if !quiet && !status.contains(" is available") && !status.contains(" çıktı") {
                toast(app, 2, t("Launcher updates", "Launcher güncellemeleri"), &status);
            }
            app.global::<Launcher>().set_update_status(ss(status));
        },
    );
}

fn refresh_login(app: &AppWindow, shared: &Shared) {
    if app.global::<Launcher>().get_busy() {
        return;
    }
    // A Microsoft account renews itself (MSA refresh -> Xbox -> Minecraft).
    let root = shared.borrow().dirs().root.clone();
    let reg = vesper_auth::accounts::Registry::load(&root);
    if let Some(e) = reg.active_entry().filter(|e| e.source == vesper_auth::accounts::Source::Microsoft) {
        if e.needs_sign_in {
            crate::account::start_sign_in(app, shared);
        } else {
            crate::account::refresh_microsoft(app, shared, e.uuid.clone());
        }
        return;
    }
    // No account yet: refreshing means signing in.
    crate::account::start_sign_in(app, shared);
}

fn export_instance(app: &AppWindow, shared: &Shared) {
    let Some(inst) = shared.borrow().current().cloned() else { return };
    let out_dir = directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| shared.borrow().dirs().root.join("exports"));
    let out = out_dir.join(format!("{}.mrpack", vesper_core::paths::sanitize(&inst.config.name)));
    set_busy(app, t("Exporting", "Dışa aktarılıyor"), &out.display().to_string(), 0.0, false);
    app::spawn(
        &app.as_weak(),
        move || {
            let _ = std::fs::create_dir_all(&out_dir);
            vesper_mods::mrpack::export(&inst.dirs, &inst.config.name, "1.0.0", &inst.config.game_version, inst.config.loader_version.as_deref(), &out)
                .map(|idx| (out, idx.files.len()))
                .map_err(|e| e.to_string())
        },
        |app, r| {
            app::clear_busy(app);
            match r {
                Ok((p, n)) => {
                    toast(app, 0, t("Pack exported", "Paket dışa aktarıldı"), &tf!("{} with {} Modrinth files", "{} ({} Modrinth dosyası)", p.display(), n));
                    let _ = system::open_path(p.parent().unwrap_or(&p));
                }
                Err(e) => toast(app, 1, t("Export failed", "Dışa aktarma başarısız"), &e),
            }
        },
    );
}

fn newest_mrpack() -> Option<std::path::PathBuf> {
    let dl = directories::UserDirs::new()?.download_dir()?.to_path_buf();
    std::fs::read_dir(dl)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".mrpack"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn import_pack(app: &AppWindow, shared: &Shared, path: String) {
    let p = std::path::PathBuf::from(path.trim().trim_matches('"'));
    let engine = shared.borrow().engine.clone();
    set_busy(app, t("Importing pack", "Paket içe aktarılıyor"), &p.display().to_string(), 0.0, false);
    let weak = app.as_weak();
    let weak2 = weak.clone();
    let shared2 = crate::UiShared;
    app::spawn(
        &weak,
        move || -> Result<String, String> {
            let idx = vesper_mods::mrpack::read_index(&p).map_err(|e| e.to_string())?;
            // Vesper instances run Fabric: a Forge/NeoForge/Quilt pack would import but never start.
            if !idx.dependencies.contains_key("fabric-loader")
                && let Some(other) = ["forge", "neoforge", "quilt-loader"].iter().find(|k| idx.dependencies.contains_key(**k))
            {
                return Err(tf!("This pack is made for {}. Vesper runs Fabric packs only.", "Bu paket {} için yapılmış. Vesper yalnızca Fabric paketlerini çalıştırır.", match *other {
                    "forge" => "Forge",
                    "neoforge" => "NeoForge",
                    _ => "Quilt",
                }));
            }
            let mut cfg = engine.new_config(&idx.name);
            cfg.game_version = idx.dependencies.get("minecraft").cloned().unwrap_or_else(|| "1.21.11".into());
            cfg.loader_version = idx.dependencies.get("fabric-loader").cloned();
            cfg.vesper_client = false;
            cfg.onboarded = true;
            let inst = engine.store().create(cfg).map_err(|e| e.to_string())?;
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let imported = vesper_mods::mrpack::import(&engine.http, &p, &inst.dirs, &cancel, &move |pr| {
                let f = pr.fraction();
                app::post(&weak2, move |app| app.global::<Launcher>().set_busy_progress(f));
            });
            if let Err(e) = imported {
                // No half-imported instance: it would only show up after the next start.
                let _ = engine.store().delete(&inst.id);
                return Err(e.to_string());
            }
            Engine::mark_template_done(&inst);
            Ok(inst.id)
        },
        move |app, r| {
            app::clear_busy(app);
            match r {
                Ok(id) => {
                    toast(app, 0, t("Pack imported", "Paket içe aktarıldı"), &id);
                    after_instances_changed(app, &shared2, Some(id));
                }
                Err(e) => toast(app, 1, t("Import failed", "İçe aktarma başarısız"), &e),
            }
        },
    );
}

fn disable_culprit(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let (Some(culprit), Some(inst)) = (st.crash_culprit.clone(), st.current().cloned()) else { return };
    drop(st);
    let mut done = None;
    if let Ok(rd) = std::fs::read_dir(inst.dirs.mods()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "jar") {
                if let Some(info) = vesper_mods::fabric::read_jar(&p) {
                    if info.id == culprit || info.provides.iter().any(|x| x == &culprit) {
                        let target = vesper_mods::manifest::disabled_path(&p);
                        if std::fs::rename(&p, &target).is_ok() {
                            done = Some(if info.name.is_empty() { info.id } else { info.name });
                        }
                        break;
                    }
                }
            }
        }
    }
    close_dialog(app, shared);
    match done {
        Some(name) => {
            toast(app, 0, &tf!("{} turned off", "{} kapatıldı", name), t("Press Play to try again. Turn it back on under Mods.", "Tekrar denemek için Oyna'ya bas. Modlar'dan geri açabilirsin."));
            content::load_content(app, shared);
        }
        None => toast(app, 1, t("Mod not found", "Mod bulunamadı"), &culprit),
    }
}
