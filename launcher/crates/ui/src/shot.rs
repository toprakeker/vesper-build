//! `vesper --screenshot <dir>`: renders every page and the main states to PNG with Slint's software
//! renderer, at 1280x800 and 1920x1080. No window system or GPU needed (works on a headless CI box).
//! All data is demo data; nothing is read from the real account or instances.

use crate::app::{self, ss, strings};
use crate::{
    AccountRow, AppWindow, BrowseItem, ContentItem, ImportLauncher, ImportRow, ImportSource, InstanceData, Launcher, LogLine, OptionalData, PresetData,
    PresetHeader, RuntimeData, VersionOption, images,
};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

struct ShotPlatform {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for ShotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn inst(name: &str, art: &str, subtitle: &str, mods: i32, played: &str, playtime: &str) -> InstanceData {
    let (a, b) = images::art_pair(art, None);
    InstanceData {
        id: ss(name),
        name: ss(name),
        version: ss("1.21.11"),
        loader: ss("Fabric"),
        loader_version: ss("0.19.5"),
        subtitle: ss(subtitle),
        description: ss(subtitle),
        art: a,
        backdrop: b,
        mods,
        memory: ss("4 GB"),
        last_played: ss(played),
        playtime: ss(playtime),
        running: false,
    }
}

fn item(id: &str, title: &str, version: &str, desc: &str, update: &str, dep: bool, by: &str, source: &str, enabled: bool) -> ContentItem {
    ContentItem {
        id: ss(id),
        title: ss(title),
        version: ss(version),
        description: ss(desc),
        icon: Default::default(),
        has_icon: false,
        enabled,
        kind: 0,
        update: ss(update),
        source: ss(source),
        dependency: dep,
        required_by: ss(by),
        file: ss(format!("{id}.jar")),
    }
}

/// A made-up 8x8 face (not anyone's real skin), scaled up like a real head.
fn demo_head(hair: [u8; 3], skin: [u8; 3], eyes: [u8; 3]) -> slint::Image {
    let mut img = image::RgbaImage::from_pixel(8, 8, image::Rgba([skin[0], skin[1], skin[2], 255]));
    for x in 0..8 {
        for y in 0..2 {
            img.put_pixel(x, y, image::Rgba([hair[0], hair[1], hair[2], 255]));
        }
    }
    img.put_pixel(0, 2, image::Rgba([hair[0], hair[1], hair[2], 255]));
    img.put_pixel(7, 2, image::Rgba([hair[0], hair[1], hair[2], 255]));
    for (x, c) in [(1, [255, 255, 255]), (2, eyes), (5, eyes), (6, [255, 255, 255])] {
        img.put_pixel(x, 4, image::Rgba([c[0], c[1], c[2], 255]));
    }
    for x in 3..5 {
        img.put_pixel(x, 5, image::Rgba([skin[0] / 2 + 40, skin[1] / 2 + 20, skin[2] / 2, 255]));
    }
    for x in 2..6 {
        img.put_pixel(x, 6, image::Rgba([110, 60, 50, 255]));
    }
    let big = image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Nearest);
    slint::Image::from_rgba8(images::rgba_pixels(big))
}

fn account_rows(configured: bool) -> Vec<AccountRow> {
    let toprak = demo_head([52, 34, 24], [196, 146, 112], [40, 70, 160]);
    let alt = demo_head([210, 180, 90], [230, 190, 160], [60, 120, 60]);
    let mut rows = vec![
        AccountRow { id: ss("u1"), name: ss("Toprak"), initial: ss("T"), detail: ss("Microsoft account"), source: 0, active: true, needs_sign_in: false, head: toprak, has_head: true },
        AccountRow { id: ss("u2"), name: ss("VesperAlt"), initial: ss("V"), detail: ss("Microsoft account"), source: 0, active: false, needs_sign_in: true, head: alt, has_head: true },
        AccountRow { id: ss("modrinth"), name: ss("Toprak"), initial: ss("T"), detail: ss("From the Modrinth App"), source: 1, active: false, needs_sign_in: false, head: Default::default(), has_head: false },
    ];
    if !configured {
        rows.retain(|r| r.source == 1);
        rows[0].active = true;
    }
    rows
}

