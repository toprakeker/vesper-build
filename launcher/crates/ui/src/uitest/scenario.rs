//! The walk: a fresh public user (no Modrinth App, no Microsoft account) going through every page,
//! dialog and state with real clicks, typing, keys, scrolling and drags. Every `snap` renders the
//! frame, saves it and runs the layout checks.

use super::Ui;
use slint::Model;
use slint::platform::Key;
use std::cell::RefCell;
use std::rc::Rc;

const LONG_NAME: &str = "Çağlayan Şövalyeleri — Iğdır Ünlü Öğrenci Sunucusu 2026 Sezonu";

pub(super) fn page(ui: &Ui, nav: &str, p: i32) {
    if ui.app.get_page() != p {
        match nav {
            "Settings" | "Account" => {
                let label = if nav == "Settings" { "Settings" } else { "~Account: {}" };
                ui.click(label);
            }
            _ => {
                ui.click(nav);
            }
        }
        ui.pump(700);
    }
    if ui.app.get_page() != p {
        ui.fail("navigation", format!("clicking {nav} did not open page {p} (page {})", ui.app.get_page()));
        ui.app.set_page(p);
        ui.pump(700);
    }
}

/// Closes every overlay the way a user would (Escape), then by state as a fallback.
pub(super) fn reset(ui: &Ui) {
    for _ in 0..3 {
        ui.key(Key::Escape);
    }
    let l = ui.l();
    if ui.app.get_version_menu_open() {
        ui.app.set_version_menu_open(false);
    }
    l.set_browser_open(false);
    l.set_review_open(false);
    l.set_onboarding_open(false);
    l.set_import_open(false);
    l.set_dialog(0);
    l.set_msa_open(false);
    ui.app.set_toast_visible(false);
    ui.pump(500);
}

/// Clicks every control on the current state and reports the ones with no visible effect.
/// `back` re-creates the state before each click.
fn crawl(ui: &Ui, state: &str, back: &dyn Fn(&Ui)) {
    if !ui.crawl {
        return;
    }
    *ui.step.borrow_mut() = format!("crawl {state}");
    back(ui);
    ui.pump(1500);
    back(ui);
    ui.pump(600);
    let t = ui.tree();
    let mut seen = std::collections::HashSet::new();
    let ctrls: Vec<_> = super::probe::clickable(&t).into_iter().filter(|(l, r, _)| seen.insert(format!("{l}|{r}"))).collect();
    let skip = ["Close", "Kapat", "Minimise", "Maximise", "Restore", "Küçült", "Büyüt"];
    for (label, role, rect) in ctrls.iter().take(60) {
        if skip.contains(&label.as_str()) && rect.y < 120.0 {
            continue;
        }
        back(ui);
        // Positions move when earlier clicks removed rows: look the control up again.
        let now = super::probe::clickable(&ui.tree());
        let Some((_, _, rect)) = now.iter().find(|(l, r, _)| l == label && r == role).or_else(|| now.iter().find(|(l, _, _)| l == label)).cloned() else {
            continue;
        };
        let _ = rect;
        let (x, y) = rect.center();
        ui.move_to(x, y);
        ui.pump(500);
        let before_state = ui.state_key();
        let before = ui.render();
        ui.click_xy(x, y);
        ui.pump(800);
        let after_state = ui.state_key();
        let after = ui.render();
        let diff = before.iter().zip(after.iter()).filter(|(a, b)| (a.r as i32 - b.r as i32).abs() + (a.g as i32 - b.g as i32).abs() + (a.b as i32 - b.b as i32).abs() > 24).count();
        if before_state == after_state && diff < 40 {
            ui.note("fail", "dead-control", format!("{role} \"{label}\" on {state}: click had no visible effect"));
            let (w, h) = ui.phys();
            let n = ui.shots.borrow().len();
            ui.save(&format!("dead-{state}-{n}-before"), &before, w, h);
            ui.save(&format!("dead-{state}-{n}-after"), &after, w, h);
            ui.shots.borrow_mut().push(format!("dead-{state}-{n}"));
        }
        reset(ui);
    }
    back(ui);
}

