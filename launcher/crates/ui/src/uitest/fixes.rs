//! Checks for four reported launcher bugs, run inside the full walk:
//!
//! 1. Task card ("Starting Minecraft" / "Minecraft is running" with Log and Stop): visible the
//!    whole time, never over or under a control of any page at any size (title bar or bottom band);
//!    clicks where the old top-right card sat reach the page; text, dot and buttons on one centre
//!    line (within 1 px).
//! 2. Folder watcher: a jar dropped into the sandbox instance's mods folder (written in two parts)
//!    shows up within 2 s, a rename to `.disabled` and a delete too, a resource pack as well; while
//!    the launcher is busy the refresh waits.
//! 3. Logs: follow mode on by default; scrolling up shows "Jump to latest" at the bottom right,
//!    new lines do not pull the view down; the button scrolls to the end, turns follow back on and
//!    goes away.
//! 4. No Modrinth App account anywhere; an old accounts.json with one is cleaned up on load.

use super::Ui;
use super::probe::{self, Kind, Rect};
use crate::LogLine;
use slint::{Model, ModelRc, VecModel};
use slint::platform::Key;
use std::time::{Duration, Instant};

pub fn run(ui: &Ui) {
    task_pill(ui);
    if ui.cfg.name == "1920x1080" {
        // 1440p and the 900x520 minimum (1080p at 200 % has its own configuration).
        let (w, h) = ui.logical();
        for (lw, lh, tag) in [(2560.0, 1440.0, "1440p"), (900.0, 520.0, "min")] {
            ui.resize_logical(lw, lh);
            task_pill_at(ui, tag);
        }
        ui.resize_logical(w, h);
    }
    mods_watch(ui);
    log_jump(ui);
    no_modrinth_account(ui);
}

fn s_of(ui: &Ui) -> f32 {
    let (w, h) = ui.logical();
    (w / 1280.0).min(h / 800.0).clamp(0.9, 1.35)
}

fn bar_h(ui: &Ui) -> f32 {
    76.0 * s_of(ui)
}

fn go(ui: &Ui, p: i32) {
    for _ in 0..3 {
        ui.key(Key::Escape);
    }
    ui.app.set_page(p);
    ui.pump(700);
}

fn busy_on(ui: &Ui) {
    crate::app::set_busy(&ui.app, "Starting Minecraft", "Waiting for the game window", 0.99, false);
    ui.l().set_game_running(true);
    ui.l().set_game_status(crate::i18n::t("Minecraft is starting", "Minecraft açılıyor").into());
    ui.app.set_launching(true);
    ui.app.set_launch_progress(0.99);
    ui.pump(400);
}

fn busy_off(ui: &Ui) {
    crate::app::clear_busy(&ui.app);
    ui.l().set_game_running(false);
    ui.pump(400);
}

/// The task card's root node (visible).
fn card(t: &probe::Tree) -> Option<(usize, Rect)> {
    t.nodes.iter().enumerate().find(|(_, n)| n.ty.contains("TaskCard") && n.opacity > 0.5 && n.vis.area() > 100.0).map(|(i, n)| (i, n.vis))
}

/// Checks the card in the current state: visible, inside the window, no control of the page or
/// title bar under or over it. Returns the card index + rect.
fn card_clear(ui: &Ui, t: &probe::Tree, what: &str) -> Option<(usize, Rect)> {
    let (w, h) = ui.logical();
    let Some((ci, cr)) = card(t) else {
        ui.fail("task-card", format!("{what}: the task card is not visible"));
        return None;
    };
    if cr.x < -0.5 || cr.y < -0.5 || cr.right() > w + 0.5 || cr.bottom() > h + 0.5 {
        ui.fail("task-card", format!("{what}: card {} is outside the window", cr.fmt()));
    }
    for (i, n) in t.nodes.iter().enumerate() {
        if i == ci || !n.is_control() || n.vis.area() < 1.0 || n.opacity < 0.1 || probe::is_ancestor(t, ci, i) || probe::is_ancestor(t, i, ci) {
            continue;
        }
        let o = n.vis.intersect(&cr).area();
        if o > 1.0 {
            ui.fail("task-card", format!("{what}: card {} overlaps {} \"{}\" {} ({o:.0} px²)", cr.fmt(), n.role_name(), n.label, n.vis.fmt()));
        }
    }
    Some((ci, cr))
}