fn accounts_demo(a: &AppWindow, configured: bool) {
    let l = a.global::<Launcher>();
    l.set_accounts(model(account_rows(configured)));
    l.set_msa_configured(configured);
    l.set_msa_store(ss("Windows Credential Manager"));
    if configured {
        l.set_account_head(account_rows(true)[0].head.clone());
        l.set_account_has_head(true);
        l.set_account_source(ss("Microsoft account"));
        l.set_msa_client_note(ss("Vesper's own Microsoft app (built in). Device-code sign-in, no password ever reaches Vesper."));
        a.set_account_name(ss("Toprak"));
        a.set_account_initial(ss("T"));
    } else {
        l.set_account_has_head(false);
        l.set_account_source(ss("From the Modrinth App"));
        l.set_msa_client_note(ss("Not configured in this build. Microsoft accounts cannot be added until Vesper's Microsoft app is approved."));
        a.set_account_name(ss("Toprak"));
        a.set_account_initial(ss("T"));
    }
}

fn msa_dialog(a: &AppWindow, stage: i32) {
    let l = a.global::<Launcher>();
    l.set_msa_code(ss("HQ4BX7RK"));
    l.set_msa_link(ss("microsoft.com/link"));
    l.set_msa_expires(ss("14 min left"));
    l.set_msa_copied(false);
    l.set_msa_done_name(ss("Toprak"));
    l.set_msa_done_initial(ss("T"));
    l.set_msa_stage(stage);
    l.set_msa_open(true);
}

fn msa_error(a: &AppWindow, e: vesper_auth::msa::MsaError) {
    let m = e.user_message(false);
    let l = a.global::<Launcher>();
    l.set_msa_error_title(ss(m.title));
    l.set_msa_error_body(ss(m.body));
    l.set_msa_error_soft(matches!(e, vesper_auth::msa::MsaError::AppNotApproved));
    msa_dialog(a, 5);
}

