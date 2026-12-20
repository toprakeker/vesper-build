//! Deep QA walk (2026-12-20, docs/QA-LAUNCHER-2026-12-20.md): state that goes stale, double clicks,
//! cancellations, installs (dependencies, duplicate jars, a failing download), pack import, version
//! switch, language switch, settings search, shortcuts under dialogs, idle redraws, memory and list
//! scrolling cost. Each finding id (Q01...) matches the report table.
//!
//! Severity: `fail` = a regression check for something fixed in that round (fails CI), `warn` = a
//! finding left open on purpose (in the report, not a CI failure), `info` = measurements.

use super::Ui;
use super::Walk;
use super::probe;
use super::scenario::{focus_dialog_field, page, reset, search, section};
use slint::{ComponentHandle, Model};
use slint::platform::Key;
use std::io::Write;
use std::time::Instant;

/// Visible, uncovered text on screen.
fn texts(ui: &Ui) -> Vec<String> {
    let t = ui.tree();
    let sc = probe::scrim(&t);
    t.nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| match &n.kind {
            probe::Kind::Text(ti) if n.vis.area() > 1.0 && n.opacity > 0.5 && !probe::covered(&t, sc, i) => Some(ti.text.clone()),
            _ => None,
        })
        .collect()
}

fn shows(ui: &Ui, part: &str) -> bool {
    texts(ui).iter().any(|s| s.contains(part))
}

/// Clicks the topmost visible text node that equals `text`.
fn click_text(ui: &Ui, text: &str) -> bool {
    let t = ui.tree();
    let hit = t.nodes.iter().rev().find(|n| matches!(&n.kind, probe::Kind::Text(ti) if ti.text == text) && n.vis.area() > 1.0 && n.opacity > 0.5).map(|n| n.vis);
    match hit {
        Some(r) => {
            let (x, y) = r.center();
            ui.click_xy(x, y);
            true
        }
        None => false,
    }
}

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok()))
        .map(|kb| kb / 1024.0)
        .unwrap_or(0.0)
}

/// Frames the window draws on its own over `ticks` x 16 ms with no input (an idle window should
/// draw none: every frame is CPU the user pays for while the launcher sits in the background).
fn idle_draws(ui: &Ui, ticks: u32) -> u32 {
    let (w, h) = ui.phys();
    let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
    ui.window.draw_if_needed(|r| {
        r.render(&mut buf, w as usize);
    });
    let mut n = 0;
    for _ in 0..ticks {
        ui.pump(16);
        if ui.window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        }) {
            n += 1;
        }
    }
    n
}

fn mods_dir() -> Option<std::path::PathBuf> {
    crate::UiShared.borrow().current().map(|i| i.dirs.mods())
}

/// A minimal Fabric mod jar.
fn write_jar(path: &std::path::Path, id: &str, name: &str) {
    let f = std::fs::File::create(path).expect("jar");
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("fabric.mod.json", opts).unwrap();
    let _ = z.write_all(serde_json::json!({ "schemaVersion": 1, "id": id, "version": "1.0.0", "name": name }).to_string().as_bytes());
    z.finish().unwrap();
}