fn task_pill(ui: &Ui) {
    task_pill_at(ui, "native");
}

fn task_pill_at(ui: &Ui, tag: &str) {
    let (w, _) = ui.logical();
    let s = s_of(ui);
    let bar = bar_h(ui);
    // Where the old card sat (top right, under the title bar).
    let old = Rect::new(w - 380.0 * s - 56.0 * s * 0.6, bar + 6.0 * s, 380.0 * s, 64.0 * s);
    for (p, name) in [(0, "home"), (1, "instances"), (2, "mods"), (3, "settings"), (4, "accounts")] {
        go(ui, p);
        busy_on(ui);
        *ui.step.borrow_mut() = format!("task-card {tag} {name} starting");
        let t = ui.tree();
        card_clear(ui, &t, &format!("{tag}/{name} starting"));
        ui.snap(&format!("95-task-{tag}-{name}-starting"));
        // Click-through where the old card was: every control there must react.
        let targets: Vec<(String, Rect)> = probe::clickable(&t)
            .into_iter()
            .filter(|(l, _, r)| !l.is_empty() && r.y > bar && r.intersect(&old).area() > 4.0)
            .map(|(l, _, r)| (l, r))
            .take(3)
            .collect();
        for (label, r) in targets {
            let ri = r.intersect(&old);
            let (x, y) = ri.center();
            let tr = ui.tree();
            if let Some((_, cr)) = card(&tr)
                && x >= cr.x
                && x <= cr.right()
                && y >= cr.y
                && y <= cr.bottom()
            {
                ui.fail("task-card", format!("{tag}/{name}: the task card is on top of \"{label}\" at {x:.0},{y:.0}"));
                continue;
            }
            let before = ui.state_key();
            let px0 = ui.render();
            ui.click_xy(x, y);
            ui.pump(600);
            let px1 = ui.render();
            let diff = px0.iter().zip(px1.iter()).filter(|(a, b)| a.r.abs_diff(b.r) as u32 + a.g.abs_diff(b.g) as u32 + a.b.abs_diff(b.b) as u32 > 24).count();
            if before == ui.state_key() && diff < 40 {
                ui.fail("task-card", format!("{tag}/{name}: click on \"{label}\" at {x:.0},{y:.0} (where the old status card sat) had no effect while starting"));
            }
            go(ui, p);
            busy_on(ui);
        }
        // The game window is up: the card stays, says "running", with Log and Stop on one line.
        crate::play::game_window_up(&ui.app);
        ui.pump(500);
        *ui.step.borrow_mut() = format!("task-card {tag} {name} running");
        let t = ui.tree();
        if let Some((ci, cr)) = card_clear(ui, &t, &format!("{tag}/{name} running")) {
            let cy = cr.y + cr.h / 2.0;
            // Whatever the launcher set (its own language), e.g. "Minecraft is running".
            let running = ui.l().get_game_status().to_string();
            let text = t.nodes.iter().enumerate().find(|(i, n)| probe::is_ancestor(&t, ci, *i) && matches!(&n.kind, Kind::Text(x) if x.text == running));
            match text {
                Some((_, n)) => {
                    // The text item is one line high (vertically centred text), so its box is the glyph box.
                    let ty = n.rect.y + n.rect.h / 2.0;
                    if (ty - cy).abs() > 1.0 {
                        ui.fail("task-card", format!("{tag}/{name}: \"{running}\" centre y {ty:.1} vs card centre {cy:.1} (off by {:.1} px)", ty - cy));
                    }
                }
                None => ui.fail("task-card", format!("{tag}/{name}: no \"{running}\" text in the card")),
            }
            let mut buttons = 0;
            for (i, n) in t.nodes.iter().enumerate() {
                if probe::is_ancestor(&t, ci, i) && n.is_control() && n.vis.area() > 1.0 {
                    buttons += 1;
                    let by = n.rect.y + n.rect.h / 2.0;
                    if (by - cy).abs() > 1.0 {
                        ui.fail("task-card", format!("{tag}/{name}: button \"{}\" centre y {by:.1} vs card centre {cy:.1}", n.label));
                    }
                }
            }
            if buttons < 2 {
                ui.fail("task-card", format!("{tag}/{name}: the running card has {buttons} buttons (Log and Stop expected)"));
            }
        }
        ui.snap(&format!("96-task-{tag}-{name}-running"));
        busy_off(ui);
    }
    // Log opens the game log while it runs.
    go(ui, 0);
    busy_on(ui);
    crate::play::game_window_up(&ui.app);
    ui.pump(400);
    if ui.click("Log") {
        ui.pump(700);
        if ui.app.get_page() != 2 || ui.l().get_content_tab() != 5 {
            ui.fail("task-card", format!("{tag}: Log in the task card did not open the log (page {}, tab {})", ui.app.get_page(), ui.l().get_content_tab()));
        }
    } else {
        ui.fail("task-card", format!("{tag}: no Log button in the running task card"));
    }
    busy_off(ui);
    ui.l().invoke_set_content_tab(0);
    ui.pump(300);
}