/// Opens a settings section by clicking it in the sidebar; scrolls the sidebar when the item is
/// below the fold (small windows).
pub(super) fn section(ui: &Ui, label: &str, idx: i32) {
    if ui.find(label).is_none() {
        let (_, h) = ui.logical();
        for _ in 0..4 {
            ui.scroll_at(ui.cfg_side_x(), h * 0.6, if idx >= 7 { -400.0 } else { 400.0 });
            if ui.find(label).is_some() {
                break;
            }
        }
    }
    if ui.find(label).is_some() {
        ui.click(label);
    } else {
        ui.note("info", "harness", format!("settings section \"{label}\" not reachable by scrolling"));
        ui.app.set_settings_section(idx);
    }
    ui.pump(400);
    if ui.app.get_settings_section() != idx {
        ui.fail("navigation", format!("clicking settings section {label} did not open it"));
        ui.app.set_settings_section(idx);
    }
}

/// Clicks a control in the settings body, scrolling it into view first (small windows).
pub(super) fn click_scrolling(ui: &Ui, label: &str) -> bool {
    let (w, h) = ui.logical();
    for _ in 0..5 {
        if ui.find(label).is_some() {
            return ui.click(label);
        }
        ui.scroll_at(w * 0.65, h * 0.7, -240.0);
    }
    ui.click(label)
}

#[allow(dead_code)]
fn wait_idle(ui: &Ui, secs: f32) {
    ui.wait("background work finished", secs, |u| !u.l().get_busy());
}