fn jar_ids(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"))
                .filter_map(|e| vesper_mods::fabric::read_jar(&e.path()).map(|i| (i.id, e.file_name().to_string_lossy().into_owned())))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn reload_content(ui: &Ui) {
    // Harness: the Mods list only re-reads the folder on instance switch / install (known,
    // reported by the owner, fixed elsewhere), so the walk asks for the reload itself.
    crate::content::load_content(&ui.app, &crate::UiShared);
    ui.wait("content loaded", 20.0, |u| !u.l().get_content_loading());
}

fn browse_titles(ui: &Ui) -> Vec<String> {
    let m = ui.l().get_browse_results();
    (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| r.title.to_string()).collect()
}

fn write_pack(path: &std::path::Path, name: &str, deps: serde_json::Value, files: serde_json::Value) {
    let f = std::fs::File::create(path).expect("pack");
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("modrinth.index.json", opts).unwrap();
    let idx = serde_json::json!({ "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": name, "files": files, "dependencies": deps });
    let _ = z.write_all(idx.to_string().as_bytes());
    z.finish().unwrap();
}

/// The prompt pre-fills the newest pack in Downloads when the OS knows that folder; otherwise the
/// path is typed like a user would.
fn enter_pack_path(ui: &Ui, path: &std::path::Path) {
    focus_dialog_field(ui);
    if ui.l().get_dialog_input().trim() != path.display().to_string() {
        ui.clear_field(ui.l().get_dialog_input().chars().count() + 2);
        ui.type_text(&path.display().to_string());
    }
    ui.key(Key::Return);
}

fn sign_in(ui: &Ui) {
    page(ui, "Account", 4);
    // The mock refuses the first Minecraft login ("waiting for Mojang"), the next one works.
    for _ in 0..3 {
        if ui.l().get_has_account() && ui.app.get_can_play() {
            break;
        }
        reset(ui);
        page(ui, "Account", 4);
        ui.pump(600);
        ui.click("Add Microsoft account");
        ui.wait("sign-in result", 30.0, |u| u.l().get_msa_stage() >= 4);
        ui.pump(800);
        ui.wait("account saved", 10.0, |u| u.l().get_msa_stage() != 4 || u.app.get_can_play() || !u.app.get_loading());
        reset(ui);
        ui.pump(800);
    }
    ui.wait("account ready", 15.0, |u| u.app.get_can_play());
}

pub fn run(ui: &Ui) {
    let slow = ui.cfg.walk == Walk::QaSlow;
    let tr = ui.cfg.lang == "tr";
    ui.wait("account check finished", 30.0, |u| !u.app.get_loading());
    ui.pump(3000);
    ui.snap("q00-home-start");

    // Q13: a newer launcher release exists (mock) and the start-up check found it: is the user told?
    let status = ui.l().get_update_status().to_string();
    ui.note("info", "qa", format!("start-up update status: {status:?}"));
    if status.contains("9.9.0") && !ui.app.get_toast_title().contains("9.9.0") && !shows(ui, "9.9.0") {
        ui.note("fail", "qa-update-silent", "Q13 a newer launcher (9.9.0) was found at start-up, but nothing outside Settings > Updates says so (no toast, badge or Home hint)".into());
    }

    // Q07: Ctrl+Enter with no account must lead to sign-in like the button, not run Play.
    let enter: slint::SharedString = Key::Return.into();
    ui.chord(Key::Control, enter.as_str());
    ui.pump(1500);
    ui.snap("q01-ctrl-enter-no-account");
    if ui.app.get_page() != 4 {
        ui.note("fail", "qa-shortcut", format!("Q07 Ctrl+Enter without an account did not open Accounts (page {}, toast \"{}\")", ui.app.get_page(), ui.app.get_toast_title()));
    }
    reset(ui);
    page(ui, "Home", 0);

    // Q16: idle redraws per page (60 ticks = ~1 s of mock time).
    for (nav, p) in [("Home", 0), ("Instances", 1), ("Mods", 2), ("Settings", 3), ("Account", 4)] {
        page(ui, nav, p);
        ui.pump(2500);
        let n = idle_draws(ui, 60);
        ui.note("info", "qa-idle", format!("{nav}: {n} self-driven frames in 60 idle ticks"));
        if n > 6 {
            ui.note("warn", "qa-idle-redraw", format!("Q16 the {nav} page keeps redrawing while idle ({n} of 60 ticks; animations active: {})", ui.app.window().has_active_animations()));
        }
    }

    sign_in(ui);
    ui.snap("q02-signed-in");

    // Q08: Ctrl+digit while a dialog is open switches the page behind it (a confirm dialog: the
    // focus is on its Cancel button, so the keys reach the window's shortcut scope).
    reset(ui);
    page(ui, "Instances", 1);
    ui.click("Delete");
    ui.pump(500);
    ui.chord(Key::Control, "3");
    ui.pump(700);
    ui.snap("q03-ctrl3-under-delete-confirm");
    if ui.l().get_dialog() != 0 && ui.app.get_page() != 1 {
        ui.note("fail", "qa-shortcut", format!("Q08 Ctrl+3 with the Delete confirm open switched the page behind it to {}", ui.app.get_page()));
    }
    reset(ui);

    // Q01: the browser opened from the Resource packs tab must list resource packs.
    page(ui, "Mods", 2);
    ui.l().invoke_set_content_tab(0);
    ui.pump(300);
    ui.click("Add content");
    ui.wait("mod results", 15.0, |u| !u.l().get_browse_loading() && u.l().get_browse_results().row_count() > 0);
    ui.click("Close");
    ui.pump(400);
    ui.click_in_page("Resource packs");
    ui.pump(400);
    ui.click("Add content");
    ui.pump(600);
    ui.wait("pack results", 15.0, |u| !u.l().get_browse_loading());
    ui.snap("q04-browser-from-packs-tab");
    let titles = browse_titles(ui);
    if titles.iter().any(|t| t.starts_with("Filler mod")) || !titles.iter().any(|t| t.starts_with("Filler resourcepack")) {
        ui.note("fail", "qa-stale-browser", format!("Q01 browser opened from Resource packs shows {} (kind pill {}), not resource packs", titles.iter().find(|t| t.starts_with("Filler")).cloned().unwrap_or_default(), ui.l().get_browser_kind()));
    }
    reset(ui);
    ui.click_in_page("Mods");
    ui.pump(300);

    // Q02: "Load more" clicked twice quickly must add one page, not skip one.
    ui.click("Add content");
    ui.wait("results", 15.0, |u| !u.l().get_browse_loading() && u.l().get_browse_results().row_count() > 0);
    search(ui, "");
    if let Some(r) = ui.find("~Filler mod").or_else(|| ui.find("~Sodium")) {
        let (x, y) = r.center();
        ui.scroll_at(x, y, -4000.0);
        if let Some(b) = ui.find("Load more") {
            let (bx, by) = b.center();
            ui.click_xy(bx, by);
            ui.pump(40);
            ui.click_xy(bx, by);
            ui.wait("next page", 15.0, |u| !u.l().get_browse_loading());
            ui.pump(800);
            ui.wait("next page", 15.0, |u| !u.l().get_browse_loading());
            ui.scroll_at(x, y, -6000.0);
            ui.snap("q05-load-more-double-click");
            let titles = browse_titles(ui);
            let mut seen = std::collections::HashSet::new();
            let dups = titles.iter().filter(|t| !seen.insert((*t).clone())).count();
            // Mock corpus: hits 8.. are "Filler mod <i>"; the first two pages are 0..40 in order.
            let missing: Vec<String> = (8..40).map(|i| format!("Filler mod {i}")).filter(|w| !titles.contains(w)).collect();
            if titles.len() != 40 || dups > 0 || !missing.is_empty() {
                ui.note("fail", "qa-double-click", format!("Q02 two quick clicks on Load more: {} results ({} duplicates, missing {:?}), expected 40 in order", titles.len(), dups, missing.iter().take(4).collect::<Vec<_>>()));
            }
        } else {
            ui.note("info", "harness", "Load more not found".into());
        }
    }

    // Q03: versions that fail to load must not read "no version for your Minecraft version".
    search(ui, "zoom");
    if let Some(m) = &ui.mock {
        m.state.versions_down.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ui.click("~Zoomify");
    ui.wait("versions", 15.0, |u| !u.l().get_versions_loading());
    ui.pump(400);
    ui.snap("q06-versions-load-failed");
    if shows(ui, &ui.tr("No version for this instance's Minecraft version.")) {
        ui.note("fail", "qa-wrong-text", "Q03 a failed version request (Modrinth 503) is shown as \"No version for this instance's Minecraft version.\"".into());
    }
    if let Some(m) = &ui.mock {
        m.state.versions_down.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    // Q10: install with a dependency chain (Zoomify -> Fabric API + Fabric Language Kotlin).
    search(ui, "zoom");
    ui.click("~Zoomify");
    ui.wait("versions", 15.0, |u| !u.l().get_versions_loading() && u.l().get_versions().row_count() > 0);
    ui.click("Install");
    ui.wait("plan", 20.0, |u| u.l().get_review_open() && !u.l().get_review_loading());
    ui.snap("q07-review-zoomify");
    ui.click("~Install");
    ui.wait("installed", 30.0, |u| !u.l().get_review_open() && !u.l().get_busy());
    ui.pump(800);
    let dir = mods_dir().unwrap_or_default();
    let ids: Vec<String> = jar_ids(&dir).into_iter().map(|(i, _)| i).collect();
    ui.note("info", "qa", format!("mods after Zoomify: {ids:?}"));
    for need in ["zoomify", "fabric_api", "fabric_language_kotlin"] {
        if !ids.iter().any(|i| i == need) {
            ui.note("fail", "qa-install", format!("Q10 Zoomify installed without its dependency {need}"));
        }
    }

    // Q04: after an install the browser's "Installed" badge must be right when it is opened again.
    ui.click("Add content");
    ui.pump(800);
    search(ui, "zoom");
    ui.pump(300);
    ui.snap("q08-browser-installed-badge");
    let installed_badge = {
        let m = ui.l().get_browse_results();
        (0..m.row_count()).filter_map(|i| m.row_data(i)).find(|r| r.title == "Zoomify").map(|r| r.installed)
    };
    if installed_badge == Some(false) {
        ui.note("fail", "qa-stale-browser", "Q04 Zoomify was just installed but the browser still lists it without \"Installed\"".into());
    }
    reset(ui);

    // Q11: a hand-placed copy of a mod (same mod id, other file name) + installing it from Modrinth.
    write_jar(&dir.join("sodium-by-hand-0.6.0.jar"), "sodium", "Sodium (by hand)");
    reload_content(ui);
    page(ui, "Mods", 2);
    ui.click("Add content");
    ui.pump(600);
    search(ui, "sodium");
    ui.click("~Sodium");
    ui.wait("versions", 15.0, |u| !u.l().get_versions_loading() && u.l().get_versions().row_count() > 0);
    ui.click("Install");
    ui.wait("plan", 20.0, |u| u.l().get_review_open() && !u.l().get_review_loading());
    ui.snap("q09-review-sodium-over-hand-copy");
    let plan_text = format!("{:?} {:?} {:?}", ui.l().get_review_installs().iter().collect::<Vec<_>>(), ui.l().get_review_warnings().iter().collect::<Vec<_>>(), ui.l().get_review_conflicts().iter().collect::<Vec<_>>());
    ui.note("info", "qa", format!("plan over hand copy: {plan_text}"));
    if ui.l().get_review_conflicts().row_count() == 0 {
        ui.click("~Install");
        ui.wait("installed", 30.0, |u| !u.l().get_review_open() && !u.l().get_busy());
    }
    reset(ui);
    let sodiums: Vec<String> = jar_ids(&dir).into_iter().filter(|(i, _)| i == "sodium").map(|(_, f)| f).collect();
    if sodiums.len() > 1 {
        ui.note("fail", "qa-duplicate-jar", format!("Q11 two jars with mod id sodium after installing it over a hand-placed copy: {sodiums:?} (Fabric refuses to start)"));
    }
    reload_content(ui);
    page(ui, "Mods", 2);
    ui.snap("q10-mods-after-duplicate");

    // Q12: an install whose download fails: no partial files, a clear message.
    let before: Vec<String> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    ui.click("Add content");
    ui.pump(600);
    search(ui, "broken");
    ui.click("~Broken Download");
    ui.wait("versions", 15.0, |u| !u.l().get_versions_loading() && u.l().get_versions().row_count() > 0);
    ui.click("Install");
    ui.wait("plan", 20.0, |u| u.l().get_review_open() && !u.l().get_review_loading());
    ui.click("~Install");
    ui.wait("install failed", 30.0, |u| !u.l().get_review_open() && !u.l().get_busy());
    ui.pump(500);
    ui.snap("q11-install-download-failed");
    let toast = format!("{} / {}", ui.app.get_toast_title(), ui.app.get_toast_body());
    ui.note("info", "qa", format!("failed install toast: {toast}"));
    let after: Vec<String> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    let left: Vec<&String> = after.iter().filter(|f| !before.contains(f)).collect();
    if !left.is_empty() {
        ui.note("warn", "qa-install", format!("Q12 a failed install left files in mods/: {left:?}"));
    }
    if toast.contains("http") || toast.contains("127.0.0.1") {
        ui.note("fail", "qa-wrong-text", format!("Q12 raw error in the failed-install toast: {toast}"));
    }
    reset(ui);

    // Q15: a big mod list (150 extra jars): load time, then scrolling cost per frame.
    for i in 0..150 {
        write_jar(&dir.join(format!("qa-bulk-{i:03}.jar")), &format!("qa_bulk_{i:03}"), &format!("QA bulk mod {i:03} with a longer name"));
    }
    let t0 = Instant::now();
    reload_content(ui);
    let load_ms = t0.elapsed().as_millis();
    page(ui, "Mods", 2);
    ui.pump(600);
    let (lw, lh) = ui.logical();
    let t1 = Instant::now();
    let _ = ui.render();
    let first_ms = t1.elapsed().as_millis();
    let mut frames = Vec::new();
    for _ in 0..12 {
        ui.move_to(lw * 0.5, lh * 0.7);
        ui.app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(lw * 0.5, lh * 0.7), delta_x: 0.0, delta_y: -240.0 });
        ui.pump(16);
        let t = Instant::now();
        let _ = ui.render();
        frames.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    frames.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let rows = ui.l().get_content().row_count();
    ui.note("info", "qa-perf", format!("{rows} mods: folder sync {load_ms} ms, first frame {first_ms} ms, scroll frame median {:.1} ms max {:.1} ms (software renderer, debug build)", frames[frames.len() / 2], frames[frames.len() - 1]));
    ui.snap("q12-mods-150-scrolled");

    // Q14: the content filter is shared by Mods / Resource packs / Shaders.
    ui.scroll_at(lw * 0.5, lh * 0.7, 20000.0);
    let filter = {
        let t = ui.tree();
        let sc = probe::scrim(&t);
        t.nodes.iter().enumerate().find(|(i, n)| matches!(n.kind, probe::Kind::Input { .. }) && n.vis.area() > 10.0 && !probe::covered(&t, sc, *i)).map(|(_, n)| n.vis)
    };
    if let Some(f) = filter {
        let (x, y) = f.center();
        ui.click_xy(x, y);
        ui.type_text("bulk 01");
        ui.pump(500);
        ui.snap("q13-mods-filtered");
        ui.click_in_page("Resource packs");
        ui.pump(500);
        ui.snap("q14-packs-with-mods-filter");
        if !ui.l().get_content_filter().is_empty() && ui.l().get_content().row_count() == 0 {
            ui.note("fail", "qa-filter", "Q14 the Mods filter text stays on the Resource packs tab and hides everything there".into());
        }
        ui.l().set_content_filter("".into());
        ui.click_in_page("Mods");
        ui.pump(400);
    }

    // Q09: language switch: strings made by Rust (update status) must follow.
    reset(ui);
    page(ui, "Settings", 3);
    section(ui, "Updates", 5);
    ui.click("Check now");
    ui.pump(slow.then_some(3000).unwrap_or(1500));
    ui.wait("update check", 15.0, |u| !u.l().get_update_status().contains("…"));
    let before_lang = ui.l().get_update_status().to_string();
    section(ui, "General", 0);
    ui.click(if tr { "English" } else { "Türkçe" });
    ui.pump(1200);
    section(ui, "Updates", 5);
    ui.pump(400);
    ui.wait("update re-check", 15.0, |u| !u.l().get_update_status().contains('…'));
    ui.snap("q15-update-status-after-language-switch");
    let after_lang = ui.l().get_update_status().to_string();
    if !before_lang.is_empty() && before_lang == after_lang {
        ui.note("fail", "qa-language", format!("Q09 after switching the language Settings > Updates still says {after_lang:?}"));
    }
    section(ui, "General", 0);
    ui.click(if tr { "Türkçe" } else { "English" });
    ui.pump(1200);

    // Q17: settings search with Turkish capitals (İ, I) and plurals.
    for q in ["İndirme", "Güncellemeler", "JAVA"] {
        if let Some(r) = ui.find("~Search settings").or_else(|| ui.find("~Ayarlarda ara")) {
            let (x, y) = r.center();
            ui.click_xy(x, y);
            ui.clear_field(20);
            ui.type_text(q);
            ui.pump(500);
            let any = ui.l().get_settings_matches().iter().any(|b| b);
            if !any {
                ui.note("fail", "qa-search", format!("Q17 settings search \"{q}\" finds nothing"));
                ui.snap(&format!("q16-settings-search-{}", q.to_lowercase()));
            }
            ui.clear_field(20);
            ui.pump(300);
        }
    }

    // Q05: Minecraft version picker: Cancel in the confirm dialog must put the picker back.
    reset(ui);
    page(ui, "Settings", 3);
    section(ui, "Version", 8);
    ui.pump(600);
    if ui.click("Minecraft version") {
        ui.pump(400);
        click_text(ui, "1.21.10");
        ui.wait("check", 20.0, |u| u.l().get_dialog() == 2);
        ui.snap("q17-version-switch-confirm");
        ui.click(&ui.tr("Cancel"));
        ui.pump(800);
        ui.snap("q18-version-after-cancel");
        if shows(ui, "1.21.10") {
            ui.note("fail", "qa-stale-select", "Q05 after Cancel the Minecraft version picker still shows 1.21.10 (the instance stays on 1.21.11)".into());
        }
        // Q06: confirming the switch must not block the window (mods are re-checked on Modrinth).
        if ui.click("Minecraft version") {
            ui.pump(400);
            click_text(ui, "1.21.10");
            ui.wait("check", 20.0, |u| u.l().get_dialog() == 2);
            let t = Instant::now();
            let confirm = ui.l().get_dialog_confirm().to_string();
            ui.click(&confirm);
            let ms = t.elapsed().as_millis();
            ui.note("info", "qa-perf", format!("Switch click handled in {ms} ms"));
            // Only the slow-network run tells a blocked UI thread from normal work (the review dialog
            // opening, the list reloading); there every request takes 700 ms.
            if slow && ms > 600 {
                ui.note("fail", "qa-ui-freeze", format!("Q06 confirming the version switch froze the window for {ms} ms (Modrinth request on the UI thread)"));
            }
            ui.wait("switch done", 30.0, |u| !u.l().get_busy());
            ui.pump(1500);
            ui.snap("q19-version-switched");
            reset(ui);
        }
    }

    // Q18 / Q19: .mrpack import: a pack whose download fails, and a Forge pack.
    reset(ui);
    let dl = ui.home.join("user").join("Downloads");
    let _ = std::fs::create_dir_all(&dl);
    let n_before = crate::UiShared.borrow().engine.store().list().len();
    write_pack(
        &dl.join("qa-broken.mrpack"),
        "QA Broken Pack",
        serde_json::json!({ "minecraft": "1.21.11", "fabric-loader": "0.16.10" }),
        serde_json::json!([{ "path": "mods/broken-download-1.jar", "hashes": { "sha1": "0000000000000000000000000000000000000000", "sha512": "00" }, "downloads": ["https://cdn.modrinth.com/data/AAAAAAAA/versions/BBBBBBBB/broken-download-1.jar"], "fileSize": 10 }]),
    );
    page(ui, "Instances", 1);
    ui.click("Import .mrpack");
    ui.pump(500);
    ui.snap("q20-import-pack-prompt");
    enter_pack_path(ui, &dl.join("qa-broken.mrpack"));
    ui.wait("pack import finished", 30.0, |u| u.l().get_dialog() == 0 && !u.l().get_busy());
    ui.pump(800);
    ui.snap("q21-import-pack-failed");
    let on_disk = crate::UiShared.borrow().engine.store().list().len();
    let in_ui = ui.l().get_instances().row_count();
    if on_disk != n_before {
        ui.note("fail", "qa-ghost-instance", format!("Q18 a failed .mrpack import left an instance on disk ({n_before} -> {on_disk}; the list shows {in_ui}, the rest appears after a restart)"));
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write_pack(&dl.join("qa-forge.mrpack"), "QA Forge Pack", serde_json::json!({ "minecraft": "1.20.1", "forge": "47.2.0" }), serde_json::json!([]));
    ui.click("Import .mrpack");
    ui.pump(500);
    enter_pack_path(ui, &dl.join("qa-forge.mrpack"));
    ui.wait("pack import finished", 30.0, |u| u.l().get_dialog() == 0 && !u.l().get_busy());
    ui.pump(800);
    ui.snap("q22-import-forge-pack");
    let forge = crate::UiShared.borrow().engine.store().list().into_iter().find(|i| i.config.name == "QA Forge Pack");
    if let Some(i) = forge {
        ui.note("fail", "qa-install", format!("Q19 a Forge .mrpack was imported as a {} {} instance (its mods cannot load)", i.config.loader.label(), i.config.game_version));
    }

    // Q20: Play, then Cancel while it prepares: everything must come back to normal.
    reset(ui);
    page(ui, "Home", 0);
    ui.click(&ui.tr("Play"));
    ui.wait("picker", 15.0, |u| u.l().get_onboarding_open() || u.l().get_busy());
    if ui.l().get_onboarding_open() {
        ui.wait("presets", 15.0, |u| !u.l().get_presets_loading());
        ui.click("Skip");
    }
    // A release build without the slow network fails Play (no game files on the mock) faster than
    // a poll can see it prepare: only the slow run waits for the busy state.
    if slow {
        ui.wait("preparing", 10.0, |u| u.l().get_busy());
    } else {
        ui.pump(1500);
    }
    ui.snap("q23-play-preparing");
    // Only the slow run is slow enough to cancel; elsewhere the mock's missing game files end Play.
    if slow && ui.l().get_busy_cancellable() {
        ui.click(&ui.tr("Cancel"));
    }
    ui.wait("play stopped", 40.0, |u| !u.l().get_busy() && !u.app.get_launching());
    ui.pump(1500);
    ui.snap("q24-play-stopped");
    if ui.app.get_launching() || ui.l().get_busy() || ui.app.get_launch_progress() > 0.0 {
        ui.note("fail", "qa-stale-progress", "Q20 after Play stopped (cancelled or failed) the progress stayed on screen".into());
    }

    // Q21: memory over 120 page switches with the browser opened and closed.
    reset(ui);
    let m0 = rss_mb();
    for i in 0..120 {
        ui.app.set_page(i % 5);
        ui.pump(64);
        if i % 20 == 0 {
            ui.l().set_browser_open(true);
            ui.pump(200);
            let _ = ui.render();
            ui.l().set_browser_open(false);
        }
        if i % 10 == 0 {
            let _ = ui.render();
        }
    }
    ui.pump(1500);
    let m1 = rss_mb();
    ui.note("info", "qa-perf", format!("RSS {m0:.0} MB -> {m1:.0} MB after 120 page switches"));
    if m1 - m0 > 80.0 {
        ui.note("warn", "qa-memory", format!("Q21 memory grew by {:.0} MB over 120 page switches", m1 - m0));
    }
    page(ui, "Home", 0);
    ui.snap("q25-home-end");

    // Task card states for the alignment pass (harness: set like the game/installer would).
    let l = ui.l();
    l.set_game_running(true);
    l.set_game_status(ui.tr("Minecraft is running").as_str().into());
    ui.pump(800);
    ui.snap("q26-task-card-game-running");
    l.set_game_running(false);
    crate::app::set_busy(&ui.app, &ui.tr("Installing mods"), "12 of 40 files · 8.1 MB", 0.3, true);
    ui.pump(800);
    ui.snap("q27-task-card-busy");
    crate::app::clear_busy(&ui.app);
    ui.pump(600);
}
