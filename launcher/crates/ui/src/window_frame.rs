//! Window frame glue: the top bar is the title bar (see `ui/window/frame.slint`).
//!
//! - Windows: frameless (`no-frame`), but winit keeps WS_CAPTION | WS_SIZEBOX, so Aero Snap, Win+arrows,
//!   Alt+F4 and Alt+Space work. DWM gives rounded corners (Windows 11), the shadow and a navy border.
//!   The maximise button answers WM_NCHITTEST with HTMAXBUTTON, which brings up the snap-layouts flyout.
//! - macOS: native traffic lights over a transparent, full-size-content title bar.
//! - Linux: frameless with our controls; Slint's `resize-border-width` handles edge resizing.

use crate::AppWindow;
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use std::time::Duration;

/// Mirrors `FrameKind` in frame.slint.
pub const KIND_CUSTOM: i32 = 1;
pub const KIND_MACOS: i32 = 2;

pub fn frame_kind() -> i32 {
    if cfg!(target_os = "macos") { KIND_MACOS } else { KIND_CUSTOM }
}

/// Picks the winit backend with our per-OS window attributes. Call before creating the window.
pub fn select_backend() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(window_attributes)
        .select()?;
    // Wayland matches the window to vesper.desktop (and its icon) by app id.
    #[cfg(target_os = "linux")]
    slint::set_xdg_app_id("vesper")?;
    Ok(())
}

fn window_attributes(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    #[cfg(target_os = "windows")]
    let attrs = {
        use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
        attrs.with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round)
    };
    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true)
    };
    attrs
}