pub fn full(ui: &Ui, _frame: &Rc<RefCell<Vec<String>>>) {
    let (lw, lh) = ui.logical();
    // ---------------- First run: fresh user, no account.
    ui.wait("account check finished", 20.0, |u| !u.app.get_loading());
    ui.pump(1500);
    ui.snap("01-home-first-run");
    ui.hover("Sign in to play");
    ui.snap("02-home-play-hover-no-account");
    ui.click("Sign in to play");
    ui.pump(800);
    if ui.app.get_page() != 4 {
        ui.note("fail", "first-run", format!("\"Sign in to play\" did not open the Accounts page (page {})", ui.app.get_page()));
    }
    ui.snap("03-home-play-click-no-account");
    page(ui, "Home", 0);
    if ui.click("Instance") {
        ui.snap("04-home-instance-menu");
        ui.key(Key::Escape);
        ui.pump(400);
        if ui.app.get_version_menu_open() {
            ui.note("fail", "keyboard", "Escape does not close the instance menu".into());
            ui.click_xy(lw - 20.0, lh / 2.0);
        }
    }
    reset(ui);
    // Keyboard on Home: Tab focus and Ctrl shortcuts.
    keyboard_walk(ui, "home");
    ui.chord(Key::Control, "2");
    ui.pump(700);
    if ui.app.get_page() != 1 {
        ui.note("fail", "keyboard", format!("Ctrl+2 did not open Instances (page {})", ui.app.get_page()));
    }
    ui.chord(Key::Control, "1");
    ui.pump(700);

    // ---------------- Accounts + Microsoft sign-in (mock: first attempt "not approved", then OK).
    page(ui, "Account", 4);
    ui.snap("10-accounts-empty");
    if ui.click("Add Microsoft account") {
        ui.pump(100);
        ui.snap("11-signin-requesting");
        ui.wait("device code shown", 10.0, |u| u.l().get_msa_stage() == 1);
        ui.snap("12-signin-code");
        ui.click("Copy");
        ui.pump(300);
        ui.snap("13-signin-code-copied");
        let before = crate::system::side_effects().len();
        ui.click("~Open {}");
        ui.pump(300);
        if !crate::system::side_effects()[before..].iter().any(|e| e.starts_with("open_url")) {
            ui.note("fail", "dead-control", "\"Open microsoft.com/link\" did not open the browser".into());
        }
        ui.wait("sign-in result", 20.0, |u| u.l().get_msa_stage() >= 4);
        ui.snap("14-signin-not-approved");
        ui.key(Key::Escape);
        ui.pump(500);
        if ui.l().get_msa_open() {
            ui.note("fail", "keyboard", "Escape does not close the sign-in dialog".into());
        } else {
            ui.click("Add Microsoft account");
        }
        if !ui.l().get_msa_open() {
            ui.click("Add Microsoft account");
        }
        ui.wait("second sign-in done", 25.0, |u| u.l().get_msa_stage() == 4);
        ui.snap("15-signin-done");
        ui.click("Done");
        ui.pump(800);
    }
    ui.wait("account ready", 10.0, |u| u.app.get_can_play());
    ui.snap("16-accounts-signed-in");
    crawl(ui, "accounts", &|u| {
        reset(u);
        page(u, "Account", 4);
    });

    // ---------------- Instances: create (unicode + long name), rename, duplicate, delete.
    reset(ui);
    page(ui, "Instances", 1);
    ui.snap("20-instances");
    ui.click("New instance");
    ui.pump(400);
    ui.snap("21-new-instance-dialog");
    let focused_input = ui.tree().nodes.iter().any(|n| matches!(&n.kind, super::probe::Kind::Input { focused: true, .. }));
    if !focused_input {
        ui.note("fail", "keyboard", "the New instance name field is not focused when the dialog opens".into());
        ui.click("~");
    }
    // Select the proposed name and type a long Turkish one.
    focus_dialog_field(ui);
    ui.clear_field(40);
    ui.type_text(LONG_NAME);
    ui.snap("22-new-instance-long-name");
    ui.key(Key::Return);
    ui.wait("instance created", 10.0, |u| u.l().get_dialog() == 0);
    ui.pump(800);
    ui.snap("23-instances-long-name-created");
    ui.click("Rename");
    ui.pump(400);
    ui.snap("24-rename-dialog");
    ui.key(Key::Escape);
    ui.pump(400);
    if ui.l().get_dialog() != 0 {
        ui.note("fail", "keyboard", "Escape does not close the rename dialog after it opened".into());
        reset(ui);
    }
    ui.click("Duplicate");
    ui.pump(400);
    focus_dialog_field(ui);
    ui.key(Key::Return);
    ui.wait("duplicate done", 15.0, |u| u.l().get_dialog() == 0 && !u.l().get_busy());
    ui.pump(800);
    ui.snap("25-instances-duplicated");
    // Empty name: the Create button must be disabled and Enter must not create a nameless instance.
    let before = ui.l().get_instances().row_count();
    ui.click("New instance");
    ui.pump(400);
    focus_dialog_field(ui);
    ui.clear_field(40);
    ui.key(Key::Return);
    ui.pump(600);
    if ui.l().get_instances().row_count() != before {
        ui.note("fail", "validation", "Enter with an empty name created an instance".into());
    }
    ui.snap("26-new-instance-empty-name");
    reset(ui);
    ui.click("Delete");
    ui.pump(400);
    ui.snap("27-delete-confirm");
    ui.click("~Delete");
    ui.wait("deleted", 10.0, |u| u.l().get_dialog() == 0);
    ui.pump(800);
    ui.snap("28-instances-after-delete");
    // Many instances: the Home shelf and the instance menu must stay usable.
    for i in 0..5 {
        ui.click("New instance");
        ui.pump(300);
        focus_dialog_field(ui);
        ui.clear_field(40);
        ui.type_text(&format!("Test {i} {}", if i == 2 { "with a fairly long instance name" } else { "" }));
        ui.key(Key::Return);
        ui.wait("instance created", 10.0, |u| u.l().get_dialog() == 0);
    }
    ui.pump(600);
    ui.snap("29-instances-many");
    if let Some(r) = ui.tree().nodes.iter().find(|n| matches!(n.kind, super::probe::Kind::Flick)).map(|n| n.vis) {
        let (x, y) = r.center();
        ui.scroll_at(x, y, -600.0);
        ui.snap("29b-instances-many-scrolled");
    }
    page(ui, "Home", 0);
    ui.snap("30-home-many-instances");
    if ui.click("Instance") {
        ui.snap("31-home-instance-menu-many");
        reset(ui);
    }
    crawl(ui, "instances", &|u| {
        reset(u);
        page(u, "Instances", 1);
    });

    // ---------------- Mods page, every tab, then the Modrinth browser.
    reset(ui);
    page(ui, "Mods", 2);
    ui.snap("40-mods-empty");
    for (i, tab) in ["Resource packs", "Shaders", "Worlds", "Screenshots", "Logs", "Mods"].iter().enumerate() {
        ui.click_in_page(tab);
        ui.pump(500);
        ui.snap(&format!("41-mods-tab-{i}-{}", tab.to_lowercase().replace(' ', "-")));
    }
    ui.click("Add content");
    ui.wait("search results", 15.0, |u| !u.l().get_browse_loading() && u.l().get_browse_results().row_count() > 0);
    ui.snap("42-browser-results");
    ui.type_text("sodium");
    ui.pump(1200);
    ui.wait("search finished", 10.0, |u| !u.l().get_browse_loading());
    ui.snap("43-browser-search-typed");
    ui.key(Key::Escape);
    ui.pump(500);
    if ui.l().get_browser_open() {
        ui.note("fail", "keyboard", "Escape does not close the mod browser while the search field has focus".into());
        ui.click("Close");
    }
    ui.click("Add content");
    ui.pump(300);
    search(ui, "long");
    ui.wait("results", 15.0, |u| !u.l().get_browse_loading() && u.l().get_browse_results().row_count() > 0);
    ui.click("~Extremely Long Project Name");
    ui.wait("versions", 10.0, |u| !u.l().get_versions_loading());
    ui.snap("44-browser-long-name-selected");
    search(ui, "türkçe");
    ui.click("~Türkçe Arayüz");
    ui.wait("versions", 10.0, |u| !u.l().get_versions_loading());
    ui.snap("45-browser-turkish-selected");
    // Scroll to the bottom and page.
    search(ui, "");
    if let Some(r) = ui.find("~Filler mod").or_else(|| ui.find("~Sodium")) {
        let (x, y) = r.center();
        ui.scroll_at(x, y, -4000.0);
        ui.snap("46-browser-scrolled-bottom");
        if ui.click("Load more") {
            ui.wait("page 2", 10.0, |u| !u.l().get_browse_loading());
            ui.scroll_at(x, y, -6000.0);
            ui.snap("47-browser-page-2");
        }
    }
    // Sort popup.
    if ui.click("Relevance") {
        ui.pump(300);
        ui.snap("48-browser-sort-open");
        ui.key(Key::Escape);
        ui.pump(300);
    }
    ui.click_in_page("Resource packs");
    ui.wait("packs", 10.0, |u| !u.l().get_browse_loading());
    ui.snap("49-browser-resource-packs");
    ui.click_in_page("Mods");
    ui.wait("mods", 10.0, |u| !u.l().get_browse_loading());
    // Error and empty states.
    search(ui, "error500");
    ui.snap("50-browser-api-error");
    search(ui, "zzzz-nothing-matches");
    ui.snap("51-browser-no-results");
    // Install with dependencies (Iris needs Sodium, suggests Mod Menu).
    search(ui, "iris");
    ui.click("~Iris Shaders");
    ui.wait("versions", 10.0, |u| !u.l().get_versions_loading());
    ui.click("Install");
    ui.wait("install plan", 15.0, |u| u.l().get_review_open() && !u.l().get_review_loading());
    ui.snap("52-review-dependencies");
    ui.click("Mod Menu");
    ui.pump(300);
    ui.snap("53-review-optional-checked");
    ui.click("~Install");
    ui.wait("installed", 25.0, |u| !u.l().get_review_open() && !u.l().get_busy());
    ui.pump(600);
    ui.snap("54-after-install-toast");
    reset(ui);
    page(ui, "Mods", 2);
    ui.click_in_page("Mods");
    ui.wait("content loaded", 10.0, |u| !u.l().get_content_loading());
    ui.snap("55-mods-installed");
    // Long dependency list (Extremely long project + Turkish + optional emoji).
    ui.click("Add content");
    ui.wait("results", 15.0, |u| !u.l().get_browse_loading());
    search(ui, "long");
    ui.click("~Extremely Long Project Name");
    ui.wait("versions", 10.0, |u| !u.l().get_versions_loading());
    ui.click("Install");
    ui.wait("install plan", 15.0, |u| u.l().get_review_open() && !u.l().get_review_loading());
    ui.snap("56-review-long-names");
    reset(ui);
    // Toggle + remove a mod.
    page(ui, "Mods", 2);
    ui.click_in_page("Mods");
    ui.wait("content loaded", 10.0, |u| !u.l().get_content_loading());
    if ui.click("Iris Shaders") {
        ui.pump(600);
        ui.snap("57-mod-toggled-off");
    }
    if ui.click_remove("Sodium") {
        ui.pump(800);
        ui.snap("58-remove-dependency-prompt");
        reset(ui);
    }
    crawl(ui, "mods", &|u| {
        reset(u);
        page(u, "Mods", 2);
        u.l().invoke_set_content_tab(0);
        u.pump(300);
        u.wait("content loaded", 10.0, |u| !u.l().get_content_loading());
    });

    // ---------------- First Play: onboarding picker, then the game files (the mock stops there).
    reset(ui);
    page(ui, "Home", 0);
    ui.click("Play");
    ui.wait("picker", 15.0, |u| u.l().get_onboarding_open() && !u.l().get_presets_loading());
    ui.snap("60-onboarding");
    if let Some(r) = ui.find("~Sodium") {
        let (x, y) = r.center();
        ui.scroll_at(x, y, -800.0);
        ui.snap("61-onboarding-scrolled");
    }
    ui.click("Install selected");
    ui.wait("plan", 20.0, |u| u.l().get_review_open() || !u.l().get_onboarding_open());
    ui.snap("62-onboarding-review");
    if ui.l().get_review_open() {
        ui.click("~Install");
    }
    ui.wait("play attempt finished", 60.0, |u| !u.l().get_busy() && !u.app.get_launching() && !u.l().get_review_open());
    ui.pump(1500);
    ui.snap("63-play-error-game-files");
    reset(ui);
    // Java missing: an instance Java path that does not exist.
    page(ui, "Settings", 3);
    section(ui, "Memory & Java", 9);
    ui.pump(400);
    if let Some(r) = ui.find("~Automatic") {
        let (x, y) = r.center();
        ui.click_xy(x, y);
        ui.type_text("/nonexistent/java/bin/java");
        ui.key(Key::Return);
        ui.pump(600);
    }
    page(ui, "Home", 0);
    ui.click("Play");
    ui.wait("play attempt finished", 30.0, |u| !u.l().get_busy() && !u.app.get_launching());
    ui.pump(1200);
    ui.snap("64-play-java-missing");
    reset(ui);

    // ---------------- Settings: every section, every control.
    page(ui, "Settings", 3);
    let sections = [
        "General", "Launching", "Account", "Java", "Downloads & storage", "Updates", "About", "Profile", "Version", "Memory & Java", "Game window", "Advanced",
    ];
    for (i, s) in sections.iter().enumerate() {
        section(ui, s, i as i32);
        ui.pump(200);
        ui.snap(&format!("70-settings-{i:02}-{}", s.to_lowercase().replace([' ', '&'], "-")));
        let (w, h) = ui.logical();
        // Scroll the section body to its end.
        ui.scroll_at(w * 0.7, h * 0.7, -3000.0);
        ui.snap(&format!("70-settings-{i:02}-bottom"));
        ui.scroll_at(w * 0.7, h * 0.7, 3000.0);
    }
    section(ui, "General", 0);
    ui.pump(300);
    ui.click("English");
    ui.pump(600);
    ui.click("Türkçe");
    ui.pump(900);
    ui.snap("71-settings-language-turkish");
    ui.click("English");
    ui.pump(900);
    if ui.cfg.lang == "tr" {
        ui.click("Türkçe");
        ui.pump(900);
    }
    ui.click("Animations");
    ui.pump(300);
    ui.click("Animations");
    section(ui, "Launching", 1);
    ui.click("Keep open");
    click_scrolling(ui, "Start with the computer");
    ui.pump(300);
    ui.snap("72-settings-launching-changed");
    click_scrolling(ui, "Start with the computer");
    section(ui, "Memory & Java", 9);
    ui.pump(300);
    if let Some(r) = ui.find("Memory") {
        ui.drag((r.x + r.w * 0.2, r.y + r.h / 2.0), (r.x + r.w * 0.6, r.y + r.h / 2.0));
        ui.snap("73-settings-memory-dragged");
    }
    // Search.
    if let Some(r) = ui.find("~Search settings").or_else(|| ui.find("~Ayarlarda ara")) {
        let (x, y) = r.center();
        ui.click_xy(x, y);
        ui.type_text("java");
        ui.pump(600);
        ui.snap("74-settings-search-java");
        ui.clear_field(8);
        ui.type_text("zzzz");
        ui.pump(600);
        ui.snap("75-settings-search-nothing");
        ui.clear_field(8);
        ui.pump(300);
    }
    section(ui, "Updates", 5);
    ui.click("Check now");
    ui.pump(1500);
    ui.snap("76-settings-update-check");
    crawl(ui, "settings-general", &|u| {
        reset(u);
        page(u, "Settings", 3);
        u.app.set_settings_section(0);
        u.pump(300);
    });
    crawl(ui, "settings-storage", &|u| {
        reset(u);
        page(u, "Settings", 3);
        u.app.set_settings_section(4);
        u.pump(300);
    });

    // ---------------- Import from another launcher (nothing installed for a fresh user).
    reset(ui);
    page(ui, "Instances", 1);
    ui.click("From another launcher");
    ui.pump(1500);
    ui.snap("80-import-nothing-found");
    if let Some(r) = ui.find("~Look in this folder") {
        let _ = r;
        // Type a path that does not exist into the path field and scan.
        if let Some(f) = ui.tree().nodes.iter().rev().find(|n| matches!(n.kind, super::probe::Kind::Input { .. }) && n.vis.area() > 10.0).map(|n| n.vis) {
            let (x, y) = f.center();
            ui.click_xy(x, y);
            ui.type_text("/no/such/launcher/folder");
        }
        ui.click("~Look in this folder");
        ui.pump(1500);
        ui.snap("81-import-bad-path");
    }
    reset(ui);

    // ---------------- Task status pill, folder watcher, log jump button, no Modrinth App login.
    reset(ui);
    super::fixes::run(ui);
    reset(ui);

    // ---------------- Window controls, toast, resizing.
    ui.click("Minimise");
    ui.click("Maximise");
    ui.click("Close");
    let ev = ui.frame_events.borrow().len();
    let _ = ev;
    page(ui, "Home", 0);
    for (w, h, name) in [(lw * 0.82, lh * 0.82, "90-resized-smaller"), (lw, lh, "91-resized-back")] {
        ui.resize_logical(w, h);
        ui.snap(name);
    }
    reset(ui);
    // Disk not writable: instance creation must fail with a message, not silently.
    let inst_dir = ui.home.join("vesper").join("instances");
    readonly(&inst_dir, true);
    page(ui, "Instances", 1);
    ui.click("New instance");
    ui.pump(300);
    focus_dialog_field(ui);
    ui.clear_field(40);
    ui.type_text("Disk full test");
    ui.key(Key::Return);
    ui.pump(1500);
    ui.snap("92-disk-not-writable");
    readonly(&inst_dir, false);
    reset(ui);
}