fn demo(app: &AppWindow) {
    crate::i18n::set_language("en");
    let l = app.global::<Launcher>();
    app.set_account_name("Steve".into());
    app.set_account_initial("S".into());
    app.set_account_ok(true);
    app.set_can_play(true);
    app.set_loading(false);
    app.set_status_text("Ready to play".into());
    app.set_login_left("18 h 32 min".into());
    app.set_login_fraction(0.77);
    app.set_launcher_version(env!("CARGO_PKG_VERSION").into());
    l.set_instances(model(vec![
        inst("Vesper", "vesper", "Toprak's client, tuned for the network", 9, "Today", "37 h 12 min"),
        inst("PvP", "canyon", "Practice set: Sodium, low fire, PvP crosshair", 14, "Yesterday", "6 h 40 min"),
        inst("Builds", "meadow", "Litematica and shaders for building", 21, "3 days ago", "2 h 5 min"),
    ]));
    l.set_selected(0);
    l.set_content(model(vec![
        item("vesper", "Vesper", "0.4.0", "The Vesper menu, music widget and server cards.", "", false, "", "vesper", true),
        item("P7dR8mSH", "Fabric API", "0.141.7+1.21.11", "Core hooks most Fabric mods need.", "", false, "", "modrinth", true),
        item("eHe8QhtD", "PolyCompose", "v3.1.6", "Compose UI runtime for Minecraft.", "", false, "", "modrinth", true),
        item("Ha28R6CL", "Fabric Language Kotlin", "1.14.4+kotlin.2.5.0", "", "", true, "PolyCompose, OneConfig", "modrinth", true),
        item("AibBIVmj", "OneConfig", "v1.11.2", "", "", true, "Vesper", "modrinth", true),
        item("AANobbMI", "Sodium", "mc1.21.11-0.8.14", "Modern rendering engine.", "0.8.15", false, "", "modrinth", true),
        item("gvQqBUqZ", "Lithium", "mc1.21.11-0.21.4", "Faster game logic, same behaviour.", "", false, "", "modrinth", true),
        item("EsAfCjCV", "AppleSkin", "3.0.8+mc1.21.11", "Hunger and saturation on the HUD.", "", false, "", "modrinth", false),
        item("file:own.jar", "My test mod", "1.0", "own.jar", "", false, "", "manual", true),
    ]));
    l.set_updates_count(1);
    l.set_game_versions(strings(["1.21.11", "1.21.10", "1.21.9", "1.21.8"].iter().map(|s| s.to_string())));
    l.set_game_version_index(0);
    l.set_i_name(ss("Vesper"));
    l.set_i_memory(4096);
    l.set_i_jvm(ss(vesper_core::instance::DEFAULT_JVM_ARGS.join(" ")));
    l.set_system_memory_mb(32768);
    l.set_i_dir(ss(crate::breakable_path("C:\\Users\\topra\\AppData\\Roaming\\Vesper\\instances\\Vesper\\minecraft")));
    l.set_data_dir(ss("C:\\Users\\topra\\AppData\\Roaming\\Vesper"));
    l.set_modrinth_app(ss("C:\\Users\\topra\\AppData\\Local\\Modrinth App\\Modrinth App.exe"));
    l.set_runtimes(model(vec![RuntimeData { name: ss("java-runtime-delta"), detail: ss("193.4 MB · …\\java-runtime-delta\\bin\\javaw.exe") }]));
    l.set_cache_size(ss("3.2 MB"));
    l.set_update_status(ss("Up to date (0.2.0)."));
    l.set_quick_join(ss("lobby.minecraft.toprakeker.com"));
    app::push_settings(app, &vesper_core::settings::Settings { language: "en".into(), ..Default::default() });
    accounts_demo(app, true);
    l.set_browse_results(model(
        [
            ("Sodium", "jellysquid3", "The fastest and most compatible rendering optimization mod for Minecraft.", "86.9M", true, "optimization"),
            ("Iris Shaders", "coderbot", "A modern shader pack loader for Minecraft intended to be compatible with existing OptiFine shader packs.", "54.1M", false, "decoration · optimization"),
            ("Zoomify", "isXander", "A zoom mod with infinite customizability.", "12.3M", false, "utility"),
            ("Mod Menu", "Prospector", "Adds a mod menu to view the list of mods you have installed.", "71.2M", false, "utility"),
            ("Entity Culling", "tr7zw", "Using async path-tracing to hide entities that are behind walls.", "40.8M", false, "optimization"),
        ]
        .iter()
        .map(|(t, a, d, n, inst, tags)| BrowseItem {
            id: ss(t),
            title: ss(t),
            author: ss(a),
            description: ss(d),
            downloads: ss(n),
            icon: Default::default(),
            has_icon: false,
            installed: *inst,
            tags: ss(tags),
        })
        .collect(),
    ));
    l.set_browse_total(1200);
    let opts = vec![
        VersionOption { id: ss("a"), label: ss("1.10.8+1.21.11-fabric"), kind: ss("release"), date: ss("2026-11-30") },
        VersionOption { id: ss("b"), label: ss("1.10.7+1.21.11-fabric"), kind: ss("release"), date: ss("2026-11-01") },
    ];
    l.set_version_labels(strings(opts.iter().map(|o| o.label.to_string())));
    l.set_versions(model(opts));
    l.set_log_lines(model(
        [
            ("[Vesper] Starting Vesper", 3),
            ("[12:01:40] [main/INFO]: Loading Minecraft 1.21.11 with Fabric Loader 0.19.5", 0),
            ("[12:01:40] [main/INFO]: Loading 24 mods:", 0),
            ("[12:01:41] [main/WARN]: Mod sodium uses the deprecated rendering API", 1),
            ("[12:01:44] [Render thread/INFO]: Backend library: LWJGL version 3.3.3", 0),
            ("[12:01:46] [Render thread/INFO]: Sound engine started", 0),
            ("[12:01:46] [Render thread/INFO]: Created: 1024x1024x0 minecraft:textures/atlas/gui.png-atlas", 0),
            ("[12:02:10] [Render thread/ERROR]: Failed to fetch Realms feature flags", 2),
        ]
        .iter()
        .map(|(t, l)| LogLine { text: ss(t), level: *l })
        .collect(),
    ));
    l.set_log_source(ss("instances/Vesper/logs/latest.log"));
    let presets: Vec<(&str, &str, &str, bool, bool, i32)> = vec![
        ("Sodium", "Much faster rendering, steadier frame times.", "Performance", true, true, 0),
        ("Lithium", "Faster game logic without changing behaviour.", "Performance", true, true, 0),
        ("Polydium (VulkanMod+)", "Polyfrost's Vulkan renderer (VulkanMod+). Pick it or a classic setup.", "Performance", false, true, 0),
        ("FerriteCore", "Uses noticeably less memory.", "Performance", true, true, 0),
        ("ImmediatelyFast", "Speeds up HUD, text and entity drawing.", "Performance", true, true, 0),
        ("ModernFix", "No version for Minecraft 1.21.11 yet.", "Performance", false, false, 0),
        ("AppleSkin", "Shows hunger and saturation on the HUD.", "HUD & QoL", true, true, 1),
        ("uku's Armor HUD", "Armour durability next to the hotbar.", "HUD & QoL", false, true, 1),
        ("Effect Timer Plus", "Timers on status-effect icons.", "HUD & QoL", false, true, 1),
        ("Mod Menu", "Lists your mods and opens their settings.", "HUD & QoL", true, true, 1),
        ("Low Fire", "Lower fire overlay so you can see in fights.", "Resource packs", true, true, 2),
        ("PvP Crosshair", "A clean, precise crosshair.", "Resource packs", false, true, 2),
    ];
    let mut rows = 0;
    let mut out = Vec::new();
    let mut headers = Vec::new();
    for g in 0..3 {
        let items: Vec<_> = presets.iter().filter(|p| p.5 == g).collect();
        headers.push(PresetHeader { group: g, rows_before: rows, headers_before: g });
        for (k, p) in items.iter().enumerate() {
            out.push(PresetData {
                id: ss(p.0),
                slug: ss(p.0),
                title: ss(p.0),
                description: ss(p.1),
                group: ss(p.2),
                icon: Default::default(),
                has_icon: false,
                selected: p.3,
                available: p.4,
                note: ss(p.1),
                col: (k % 2) as i32,
                rows_before: rows + (k / 2) as i32,
                headers_before: g + 1,
            });
        }
        rows += items.len().div_ceil(2) as i32;
    }
    l.set_presets(model(out));
    l.set_preset_headers(model(headers));
    l.set_preset_rows(rows);
}

