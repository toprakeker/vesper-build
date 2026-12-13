// No console window for release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod callbacks;
mod cli;
mod content;
mod engine;
mod i18n;
mod images;
mod import;
mod play;
mod shot;
mod system;
mod window_frame;

use slint::ComponentHandle;
use std::cell::RefCell;
use vesper_auth::{AccountSource, Freshness, ModrinthAppSource};

slint::include_modules!();

thread_local! {
    /// The controller state, reachable from UI-thread callbacks posted by workers.
    pub static SHARED: RefCell<Option<app::Shared>> = const { RefCell::new(None) };
    static UI_SHARED: std::cell::Cell<Option<&'static app::Shared>> = const { std::cell::Cell::new(None) };
}

/// A `Send` handle to the controller state for closures that workers post back to the UI thread.
/// It only dereferences on the UI thread (where the state lives); anywhere else it panics.
#[derive(Clone, Copy)]
pub struct UiShared;

impl std::ops::Deref for UiShared {
    type Target = app::Shared;
    fn deref(&self) -> &app::Shared {
        UI_SHARED.with(|c| c.get()).expect("UiShared used off the UI thread")
    }
}

pub(crate) fn set_ui_shared(shared: &app::Shared) {
    let leaked: &'static app::Shared = Box::leak(Box::new(shared.clone()));
    UI_SHARED.with(|c| c.set(Some(leaked)));
}

/// What the UI shows about the account. Built off the UI thread.
pub(crate) struct AccountView {
    name: String,
    initial: String,
    ok: bool,
    can_play: bool,
    status: String,
    left: String,
    fraction: f32,
}

/// Lets long paths wrap after separators (zero-width space after `/` and `\`).
pub(crate) fn breakable_path(path: &str) -> String {
    path.replace('/', "/\u{200B}").replace('\\', "\\\u{200B}")
}

/// Share of a Minecraft token's ~24 h life that is left, for the account page bar.
fn login_fraction(remaining_secs: i64) -> f32 {
    (remaining_secs as f32 / 86_400.0).clamp(0.0, 1.0)
}

pub(crate) fn read_account(auto_refresh: bool) -> AccountView {
    use i18n::t;
    let unavailable = |status: String| AccountView {
        name: t("Not signed in", "Giriş yok").into(),
        initial: "?".into(),
        ok: false,
        can_play: false,
        status,
        left: String::new(),
        fraction: 0.0,
    };
    let source = match ModrinthAppSource::discover() {
        Ok(s) => s,
        Err(_) => {
            return unavailable(t(
                "Sign in to the Modrinth App on this computer once, then reopen Vesper.",
                "Bu bilgisayarda Modrinth App'e bir kez giriş yap, sonra Vesper'i yeniden aç.",
            )
            .into())
        }
    };
    match source.active_account() {
        Ok(Some(acc)) => {
            let initial = acc.username.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            let fresh = acc.freshness(vesper_auth::now_unix());
            let (ok, status, left, fraction) = match fresh {
                Freshness::Fresh { remaining_secs } => {
                    (true, t("Ready to play", "Oynamaya hazır").to_string(), i18n::duration(remaining_secs), login_fraction(remaining_secs))
                }
                Freshness::ExpiringSoon { remaining_secs } => (
                    true,
                    tf!(
                        "Ready. Login renews in {}; Vesper refreshes it through the Modrinth App when needed.",
                        "Hazır. Giriş {} sonra yenilenecek; gerekirse Vesper Modrinth App üzerinden yeniler.",
                        i18n::duration(remaining_secs)
                    ),
                    i18n::duration(remaining_secs),
                    login_fraction(remaining_secs),
                ),
                Freshness::Expired if auto_refresh => (
                    false,
                    t(
                        "Login ran out. Play renews it: Vesper opens the Modrinth App minimised for a few seconds.",
                        "Girişin süresi doldu. Oyna'ya basınca Vesper Modrinth App'i birkaç saniyeliğine küçültülmüş açıp yeniler.",
                    )
                    .into(),
                    String::new(),
                    0.0,
                ),
                Freshness::Expired => (
                    false,
                    t("Login expired. Open the Modrinth App once to refresh it, then press Play.", "Girişin süresi doldu. Modrinth App'i bir kez açıp yenile, sonra Oyna'ya bas.").into(),
                    String::new(),
                    0.0,
                ),
            };
            let can_play = fresh.can_launch() || auto_refresh;
            AccountView { name: acc.username.clone(), initial, ok, can_play, status, left, fraction }
        }
        Ok(None) => unavailable(t(
            "The Modrinth App has no Minecraft account selected. Sign in there once.",
            "Modrinth App'te seçili Minecraft hesabı yok. Orada bir kez giriş yap.",
        )
        .into()),
        Err(e) => unavailable(tf!("Could not read the Modrinth App account: {}", "Modrinth App hesabı okunamadı: {}", e)),
    }
}

pub(crate) fn apply_account(app: &AppWindow, view: AccountView) {
    app.set_account_name(view.name.into());
    app.set_account_initial(view.initial.into());
    app.set_account_ok(view.ok);
    app.set_can_play(view.can_play);
    app.set_status_text(view.status.into());
    app.set_login_left(view.left.into());
    app.set_login_fraction(view.fraction);
    app.set_loading(false);
}

pub(crate) fn load_account_async(app: &AppWindow, auto_refresh: bool) {
    app.set_loading(true);
    app::spawn(&app.as_weak(), move || read_account(auto_refresh), apply_account);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--screenshot") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "screenshots".into());
        return shot::run(&dir);
    }
    if cli::wants_cli(&args) {
        std::process::exit(cli::run(&args));
    }

    // Frameless window with our own title bar (window_frame.rs, ui/window/frame.slint).
    if let Err(e) = window_frame::select_backend() {
        eprintln!("vesper: winit backend: {e}");
    }
    let app = AppWindow::new()?;
    window_frame::install(&app);
    app.set_launcher_version(env!("CARGO_PKG_VERSION").into());
    callbacks::setup(&app)?;
    app.show()?;
    if args.iter().any(|a| a == "--minimised" || a == "--minimized") {
        app.window().set_minimized(true);
    }
    slint::run_event_loop()?;
    app.hide()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn path_text() {
        assert_eq!(super::breakable_path("a/b"), "a/\u{200B}b");
        assert_eq!(super::breakable_path(r"C:\x"), "C:\\\u{200B}x");
    }

    #[test]
    fn login_fraction_is_clamped() {
        assert_eq!(super::login_fraction(0), 0.0);
        assert_eq!(super::login_fraction(200_000), 1.0);
        assert!((super::login_fraction(43_200) - 0.5).abs() < 1e-6);
    }
}