pub(super) fn readonly(p: &std::path::Path, on: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 }));
    }
    #[cfg(not(unix))]
    {
        if let Ok(m) = std::fs::metadata(p) {
            let mut perm = m.permissions();
            perm.set_readonly(on);
            let _ = std::fs::set_permissions(p, perm);
        }
    }
}

pub(super) fn focus_dialog_field(ui: &Ui) {
    let t = ui.tree();
    let sc = super::probe::scrim(&t);
    if let Some(f) = t.nodes.iter().enumerate().rev().find(|(i, n)| matches!(n.kind, super::probe::Kind::Input { .. }) && n.vis.area() > 10.0 && !super::probe::covered(&t, sc, *i)).map(|(_, n)| n.vis) {
        let (x, y) = f.center();
        ui.click_xy(x, y);
    }
}

pub(super) fn search(ui: &Ui, q: &str) {
    let t = ui.tree();
    let sc = super::probe::scrim(&t);
    if let Some(f) = t.nodes.iter().enumerate().find(|(i, n)| matches!(n.kind, super::probe::Kind::Input { .. }) && n.vis.area() > 10.0 && !super::probe::covered(&t, sc, *i)).map(|(_, n)| n.vis) {
        let (x, y) = f.center();
        ui.click_xy(x, y);
        ui.clear_field(40);
        ui.type_text(q);
        ui.pump(1200);
        ui.wait("search finished", 10.0, |u| !u.l().get_browse_loading());
    }
}