fn import_demo(a: &AppWindow) {
    let l = a.global::<Launcher>();
    let launchers = [("Modrinth App", 16), ("Prism Launcher", 1), ("Minecraft Launcher", 6), ("OneClient", 9)];
    l.set_import_launchers(model(
        launchers.iter().map(|(n, c)| ImportLauncher { name: ss(n), detail: ss(if *c == 1 { "1 instance".to_string() } else { format!("{c} instances") }), count: *c }).collect(),
    ));
    l.set_import_launcher(0);
    let sources = [
        ("Midnight", "Fabric 1.21.11 · 112 mods · today", ""),
        ("unstable 1.21.11", "Fabric 1.21.11 · 64 mods · 2 days ago", ""),
        ("1.21.11 temiz", "Fabric 1.21.11 · 23 mods · last week", ""),
        ("verity 1.21.1 neoforge", "NeoForge 1.21.1 · 188 mods · 3 weeks ago", "NeoForge does not run in Vesper (Fabric and vanilla only)"),
        ("Performium", "Fabric 1.21.4 · 41 mods · 2 months ago", ""),
        ("1.7.10", "Forge 1.7.10 · 12 mods · last year", "Forge does not run in Vesper (Fabric and vanilla only)"),
    ];
    l.set_import_sources(model(
        sources.iter().map(|(n, d, note)| ImportSource { name: ss(n), detail: ss(d), note: ss(note), supported: note.is_empty() }).collect(),
    ));
    l.set_import_target(ss("Vesper"));
    l.set_import_title(ss("Import Midnight"));
    l.set_import_subtitle(ss("Modrinth App · Fabric 1.21.11 · loader 0.18.4"));
    l.set_import_name(ss("Midnight"));
    l.set_import_full_ok(true);
    l.set_import_vesper(true);
    l.set_import_link(false);
    l.set_import_loading(false);
    l.set_import_mods_total(112);
    l.set_import_mods_found(81);
    l.set_import_mods_local(29);
    l.set_import_mods_disabled(38);
    l.set_import_mods_skipped(2);
    l.set_import_mods_deps(14);
    l.set_import_warnings(strings(vec![
        "Built for another Minecraft version: BadOptimizations, Borderless Fullscreen, Placeholder API".into(),
        "3 files that may hold logins are left out.".into(),
    ]));
}

