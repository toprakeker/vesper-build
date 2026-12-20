// No console window for release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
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
mod uitest;
mod watch;
mod window_frame;

use slint::ComponentHandle;
use std::cell::RefCell;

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

/// Lets long paths wrap after separators (zero-width space after `/` and `\`).
pub(crate) fn breakable_path(path: &str) -> String {
    path.replace('/', "/\u{200B}").replace('\\', "\\\u{200B}")
}

pub(crate) use account::load_account_async;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--screenshot") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "screenshots".into());
        return shot::run(&dir);
    }
    if args.iter().any(|a| a == "--ui-test") {
        std::process::exit(uitest::run(&args));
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
}