// ---------------------------------------------------------------- 2: folder watcher

fn jar(id: &str, name: &str) -> Vec<u8> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("fabric.mod.json", o).unwrap();
        let json = format!(r#"{{"schemaVersion":1,"id":"{id}","name":"{name}","version":"1.0.0","environment":"*"}}"#);
        z.write_all(json.as_bytes()).unwrap();
        // Some bulk so a half-written file is a real partial zip.
        z.start_file("assets/filler.bin", o).unwrap();
        z.write_all(&vec![7u8; 64 * 1024]).unwrap();
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// Pumps until `cond` (real time `secs`); returns the time it took.
fn within(ui: &Ui, secs: f32, cond: impl Fn(&Ui) -> bool) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed().as_secs_f32() < secs {
        ui.pump(32);
        if cond(ui) {
            return Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn titles(ui: &Ui) -> Vec<(String, bool)> {
    let m = ui.l().get_content();
    (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|c| (c.title.to_string(), c.enabled)).collect()
}

fn mods_watch(ui: &Ui) {
    *ui.step.borrow_mut() = "mods-watch".into();
    go(ui, 2);
    ui.l().invoke_set_content_tab(0);
    ui.pump(300);
    ui.wait("content loaded", 10.0, |u| !u.l().get_content_loading());
    let Some(game) = crate::UiShared.borrow().current().map(|i| i.dirs.game()) else {
        ui.fail("mods-watch", "no selected instance".into());
        return;
    };
    let mods = game.join("mods");
    let _ = std::fs::create_dir_all(&mods);
    let path = mods.join("dropped-test-mod-1.0.0.jar");
    let bytes = jar("dropped_test", "Dropped Test Mod");
    // Written in two parts, like a slow copy: the half file must not break anything.
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(350) {
        ui.pump(32);
    }
    std::fs::write(&path, &bytes).unwrap();
    let has = |u: &Ui, on: Option<bool>| titles(u).iter().any(|(t, e)| t == "Dropped Test Mod" && on.is_none_or(|on| *e == on));
    match within(ui, 2.0, |u| has(u, Some(true))) {
        Some(d) => ui.note("info", "mods-watch", format!("dropped jar listed after {} ms", d.as_millis())),
        None => ui.fail("mods-watch", format!("a jar dropped into mods/ did not show up within 2 s (list: {:?})", titles(ui))),
    }
    ui.snap("98-mods-watch-dropped");
    let off = mods.join("dropped-test-mod-1.0.0.jar.disabled");
    std::fs::rename(&path, &off).unwrap();
    if within(ui, 2.0, |u| has(u, Some(false))).is_none() {
        ui.fail("mods-watch", "renaming the jar to .disabled outside the launcher did not show within 2 s".into());
    }
    std::fs::remove_file(&off).unwrap();
    if within(ui, 2.0, |u| !has(u, None)).is_none() {
        ui.fail("mods-watch", "deleting the jar outside the launcher did not show within 2 s".into());
    }
    // While the launcher installs (busy), it does not reload under its own feet; afterwards it does.
    crate::app::set_busy(&ui.app, "Installing 1 items", "", 0.3, false);
    std::fs::write(&path, &bytes).unwrap();
    if within(ui, 1.6, |u| has(u, None)).is_some() {
        ui.fail("mods-watch", "the mod list reloaded while the launcher was busy installing".into());
    }
    crate::app::clear_busy(&ui.app);
    if within(ui, 2.0, |u| has(u, None)).is_none() {
        ui.fail("mods-watch", "a jar added while the launcher was busy did not show up after it finished".into());
    }
    std::fs::remove_file(&path).unwrap();
    let _ = within(ui, 2.0, |u| !has(u, None));
    // Resource packs.
    ui.l().invoke_set_content_tab(1);
    ui.pump(300);
    let rp = game.join("resourcepacks");
    let _ = std::fs::create_dir_all(&rp);
    let pack = rp.join("Dropped Pack.zip");
    std::fs::write(&pack, jar("pack", "Dropped Pack")).unwrap();
    if within(ui, 2.0, |u| titles(u).iter().any(|(t, _)| t.contains("Dropped Pack"))).is_none() {
        ui.fail("mods-watch", format!("a resource pack dropped into resourcepacks/ did not show up within 2 s (list: {:?})", titles(ui)));
    }
    std::fs::remove_file(&pack).unwrap();
    let _ = within(ui, 2.0, |u| !titles(u).iter().any(|(t, _)| t.contains("Dropped Pack")));
    ui.l().invoke_set_content_tab(0);
    ui.pump(300);
}

// ---------------------------------------------------------------- 3: logs jump button

fn set_lines(ui: &Ui, n: usize) {
    let v: Vec<LogLine> = (0..n).map(|i| LogLine { text: format!("[12:00:00] [Render thread/INFO]: test line {i:04}").into(), level: 0 }).collect();
    ui.l().set_log_lines(ModelRc::new(VecModel::from(v)));
    ui.pump(300);
}

fn line_visible(ui: &Ui, i: usize) -> bool {
    let want = format!("test line {i:04}");
    ui.tree().nodes.iter().any(|n| matches!(&n.kind, Kind::Text(t) if t.text.ends_with(&want)) && n.vis.h >= n.rect.h * 0.5 && n.opacity > 0.5)
}

fn log_flick(ui: &Ui) -> Option<Rect> {
    let bar = bar_h(ui);
    ui.tree().nodes.iter().filter(|n| matches!(n.kind, Kind::Flick) && n.ty.contains("LogView") && n.vis.area() > 100.0 && n.rect.y > bar).map(|n| n.vis).next()
}

fn log_jump(ui: &Ui) {
    *ui.step.borrow_mut() = "log-jump".into();
    go(ui, 2);
    ui.click_in_page("Logs");
    ui.pump(800);
    set_lines(ui, 300);
    if !ui.l().get_log_follow() {
        ui.fail("log-jump", "follow mode is not on by default".into());
    }
    if !line_visible(ui, 299) {
        ui.fail("log-jump", "the newest log line is not in view when the log opens".into());
    }
    if ui.find("Jump to latest").is_some() {
        ui.fail("log-jump", "\"Jump to latest\" shows while the view is at the end".into());
    }
    let Some(fr) = log_flick(ui) else {
        ui.fail("log-jump", "no log list found".into());
        return;
    };
    let (x, y) = fr.center();
    ui.scroll_at(x, y, 900.0);
    ui.pump(300);
    if ui.l().get_log_follow() {
        ui.fail("log-jump", "scrolling up did not turn follow mode off".into());
    }
    let Some(b) = ui.find("Jump to latest") else {
        ui.fail("log-jump", "no \"Jump to latest\" button after scrolling up".into());
        return;
    };
    if b.center().0 < fr.x + fr.w * 0.75 || b.center().1 < fr.y + fr.h * 0.6 || !fr.contains(&b, 2.0) {
        ui.fail("log-jump", format!("\"Jump to latest\" {} is not at the bottom right of the log {}", b.fmt(), fr.fmt()));
    }
    ui.snap("99-log-scrolled-up");
    // New lines while scrolled up: the view stays put.
    set_lines(ui, 320);
    if line_visible(ui, 319) || ui.find("Jump to latest").is_none() {
        ui.fail("log-jump", "new lines pulled the view to the end while the user had scrolled up".into());
    }
    ui.click("Jump to latest");
    ui.pump(500);
    if !ui.l().get_log_follow() || !line_visible(ui, 319) {
        ui.fail("log-jump", format!("\"Jump to latest\" did not scroll to the newest line (follow {})", ui.l().get_log_follow()));
    }
    if ui.find("Jump to latest").is_some() {
        ui.fail("log-jump", "\"Jump to latest\" stays after jumping to the end".into());
    }
    set_lines(ui, 340);
    if !line_visible(ui, 339) {
        ui.fail("log-jump", "follow mode does not keep the newest line in view after jumping".into());
    }
    ui.snap("99b-log-followed");
    // Scrolling back down by hand turns follow on again and hides the button.
    ui.scroll_at(x, y, 600.0);
    ui.scroll_at(x, y, -20000.0);
    ui.pump(300);
    if !ui.l().get_log_follow() || ui.find("Jump to latest").is_some() {
        ui.fail("log-jump", "scrolling back to the end did not turn follow mode back on".into());
    }
    ui.l().set_log_lines(ModelRc::default());
    ui.l().invoke_set_content_tab(0);
    ui.pump(300);
}

// ---------------------------------------------------------------- 4: no Modrinth App account

fn modrinth_texts(ui: &Ui) -> Vec<String> {
    ui.tree()
        .nodes
        .iter()
        .filter(|n| n.vis.area() > 1.0 && n.opacity > 0.1)
        .filter_map(|n| match &n.kind {
            Kind::Text(t) if t.text.contains("Modrinth App") => Some(t.text.clone()),
            _ if n.label.contains("Modrinth App") => Some(n.label.clone()),
            _ => None,
        })
        .collect()
}

fn rows(ui: &Ui) -> Vec<(String, bool)> {
    let m = ui.l().get_accounts();
    (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| (r.id.to_string(), r.active)).collect()
}

fn reload_accounts(ui: &Ui) {
    crate::account::load_account_async(&ui.app);
    ui.wait("accounts reloaded", 10.0, |u| !u.app.get_loading());
}

fn no_modrinth_account(ui: &Ui) {
    *ui.step.borrow_mut() = "no-modrinth".into();
    let check_pages = |what: &str| {
        for (p, name) in [(0, "home"), (4, "accounts"), (3, "settings")] {
            go(ui, p);
            if p == 3 {
                ui.app.set_settings_section(2);
                ui.pump(400);
            }
            let found = modrinth_texts(ui);
            if !found.is_empty() {
                ui.fail("no-modrinth", format!("{what}: {name} still mentions the Modrinth App login: {found:?}"));
            }
        }
    };
    if rows(ui).iter().any(|(id, _)| id == "modrinth") {
        ui.fail("no-modrinth", "a Modrinth App account is in the account list".into());
    }
    check_pages("signed in");
    // An accounts.json from before: the Modrinth App account active, plus our Microsoft account.
    let file = ui.home.join("vesper").join("accounts.json");
    let saved = std::fs::read_to_string(&file).unwrap_or_default();
    let mut v: serde_json::Value = serde_json::from_str(&saved).unwrap_or_else(|_| serde_json::json!({"accounts": []}));
    let ms_id = v["accounts"].as_array().and_then(|a| a.first()).and_then(|e| e["uuid"].as_str()).unwrap_or("").to_string();
    if let Some(a) = v["accounts"].as_array_mut() {
        a.insert(0, serde_json::json!({"uuid": "", "name": "", "source": "modrinth"}));
    }
    v["active"] = "modrinth".into();
    std::fs::write(&file, v.to_string()).unwrap();
    reload_accounts(ui);
    let r = rows(ui);
    if r.iter().any(|(id, _)| id == "modrinth") {
        ui.fail("no-modrinth", "an old Modrinth App account entry still shows after the update".into());
    }
    if !ms_id.is_empty() && !r.iter().any(|(id, a)| *id == ms_id && *a) {
        ui.fail("no-modrinth", format!("the Microsoft account did not take over from the old Modrinth App account: {r:?}"));
    }
    if std::fs::read_to_string(&file).unwrap_or_default().contains("modrinth") {
        ui.fail("no-modrinth", "accounts.json still holds the Modrinth App account after loading".into());
    }
    check_pages("migrated");
    ui.snap("99c-accounts-migrated");
    // Only the Modrinth App account: nobody is signed in, Play asks for a sign-in.
    std::fs::write(&file, r#"{"active":"modrinth","accounts":[{"uuid":"","name":"","source":"modrinth"}]}"#).unwrap();
    reload_accounts(ui);
    if !rows(ui).is_empty() || ui.l().get_has_account() {
        ui.fail("no-modrinth", format!("with only the old Modrinth App account, accounts remain: {:?}", rows(ui)));
    }
    go(ui, 0);
    if ui.find("Sign in to play").is_none() {
        ui.fail("no-modrinth", "with only the old Modrinth App account, Home does not say \"Sign in to play\"".into());
    }
    ui.snap("99d-home-modrinth-only-migrated");
    // Back to the signed-in state for the rest of the walk.
    std::fs::write(&file, saved).unwrap();
    reload_accounts(ui);
}