/// Wires the caption buttons and keeps `window-maximized` / `window-active` in sync.
pub fn install(app: &AppWindow) {
    app.set_frame_kind(frame_kind());
    // Windows 11 and macOS draw their own window border.
    #[cfg(windows)]
    let os_border = win::is_windows_11();
    #[cfg(not(windows))]
    let os_border = cfg!(target_os = "macos");
    app.set_frame_rim(!os_border);

    let weak = app.as_weak();
    app.on_minimize_window(move || {
        if let Some(app) = weak.upgrade() {
            app.window().set_minimized(true);
        }
    });
    let weak = app.as_weak();
    app.on_toggle_maximize_window(move || {
        if let Some(app) = weak.upgrade() {
            let maximized = app.window().with_winit_window(|w| w.is_maximized()).unwrap_or(false);
            app.window().set_maximized(!maximized);
        }
    });
    let weak = app.as_weak();
    app.on_close_window(move || {
        if let Some(app) = weak.upgrade() {
            // Same path as Alt+F4 / the OS close button, so close-request handlers still apply.
            app.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
        }
    });

    let weak = app.as_weak();
    let mut native_ready = false;
    app.window().on_winit_window_event(move |window, event| {
        use winit::event::WindowEvent as E;
        if !native_ready {
            native_ready = true;
            #[cfg(windows)]
            {
                win::install(window, weak.clone());
            }
            #[cfg(not(windows))]
            let _ = window;
            sync_soon(weak.clone());
        }
        match event {
            E::Resized(_) | E::ScaleFactorChanged { .. } | E::Moved(_) => sync_soon(weak.clone()),
            E::Focused(focused) => {
                if let Some(app) = weak.upgrade() {
                    app.set_window_active(*focused);
                    if *focused {
                        // Fallback for missed folder events: look at the mods folders again.
                        crate::watch::on_focus(&app);
                    }
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Reads the maximised state and the maximise button's geometry once Slint has handled the event that
/// changed them (the filter runs before Slint lays out the new size).
fn sync_soon(weak: slint::Weak<AppWindow>) {
    slint::Timer::single_shot(Duration::ZERO, move || {
        let Some(app) = weak.upgrade() else { return };
        let maximized = app.window().with_winit_window(|w| w.is_maximized()).unwrap_or(false);
        app.set_window_maximized(maximized);
        #[cfg(windows)]
        {
            let sf = app.window().scale_factor();
            win::set_max_button_rect(
                app.get_caption_max_x() * sf,
                app.get_caption_max_y() * sf,
                app.get_caption_max_size() * sf,
            );
        }
    });
}

#[cfg(windows)]
mod win {
    //! Window procedure subclass for the snap-layouts flyout. Declares the few Win32 functions it needs
    //! instead of pulling in a bindings crate.
    #![allow(non_snake_case, clippy::upper_case_acronyms)]

    use crate::AppWindow;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;

    type HWND = *mut c_void;
    type WPARAM = usize;
    type LPARAM = isize;
    type LRESULT = isize;
    type SUBCLASSPROC = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct TRACKMOUSEEVENT {
        cbSize: u32,
        dwFlags: u32,
        hwndTrack: HWND,
        dwHoverTime: u32,
    }
    #[repr(C)]
    struct OSVERSIONINFOW {
        dwOSVersionInfoSize: u32,
        dwMajorVersion: u32,
        dwMinorVersion: u32,
        dwBuildNumber: u32,
        dwPlatformId: u32,
        szCSDVersion: [u16; 128],
    }

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(hwnd: HWND, proc_: SUBCLASSPROC, id: usize, data: usize) -> i32;
        fn RemoveWindowSubclass(hwnd: HWND, proc_: SUBCLASSPROC, id: usize) -> i32;
        fn DefSubclassProc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ScreenToClient(hwnd: HWND, point: *mut POINT) -> i32;
        fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
        fn IsZoomed(hwnd: HWND) -> i32;
        fn TrackMouseEvent(track: *mut TRACKMOUSEEVENT) -> i32;
        fn LoadImageW(inst: *mut c_void, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
        fn SendMessageW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }

    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCMOUSEMOVE: u32 = 0x00A0;
    const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    const WM_NCLBUTTONUP: u32 = 0x00A2;
    const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
    const WM_NCMOUSELEAVE: u32 = 0x02A2;
    const WM_NCDESTROY: u32 = 0x0082;
    const HTMAXBUTTON: usize = 9;
    const TME_LEAVE: u32 = 0x2;
    const TME_NONCLIENT: u32 = 0x10;
    const SW_MAXIMIZE: i32 = 3;
    const SW_RESTORE: i32 = 9;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const SUBCLASS_ID: usize = 0x7665_7370; // "vesp"
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;
    /// RT_GROUP_ICON id written by build_winres.rs.
    const APP_ICON_ID: usize = 1;

    thread_local! {
        /// Maximise button in client pixels: x, y, size. Zero size = not hit-tested.
        static MAX_RECT: Cell<(f32, f32, f32)> = const { Cell::new((0.0, 0.0, 0.0)) };
        static HOVER: Cell<bool> = const { Cell::new(false) };
        static PRESSED: Cell<bool> = const { Cell::new(false) };
        static APP: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    }

    pub fn is_windows_11() -> bool {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            dwMajorVersion: 0,
            dwMinorVersion: 0,
            dwBuildNumber: 0,
            dwPlatformId: 0,
            szCSDVersion: [0; 128],
        };
        // SAFETY: plain out-parameter call with a correctly sized struct.
        unsafe { RtlGetVersion(&mut info) == 0 && info.dwMajorVersion >= 10 && info.dwBuildNumber >= 22000 }
    }

    pub fn set_max_button_rect(x: f32, y: f32, size: f32) {
        MAX_RECT.with(|r| r.set((x, y, size)));
    }

    pub fn install(window: &slint::Window, app: slint::Weak<AppWindow>) {
        let hwnd = window.with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as HWND),
            _ => None,
        });
        let Some(hwnd) = hwnd.flatten() else { return };
        APP.with(|a| *a.borrow_mut() = Some(app));
        // SAFETY: hwnd is this thread's live window; the subclass is removed on WM_NCDESTROY.
        unsafe {
            let dark: i32 = 1;
            DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const i32).cast(), 4);
            // COLORREF 0x00BBGGRR: the `stroke` token #262E3A, a quiet navy hairline instead of grey/accent.
            let border: u32 = 0x003A_2E26;
            DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&border as *const u32).cast(), 4);
            SetWindowSubclass(hwnd, subclass_proc, SUBCLASS_ID, 0);
        }
        set_exe_icons(hwnd);
    }

    /// Alt+Tab and the taskbar ask for ICON_BIG, which Slint's `Window.icon` (ICON_SMALL) does not set.
    /// Load both sizes from the icon embedded in Vesper.exe so they use the hand-tuned small renders.
    fn set_exe_icons(hwnd: HWND) {
        // SAFETY: module handle of this exe, MAKEINTRESOURCE id, shared icons are never freed.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let dpi = GetDpiForWindow(hwnd).max(96);
            for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let px = GetSystemMetricsForDpi(metric, dpi);
                let icon = LoadImageW(module, APP_ICON_ID as *const u16, IMAGE_ICON, px, px, LR_SHARED);
                if !icon.is_null() {
                    SendMessageW(hwnd, WM_SETICON, which, icon as LPARAM);
                }
            }
        }
    }

    fn set_state(hover: bool, pressed: bool) {
        let changed = HOVER.with(|h| h.replace(hover)) != hover || PRESSED.with(|p| p.replace(pressed)) != pressed;
        if !changed {
            return;
        }
        let Some(weak) = APP.with(|a| a.borrow().clone()) else { return };
        // Deferred: this runs inside the window procedure, possibly while Slint is mid-update.
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = weak.upgrade() {
                app.set_native_max_hover(hover);
                app.set_native_max_pressed(pressed);
            }
        });
    }

    fn over_max_button(hwnd: HWND, lparam: LPARAM) -> bool {
        let (x, y, size) = MAX_RECT.with(|r| r.get());
        if size <= 0.0 {
            return false;
        }
        let mut p = POINT { x: (lparam & 0xFFFF) as i16 as i32, y: ((lparam >> 16) & 0xFFFF) as i16 as i32 };
        // SAFETY: valid hwnd and out-parameter.
        unsafe { ScreenToClient(hwnd, &mut p) };
        let (px, py) = (p.x as f32, p.y as f32);
        px >= x && px < x + size && py >= y && py < y + size
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST if over_max_button(hwnd, lparam) => return HTMAXBUTTON as LRESULT,
            WM_NCMOUSEMOVE => {
                if wparam == HTMAXBUTTON {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: valid struct for this window.
                    unsafe { TrackMouseEvent(&mut t) };
                    set_state(true, PRESSED.with(|p| p.get()));
                } else {
                    set_state(false, false);
                }
            }
            WM_NCMOUSELEAVE => set_state(false, false),
            WM_MOUSEMOVE if HOVER.with(|h| h.get()) => set_state(false, false),
            // Swallow the press so DefWindowProc doesn't draw the legacy caption button.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam == HTMAXBUTTON => {
                set_state(true, true);
                return 0;
            }
            WM_NCLBUTTONUP if wparam == HTMAXBUTTON => {
                if PRESSED.with(|p| p.get()) {
                    // SAFETY: valid hwnd.
                    unsafe { ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE }) };
                }
                set_state(false, false);
                return 0;
            }
            WM_NCDESTROY => {
                // SAFETY: removing our own subclass from this window.
                unsafe { RemoveWindowSubclass(hwnd, subclass_proc, SUBCLASS_ID) };
            }
            _ => {}
        }
        // SAFETY: forwards the message unchanged to the next handler (winit, Slint's own subclass).
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }
}