fn import_rows(link: bool) -> Vec<ImportRow> {
    let rows: [(&str, &str, &str, i32, bool, bool); 8] = [
        ("Options and keybinds", "options.txt", "14.2 KB", 0, true, false),
        ("Server list", "servers.dat", "1.1 KB", 1, true, false),
        ("Mod configs", "config/ · 412 files", "38.6 MB", 2, true, true),
        ("Resource packs", "6 packs", "92.4 MB", 3, true, true),
        ("Shader packs", "3 packs", "41.0 MB", 4, true, true),
        ("Worlds", "9 worlds", "3.4 GB", 5, false, true),
        ("Screenshots", "214 images", "512.8 MB", 6, false, true),
        ("Other mod data", "chesttracker, oneconfig, polyplus, xaero +4", "186.3 MB", 7, false, false),
    ];
    rows.iter()
        .map(|(t, d, size, icon, on, linkable)| ImportRow {
            title: ss(t),
            detail: ss(if link && *linkable { format!("{d} · linked") } else { d.to_string() }),
            size: ss(if link && *linkable { "—" } else { *size }),
            icon: *icon,
            checked: *on,
            enabled: true,
        })
        .collect()
}

type Step = (&'static str, fn(&AppWindow));

/// Screenshots show the Windows/Linux frame unless a step says otherwise.
fn frame_reset(a: &AppWindow) {
    a.set_frame_kind(crate::window_frame::KIND_CUSTOM);
    a.set_frame_rim(true);
    a.set_window_maximized(false);
    a.set_window_active(true);
    a.set_preview_caption_hover(-1);
}

fn reset_overlays(a: &AppWindow) {
    frame_reset(a);
    let l = a.global::<Launcher>();
    l.set_browser_open(false);
    l.set_review_open(false);
    l.set_onboarding_open(false);
    l.set_import_open(false);
    l.set_dialog(0);
    l.set_msa_open(false);
    l.set_busy(false);
    l.set_game_running(false);
    a.set_launching(false);
    a.set_toast_visible(false);
}

const STEPS: &[Step] = &[
    ("home", |a| {
        reset_overlays(a);
        a.set_page(0);
    }),
    ("home-play-hover", |a| a.set_preview_hover(true)),
    ("home-launching", |a| {
        a.set_preview_hover(false);
        a.set_launching(true);
        a.set_launch_progress(0.46);
        app::set_busy(a, "Downloading assets", "2412 of 3998 files", 0.46, true);
    }),
    ("home-running", |a| {
        reset_overlays(a);
        let l = a.global::<Launcher>();
        l.set_game_running(true);
        l.set_game_status(ss("Minecraft is running"));
    }),
    ("home-toast", |a| {
        reset_overlays(a);
        crate::app::toast(a, 0, "Installed 3 items", "Iris Shaders 1.10.8, Sodium 0.8.14 (dependency)");
    }),
    ("instances", |a| {
        reset_overlays(a);
        a.set_page(1);
    }),
    ("mods", |a| {
        a.set_page(2);
        a.global::<Launcher>().set_content_tab(0);
    }),
    ("mods-browser", |a| {
        let l = a.global::<Launcher>();
        l.set_browser_open(true);
        l.set_browse_selected(1);
    }),
    ("mods-review", |a| {
        let l = a.global::<Launcher>();
        l.set_browser_open(false);
        l.set_review_title(ss("Install Iris Shaders"));
        l.set_review_installs(strings(vec!["Iris Shaders 1.10.8+1.21.11-fabric".into(), "Sodium mc1.21.11-0.8.14-fabric — needed by Iris Shaders".into()]));
        l.set_review_optional(model(vec![OptionalData { id: ss("x"), title: ss("Mod Menu"), wanted_by: ss("Iris Shaders"), checked: false }]));
        l.set_review_warnings(strings(vec![]));
        l.set_review_conflicts(strings(vec![]));
        l.set_review_open(true);
    }),
    ("mods-conflict", |a| {
        let l = a.global::<Launcher>();
        l.set_review_title(ss("Install Renderer B"));
        l.set_review_conflicts(strings(vec!["Renderer A (installed) is incompatible with Renderer B.".into()]));
        l.set_review_installs(strings(vec!["Renderer B 2.0".into()]));
        l.set_review_optional(model(vec![]));
    }),
    ("mods-log", |a| {
        reset_overlays(a);
        a.global::<Launcher>().set_content_tab(5);
    }),
    ("onboarding", |a| {
        a.global::<Launcher>().set_content_tab(0);
        a.set_page(0);
        a.global::<Launcher>().set_onboarding_open(true);
    }),
    ("crash", |a| {
        reset_overlays(a);
        let l = a.global::<Launcher>();
        l.set_dialog_title(ss("Minecraft crashed (exit code 1)"));
        l.set_dialog_body(ss("Rendering overlay"));
        l.set_crash_culprit(ss("Zoomify (zoomify)"));
        l.set_crash_evidence(ss("3 stack frame(s) run code injected by zoomify"));
        l.set_crash_tail(strings((0..8).map(|i| format!("[12:0{i}:11] [Render thread/ERROR]: at net.minecraft.class_310.handler$zza000$zoomify$onTick(class_310.java:{i})"))));
        l.set_dialog(3);
    }),
    ("settings", |a| {
        reset_overlays(a);
        a.set_settings_section(0);
        a.set_page(3);
    }),
    ("settings-launching", |a| a.set_settings_section(1)),
    ("settings-account", |a| a.set_settings_section(2)),
    ("settings-java", |a| a.set_settings_section(3)),
    ("settings-instance", |a| a.set_settings_section(7)),
    ("settings-memory", |a| a.set_settings_section(9)),
    ("settings-advanced", |a| a.set_settings_section(11)),
    ("account", |a| {
        a.set_settings_section(0);
        a.set_page(4);
    }),
    // Microsoft sign-in: code, Xbox step, done, errors; then a build without a client id.
    ("account-signin-code", |a| msa_dialog(a, 1)),
    ("account-signin-code-copied", |a| a.global::<Launcher>().set_msa_copied(true)),
    ("account-signin-requesting", |a| msa_dialog(a, 0)),
    ("account-signin-xbox", |a| msa_dialog(a, 2)),
    ("account-signin-ownership", |a| msa_dialog(a, 3)),
    ("account-signin-done", |a| msa_dialog(a, 4)),
    ("account-signin-error-child", |a| msa_error(a, vesper_auth::msa::MsaError::XErr(vesper_auth::msa::error::XERR_CHILD))),
    ("account-signin-error-not-approved", |a| msa_error(a, vesper_auth::msa::MsaError::AppNotApproved)),
    ("account-signin-error-no-game", |a| msa_error(a, vesper_auth::msa::MsaError::NoGame)),
    ("account-remove-confirm", |a| {
        reset_overlays(a);
        let l = a.global::<Launcher>();
        l.set_dialog_title(ss("Remove VesperAlt?"));
        l.set_dialog_body(ss("Vesper forgets this sign-in and deletes its tokens from this computer. You can add the account again any time."));
        l.set_dialog_confirm(ss("Remove"));
        l.set_dialog_danger(true);
        l.set_dialog_list(strings(Vec::new()));
        l.set_dialog(2);
    }),
    ("account-not-configured", |a| {
        reset_overlays(a);
        accounts_demo(a, false);
        a.set_page(4);
    }),
    ("settings-account-not-configured", |a| {
        a.set_settings_section(2);
        a.set_page(3);
    }),
    ("account-restore", |a| {
        accounts_demo(a, true);
        a.set_settings_section(0);
        a.set_page(4);
    }),
    // Window frame (ui/window/frame.slint): caption buttons hovered, maximised, macOS traffic-light room.
    ("frame-caption-hover-close", |a| {
        reset_overlays(a);
        a.set_page(0);
        a.set_preview_caption_hover(2);
    }),
    ("frame-maximized", |a| {
        a.set_preview_caption_hover(-1);
        a.set_window_maximized(true);
    }),
    ("frame-macos", |a| {
        a.set_window_maximized(false);
        a.set_frame_kind(crate::window_frame::KIND_MACOS);
    }),
    // Import from another launcher: pick, review (copy / link), settings only, progress.
    ("import-pick", |a| {
        reset_overlays(a);
        a.set_page(1);
        import_demo(a);
        let l = a.global::<Launcher>();
        l.set_import_mode(0);
        l.set_import_step(0);
        l.set_import_open(true);
    }),
    ("import-review", |a| {
        let l = a.global::<Launcher>();
        l.set_import_rows(model(import_rows(false)));
        l.set_import_total(ss("1.4 GB to copy, mods included"));
        l.set_import_step(1);
    }),
    ("import-review-link", |a| {
        let l = a.global::<Launcher>();
        l.set_import_link(true);
        l.set_import_rows(model(import_rows(true)));
        l.set_import_total(ss("1.1 GB to copy · 3 folders linked"));
    }),
    ("import-identifying", |a| {
        let l = a.global::<Launcher>();
        l.set_import_link(false);
        l.set_import_loading(true);
        l.set_import_loading_label(ss("Looking up 112 mods on Modrinth"));
        l.set_import_rows(model(Vec::new()));
    }),
    ("import-settings-only", |a| {
        let l = a.global::<Launcher>();
        l.set_import_loading(false);
        l.set_import_mode(1);
        l.set_import_rows(model(vec![
            ImportRow { title: ss("Keybinds"), detail: ss("96 settings"), size: ss(""), icon: 0, checked: true, enabled: true },
            ImportRow { title: ss("Video settings"), detail: ss("27 settings"), size: ss(""), icon: 8, checked: true, enabled: true },
            ImportRow { title: ss("Sound"), detail: ss("12 settings"), size: ss(""), icon: 2, checked: false, enabled: true },
            ImportRow { title: ss("Mod configs"), detail: ss("config/ · 412 files"), size: ss("38.6 MB"), icon: 7, checked: true, enabled: true },
        ]));
        l.set_import_total(ss("Only Vesper changes; a backup of what is replaced is kept."));
        l.set_import_warnings(strings(vec!["3 files that may hold logins are left out.".into()]));
    }),
    ("import-progress", |a| {
        let l = a.global::<Launcher>();
        l.set_import_mode(0);
        l.set_import_title(ss("Importing Midnight"));
        l.set_import_progress(0.42);
        l.set_import_progress_label(ss("612.4 MB of 1.4 GB"));
        l.set_import_progress_detail(ss("polyplus-2.6.7+1.21.11.jar"));
        l.set_import_step(2);
    }),
    ("onboarding-import-button", |a| {
        reset_overlays(a);
        a.set_page(0);
        a.global::<Launcher>().set_onboarding_open(true);
    }),
    ("settings-storage-import", |a| {
        reset_overlays(a);
        a.set_settings_section(4);
        a.set_page(3);
    }),
    // A dialog is open: the top bar (drag + window controls) must stay visible above it.
    ("dialog-new-instance", |a| {
        frame_reset(a);
        let l = a.global::<Launcher>();
        a.set_page(1);
        l.set_dialog_title(ss("New instance"));
        l.set_dialog_body(ss("Fabric 1.21.11 with Fabric API, PolyCompose and the Vesper mod. You pick extras before the first start."));
        l.set_dialog_input(ss("Vesper 2"));
        l.set_dialog_confirm(ss("Create"));
        l.set_dialog(1);
    }),
];

pub fn run(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone(), clock: clock.clone() }))
        .map_err(|e| format!("set_platform: {e:?}"))?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });

    let settle = |ms: u64| {
        for _ in 0..(ms / 16) {
            clock.set(clock.get() + Duration::from_millis(16));
            slint::platform::update_timers_and_animations();
        }
    };

    window.set_size(slint::PhysicalSize::new(1280, 800));
    let app = AppWindow::new()?;
    demo(&app);
    app.show()?;

    for (w, h) in [(1280u32, 800u32), (1920, 1080)] {
        window.set_size(slint::PhysicalSize::new(w, h));
        for (name, step) in STEPS {
            step(&app);
            settle(1500);
            let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut buf, w as usize);
            });
            let path = dir.join(format!("{name}-{w}x{h}.png"));
            let file = std::io::BufWriter::new(std::fs::File::create(&path)?);
            let mut enc = png::Encoder::new(file, w, h);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            enc.write_header()?.write_image_data(&bytes)?;
            println!("{}", path.display());
        }
    }
    app.hide()?;
    Ok(())
}