/// Tab through the page: which controls get focus and whether the focus is visible.
pub(super) fn keyboard_walk(ui: &Ui, state: &str) {
    *ui.step.borrow_mut() = format!("keyboard {state}");
    let mut stops = Vec::new();
    let mut visible = 0;
    for _ in 0..30 {
        let before = ui.render();
        ui.key(Key::Tab);
        ui.pump(300);
        let after = ui.render();
        let t = ui.tree();
        if let Some(f) = t.focus {
            let name = super::probe::owner_label(&t, f);
            if !stops.contains(&name) {
                stops.push(name);
            }
            let diff = before.iter().zip(after.iter()).filter(|(a, b)| a.r.abs_diff(b.r) as u32 + a.g.abs_diff(b.g) as u32 + a.b.abs_diff(b.b) as u32 > 30).count();
            if diff > 20 {
                visible += 1;
            }
        }
    }
    let controls = super::probe::clickable(&ui.tree()).len();
    ui.snap(&format!("06-keyboard-{state}"));
    if stops.len() < 3 && controls > 5 {
        ui.note("fail", "keyboard", format!("Tab reaches {} of {controls} controls on {state} ({:?})", stops.len(), stops));
    } else if visible == 0 {
        ui.note("fail", "keyboard", format!("Tab moves focus on {state} but no focus indicator is drawn"));
    } else {
        ui.note("info", "keyboard", format!("Tab order on {state}: {}", stops.join(" → ")));
    }
    ui.key(Key::Escape);
}

/// Short walk for the no-network and Modrinth-down runs.
pub fn errors(ui: &Ui) {
    ui.wait("account check finished", 20.0, |u| !u.app.get_loading());
    ui.pump(1500);
    ui.snap("01-home");
    page(ui, "Account", 4);
    if ui.click("Add Microsoft account") {
        ui.wait("sign-in result", 20.0, |u| u.l().get_msa_stage() >= 4);
        ui.snap("02-signin-error");
        reset(ui);
    }
    page(ui, "Mods", 2);
    ui.click("Add content");
    ui.wait("search finished", 20.0, |u| !u.l().get_browse_loading());
    ui.snap("03-browser-error");
    ui.click("Close");
    ui.pump(400);
    page(ui, "Settings", 3);
    section(ui, "Updates", 5);
    ui.click("Check now");
    ui.pump(2500);
    ui.snap("04-update-check-error");
    ui.click("Version");
    ui.pump(400);
    ui.snap("05-settings-version-offline");
    page(ui, "Instances", 1);
    ui.click("From another launcher");
    ui.pump(1200);
    ui.snap("06-import");
    reset(ui);
    page(ui, "Home", 0);
    ui.snap("07-home-end");
}
