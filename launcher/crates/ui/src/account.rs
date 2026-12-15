//! Accounts: what the title bar / Home / Accounts page show, the account switcher, and the
//! Microsoft sign-in dialog (device code). Network and secure-store work runs on worker threads.

use crate::app::{self, DialogAction, Shared, ss, toast};
use crate::engine::{self, Engine};
use crate::i18n::{self, t};
use crate::{AccountRow, AppWindow, Launcher, images, tf};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vesper_auth::accounts::{self, MODRINTH_ID, Registry, Source};
use vesper_auth::msa::{self, MsaError, Stage};
use vesper_auth::store::SecretStore;
use vesper_auth::{AccountSource, Freshness, ModrinthAppSource};

/// A Microsoft sign-in in progress (the dialog is open).
pub struct MsaSession {
    pub seq: u64,
    pub cancel: Arc<AtomicBool>,
    pub code: String,
    pub open_url: String,
}

thread_local! {
    /// Skin heads by account id (UI thread only: `slint::Image` is not `Send`).
    static HEADS: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    static COPIED_TIMER: slint::Timer = slint::Timer::default();
}

/// What the UI shows about the active account. Built off the UI thread.
pub struct AccountView {
    pub name: String,
    pub initial: String,
    pub ok: bool,
    pub can_play: bool,
    pub status: String,
    pub left: String,
    pub fraction: f32,
    pub source: String,
}

/// One row of the switcher (Send; turned into `AccountRow` on the UI thread).
#[derive(Clone)]
pub struct RowView {
    pub id: String,
    pub uuid: String,
    pub name: String,
    pub detail: String,
    pub source: Source,
    pub active: bool,
    pub needs_sign_in: bool,
    pub skin_url: Option<String>,
}

pub struct AccountsView {
    pub active: AccountView,
    pub rows: Vec<RowView>,
    pub msa_configured: bool,
    pub client_note: String,
    pub store_name: String,
    /// An account is chosen (it may still need attention).
    pub has_account: bool,
    /// The Modrinth App is on this computer (its account can be used).
    pub modrinth_app: bool,
}

/// Share of a Minecraft token's ~24 h life that is left, for the account page bar.
pub fn login_fraction(remaining_secs: i64) -> f32 {
    (remaining_secs as f32 / 86_400.0).clamp(0.0, 1.0)
}

fn initial_of(name: &str) -> String {
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

fn unavailable(status: String, source: String) -> AccountView {
    AccountView {
        name: t("Not signed in", "Giriş yok").into(),
        initial: "?".into(),
        ok: false,
        can_play: false,
        status,
        left: String::new(),
        fraction: 0.0,
        source,
    }
}

fn source_label(s: Source) -> String {
    match s {
        Source::Microsoft => t("Microsoft account", "Microsoft hesabı").into(),
        Source::Modrinth => t("From the Modrinth App", "Modrinth App'ten").into(),
    }
}

/// The Modrinth App account (read-only), as before: name + freshness.
fn modrinth_view(auto_refresh: bool) -> (AccountView, Option<(String, String)>) {
    let src_label = source_label(Source::Modrinth);
    let source = match ModrinthAppSource::discover() {
        Ok(s) => s,
        Err(_) => {
            return (
                unavailable(
                    t("The Modrinth App is not on this computer. Add your Microsoft account on the Accounts page.", "Modrinth App bu bilgisayarda yok. Hesaplar sayfasından Microsoft hesabını ekle.").into(),
                    src_label,
                ),
                None,
            );
        }
    };
    match source.active_account() {
        Ok(Some(acc)) => {
            let fresh = acc.freshness(vesper_auth::now_unix());
            let (ok, status, left, fraction) = match fresh {
                Freshness::Fresh { remaining_secs } => (true, t("Ready to play", "Oynamaya hazır").to_string(), i18n::duration(remaining_secs), login_fraction(remaining_secs)),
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
            let ident = Some((acc.uuid.clone(), acc.username.clone()));
            (AccountView { name: acc.username.clone(), initial: initial_of(&acc.username), ok, can_play, status, left, fraction, source: src_label }, ident)
        }
        Ok(None) => (
            unavailable(t("The Modrinth App has no Minecraft account selected. Sign in there once, or add your Microsoft account here.", "Modrinth App'te seçili Minecraft hesabı yok. Orada bir kez giriş yap ya da Microsoft hesabını buraya ekle.").into(), src_label),
            None,
        ),
        Err(e) => (unavailable(tf!("Could not read the Modrinth App account: {}", "Modrinth App hesabı okunamadı: {}", e), src_label), None),
    }
}

/// A Microsoft account from the list: freshness from the stored token, no network.
fn microsoft_view(engine: &Engine, e: &accounts::Entry, configured: bool) -> AccountView {
    let src = source_label(Source::Microsoft);
    let base = |ok: bool, can_play: bool, status: String, left: String, fraction: f32| AccountView {
        name: e.name.clone(),
        initial: initial_of(&e.name),
        ok,
        can_play,
        status,
        left,
        fraction,
        source: src.clone(),
    };
    if e.needs_sign_in {
        return base(false, false, t("The Microsoft sign-in expired. Press Sign in again on the Accounts page.", "Microsoft girişinin süresi doldu. Hesaplar sayfasında Tekrar giriş yap'a bas.").into(), String::new(), 0.0);
    }
    let store = engine::secret_store(&engine.dirs.root);
    let remaining = accounts::stored_expiry(store.as_ref(), e).map(|x| x - vesper_auth::now_unix()).unwrap_or(0);
    if remaining >= vesper_auth::MIN_LAUNCH_SECS {
        base(true, true, t("Ready to play", "Oynamaya hazır").into(), i18n::duration(remaining), login_fraction(remaining))
    } else if configured && accounts::has_refresh_token(store.as_ref(), &e.uuid) {
        base(
            true,
            true,
            t("Ready. The Minecraft login renews itself when you press Play.", "Hazır. Minecraft girişi Oyna'ya basınca kendiliğinden yenilenir.").into(),
            i18n::duration(remaining.max(0)),
            0.0,
        )
    } else if !configured {
        base(false, false, t("This build cannot renew Microsoft sign-ins (no Microsoft app id). Use the Modrinth App account for now.", "Bu sürüm Microsoft girişlerini yenileyemiyor (Microsoft uygulama kimliği yok). Şimdilik Modrinth App hesabını kullan.").into(), String::new(), 0.0)
    } else {
        base(false, false, t("Sign in again on the Accounts page.", "Hesaplar sayfasından tekrar giriş yap.").into(), String::new(), 0.0)
    }
}

/// Everything the account UI needs. Runs on a worker thread.
pub fn read_accounts(engine: &Engine) -> AccountsView {
    let root = &engine.dirs.root;
    let reg = Registry::load(root);
    let client = msa::client_id(&engine.settings.msa_client_id);
    let configured = matches!(client, Some(Ok(_)));
    let client_note = match &client {
        None => t("Not configured in this build. Microsoft accounts cannot be added until Vesper's Microsoft app is approved.", "Bu sürümde ayarlı değil. Vesper'in Microsoft uygulaması onaylanana kadar Microsoft hesabı eklenemez.").to_string(),
        Some(Err(e)) => tf!("The Microsoft app id in settings.json is not usable: {}", "settings.json'daki Microsoft uygulama kimliği kullanılamıyor: {}", e),
        Some(Ok((_, msa::ClientIdSource::Build))) => t("Vesper's own Microsoft app (built in). Device-code sign-in, no password ever reaches Vesper.", "Vesper'in kendi Microsoft uygulaması (yerleşik). Cihaz koduyla giriş; şifre Vesper'e hiç ulaşmaz.").into(),
        Some(Ok((_, msa::ClientIdSource::Settings))) => t("Vesper's own Microsoft app (from settings.json). Device-code sign-in, no password ever reaches Vesper.", "Vesper'in kendi Microsoft uygulaması (settings.json'dan). Cihaz koduyla giriş; şifre Vesper'e hiç ulaşmaz.").into(),
    };
    let has_msa = reg.accounts.iter().any(|e| e.source == Source::Microsoft);
    // Only open (probe) the store when there are Microsoft accounts; otherwise name the OS store.
    let store_name = if has_msa { engine::secret_store(root).name().to_string() } else { vesper_auth::store::KeyringStore::new(vesper_auth::store::SERVICE).name().to_string() };
    // The 0600 fallback file (Linux without a keyring) in words.
    let store_name = if store_name.starts_with("file") {
        t("A private file only your user can read (no system keyring found)", "Yalnızca senin kullanıcının okuyabildiği özel bir dosya (sistem anahtarlığı bulunamadı)").to_string()
    } else {
        store_name
    };

    let wants_modrinth = reg.find(MODRINTH_ID).is_some();
    let (modrinth, ident) = if wants_modrinth { modrinth_view(engine.settings.auto_refresh_login) } else { (unavailable(String::new(), String::new()), None) };
    let active_id = reg.active.clone().filter(|id| reg.find(id).is_some());
    let mut rows = Vec::new();
    for e in &reg.accounts {
        let id = e.id();
        let active = active_id.as_deref() == Some(id.as_str());
        match e.source {
            Source::Microsoft => rows.push(RowView {
                id,
                uuid: e.uuid.clone(),
                name: e.name.clone(),
                detail: source_label(Source::Microsoft),
                source: Source::Microsoft,
                active,
                needs_sign_in: e.needs_sign_in,
                skin_url: e.skin_url.clone(),
            }),
            Source::Modrinth => {
                let (uuid, name) = ident.clone().unwrap_or_else(|| (String::new(), t("Modrinth App account", "Modrinth App hesabı").into()));
                let detail = if ident.is_some() { source_label(Source::Modrinth) } else { t("Nobody signed in to the Modrinth App", "Modrinth App'te giriş yapılmamış").into() };
                rows.push(RowView { id, uuid, name, detail, source: Source::Modrinth, active, needs_sign_in: false, skin_url: None });
            }
        }
    }
    let active = match active_id.as_deref().and_then(|id| reg.find(id)) {
        Some(e) if e.source == Source::Microsoft => microsoft_view(engine, e, configured),
        Some(_) => modrinth,
        None => unavailable(t("Sign in with your Microsoft account to play.", "Oynamak için Microsoft hesabınla giriş yap.").into(), String::new()),
    };
    let has_account = active_id.as_deref().and_then(|id| reg.find(id)).is_some();
    let modrinth_app = vesper_auth::accounts::modrinth_app_present();
    AccountsView { active, rows, msa_configured: configured, client_note, store_name, has_account, modrinth_app }
}

fn row_model(rows: &[RowView]) -> Vec<AccountRow> {
    HEADS.with(|h| {
        let h = h.borrow();
        rows.iter()
            .map(|r| {
                let head = h.get(&r.uuid).cloned();
                AccountRow {
                    id: ss(&r.id),
                    name: ss(&r.name),
                    initial: ss(initial_of(&r.name)),
                    detail: ss(&r.detail),
                    source: if r.source == Source::Microsoft { 0 } else { 1 },
                    active: r.active,
                    needs_sign_in: r.needs_sign_in,
                    has_head: head.is_some(),
                    head: head.unwrap_or_default(),
                }
            })
            .collect()
    })
}

fn push_heads(app: &AppWindow, rows: &[RowView]) {
    let l = app.global::<Launcher>();
    l.set_accounts(ModelRc::new(VecModel::from(row_model(rows))));
    let active = rows.iter().find(|r| r.active).and_then(|r| HEADS.with(|h| h.borrow().get(&r.uuid).cloned()));
    l.set_account_has_head(active.is_some());
    l.set_account_head(active.unwrap_or_default());
}

pub fn apply_accounts(app: &AppWindow, view: AccountsView) {
    let a = view.active;
    app.set_account_name(a.name.into());
    app.set_account_initial(a.initial.into());
    app.set_account_ok(a.ok);
    app.set_can_play(a.can_play);
    app.set_status_text(a.status.into());
    app.set_login_left(a.left.into());
    app.set_login_fraction(a.fraction);
    app.set_loading(false);
    let l = app.global::<Launcher>();
    l.set_account_source(ss(a.source));
    l.set_msa_configured(view.msa_configured);
    l.set_msa_client_note(ss(view.client_note));
    l.set_msa_store(ss(view.store_name));
    l.set_has_account(view.has_account);
    l.set_modrinth_installed(view.modrinth_app || view.rows.iter().any(|r| r.source == Source::Modrinth));
    push_heads(app, &view.rows);
    // Heads not loaded yet: fetch them (disk cache first, then Mojang's texture server).
    let missing: Vec<(String, Option<String>)> =
        HEADS.with(|h| view.rows.iter().filter(|r| !r.uuid.is_empty() && !h.borrow().contains_key(&r.uuid)).map(|r| (r.uuid.clone(), r.skin_url.clone())).collect());
    if missing.is_empty() {
        return;
    }
    let (http, cache) = {
        let st = crate::UiShared;
        let st = st.borrow();
        (st.engine.http.clone(), st.dirs().cache())
    };
    let rows = view.rows.clone();
    app::spawn(
        &app.as_weak(),
        move || missing.into_iter().map(|(uuid, url)| (uuid.clone(), head_pixels(&http, &cache, &uuid, url.as_deref()))).collect::<Vec<_>>(),
        move |app, heads| {
            HEADS.with(|h| {
                let mut h = h.borrow_mut();
                for (uuid, px) in heads {
                    if let Some(px) = px {
                        h.insert(uuid, Image::from_rgba8(px));
                    }
                }
            });
            push_heads(app, &rows);
        },
    );
}

/// The face (+ hat layer) of a skin as 64x64 pixels, cached per uuid for a day. Worker thread.
fn head_pixels(http: &vesper_core::http::UreqHttp, cache: &Path, uuid: &str, skin_url: Option<&str>) -> Option<images::Pixels> {
    use vesper_core::meta::HttpGet;
    let path = cache.join("heads").join(format!("{}.png", vesper_core::paths::sanitize(uuid)));
    let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 86_400);
    if fresh {
        if let Some(p) = std::fs::read(&path).ok().and_then(|b| images::decode(&b)) {
            return Some(p);
        }
    }
    let url = skin_url.map(str::to_owned).or_else(|| msa::public_skin_url(&msa::http::UreqTransport::default(), msa::SESSION_SERVER, uuid));
    let rendered = url.and_then(|u| http.get(&u).ok()).and_then(|b| images::skin_head(&b, 64));
    match rendered {
        Some(img) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = img.save_with_format(&path, image::ImageFormat::Png);
            Some(images::rgba_pixels(img))
        }
        // Offline: an old cached head is better than none.
        None => std::fs::read(&path).ok().and_then(|b| images::decode(&b)),
    }
}

/// Reloads the account state off the UI thread.
pub fn load_account_async(app: &AppWindow) {
    app.set_loading(true);
    let engine = crate::UiShared.borrow().engine.clone();
    app::spawn(&app.as_weak(), move || read_accounts(&engine), apply_accounts);
}

// ---------------------------------------------------------------- switching

pub fn activate(app: &AppWindow, shared: &Shared, id: &str) {
    let root = shared.borrow().dirs().root.clone();
    let mut reg = Registry::load(&root);
    if !reg.set_active(id) {
        return;
    }
    if let Err(e) = reg.save(&root) {
        toast(app, 1, t("Could not switch accounts", "Hesap değiştirilemedi"), &e.to_string());
        return;
    }
    let name = reg.find(id).map(|e| e.name.clone()).filter(|n| !n.is_empty());
    toast(app, 0, t("Account switched", "Hesap değişti"), &match name {
        Some(n) => tf!("Vesper plays as {} now.", "Vesper artık {} olarak oynuyor.", n),
        None => t("Vesper plays with the Modrinth App account now.", "Vesper artık Modrinth App hesabıyla oynuyor.").into(),
    });
    load_account_async(app);
}

pub fn use_modrinth(app: &AppWindow, shared: &Shared) {
    let root = shared.borrow().dirs().root.clone();
    let mut reg = Registry::load(&root);
    reg.use_modrinth();
    let _ = reg.save(&root);
    toast(app, 0, t("Using the Modrinth App account", "Modrinth App hesabı kullanılıyor"), t("Vesper reads it read-only and never changes it.", "Vesper onu yalnızca okur, hiç değiştirmez."));
    load_account_async(app);
}

/// Asks before removing (the confirm dialog calls [`remove_confirmed`]).
pub fn ask_remove(app: &AppWindow, shared: &Shared, id: &str) {
    let root = shared.borrow().dirs().root.clone();
    let reg = Registry::load(&root);
    let Some(e) = reg.find(id) else { return };
    let (title, body) = match e.source {
        Source::Microsoft => (
            tf!("Remove {}?", "{} kaldırılsın mı?", e.name),
            t("Vesper forgets this sign-in and deletes its tokens from this computer. You can add the account again any time.", "Vesper bu girişi unutur ve anahtarlarını bu bilgisayardan siler. Hesabı istediğin zaman yeniden ekleyebilirsin.").to_string(),
        ),
        Source::Modrinth => (
            t("Stop using the Modrinth App account?", "Modrinth App hesabı kullanılmasın mı?").to_string(),
            t("Vesper stops reading it. The Modrinth App itself is not changed; bring it back with Use the account from the Modrinth App.", "Vesper onu okumayı bırakır. Modrinth App'in kendisi değişmez; Modrinth App'teki hesabı kullan ile geri getirebilirsin.").to_string(),
        ),
    };
    crate::callbacks::confirm_dialog(app, shared, DialogAction::RemoveAccount(id.to_owned()), &title, &body, t("Remove", "Kaldır"), true);
}

pub fn remove_confirmed(app: &AppWindow, shared: &Shared, id: &str) {
    let root = shared.borrow().dirs().root.clone();
    let store = engine::secret_store(&root);
    match accounts::remove_account(&root, store.as_ref(), id) {
        Ok(()) => toast(app, 0, t("Account removed", "Hesap kaldırıldı"), ""),
        Err(e) => toast(app, 1, t("Could not remove the account", "Hesap kaldırılamadı"), &engine::msa_message(&e)),
    }
    load_account_async(app);
}

// ---------------------------------------------------------------- Microsoft sign-in dialog

fn is_current(seq: u64) -> bool {
    crate::UiShared.borrow().msa.as_ref().is_some_and(|s| s.seq == seq)
}

fn show_error(app: &AppWindow, e: &MsaError) {
    let m = e.user_message(i18n::is_turkish());
    let l = app.global::<Launcher>();
    // "Use the account from the Modrinth App" only helps people who have it.
    let body = if vesper_auth::accounts::modrinth_app_present() {
        m.body
    } else {
        without_modrinth_hint(&m.body)
    };
    l.set_msa_error_title(ss(m.title));
    l.set_msa_error_body(ss(body));
    l.set_msa_error_soft(matches!(e, MsaError::AppNotApproved | MsaError::RateLimited));
    l.set_msa_stage(5);
    l.set_msa_open(true);
}

/// Drops the "use the Modrinth App account" sentence from a sign-in message for people without it.
fn without_modrinth_hint(body: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for s in body.split_inclusive(". ") {
        let l = s.to_lowercase();
        if l.contains("modrinth app") {
            continue;
        }
        out.push(s);
    }
    let joined = out.concat().trim().to_string();
    if joined.is_empty() { body.to_string() } else if joined.ends_with('.') { joined } else { format!("{joined}.") }
}

/// "https://www.microsoft.com/link" -> "microsoft.com/link" for the button.
pub fn short_link(url: &str) -> String {
    let s = url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    s.split('?').next().unwrap_or(s).trim_end_matches('/').to_owned()
}

fn on_stage(app: &AppWindow, seq: u64, stage: Stage) {
    if !is_current(seq) {
        return;
    }
    let l = app.global::<Launcher>();
    match stage {
        Stage::RequestingCode => l.set_msa_stage(0),
        Stage::WaitingForUser { expires_in_secs } => {
            l.set_msa_expires(ss(tf!("{} left", "{} kaldı", i18n::duration(expires_in_secs as i64))));
        }
        Stage::SigningInToXbox => l.set_msa_stage(2),
        Stage::CheckingOwnership => l.set_msa_stage(3),
        Stage::Done => {}
    }
}

/// Opens the dialog and runs the device-code sign-in on a worker thread.
pub fn start_sign_in(app: &AppWindow, shared: &Shared) {
    if let Some(old) = shared.borrow_mut().msa.take() {
        old.cancel.store(true, Ordering::Relaxed);
    }
    let l = app.global::<Launcher>();
    l.set_msa_code(ss(""));
    l.set_msa_copied(false);
    l.set_msa_expires(ss(""));
    l.set_msa_link(ss("microsoft.com/link"));
    l.set_msa_stage(0);
    l.set_msa_open(true);
    let (settings, root) = {
        let st = shared.borrow();
        (st.engine.settings.clone(), st.dirs().root.clone())
    };
    let client = match engine::msa_client(&settings) {
        Ok(c) => c,
        Err(e) => return show_error(app, &e),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let seq = {
        let mut st = shared.borrow_mut();
        st.msa_seq += 1;
        let seq = st.msa_seq;
        st.msa = Some(MsaSession { seq, cancel: cancel.clone(), code: String::new(), open_url: String::new() });
        seq
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let w = weak.clone();
        let result = (|| -> Result<accounts::Entry, MsaError> {
            let dc = client.request_code()?;
            let (code, open_url, link) = (dc.user_code.clone(), dc.open_url().to_owned(), short_link(&dc.verification_uri));
            let expires = dc.expires_in;
            app::post(&w, move |app| {
                if !is_current(seq) {
                    return;
                }
                if let Some(s) = crate::UiShared.borrow_mut().msa.as_mut() {
                    s.code = code.clone();
                    s.open_url = open_url;
                }
                let l = app.global::<Launcher>();
                l.set_msa_code(ss(&code));
                l.set_msa_link(ss(link));
                l.set_msa_expires(ss(tf!("{} left", "{} kaldı", i18n::duration(expires as i64))));
                l.set_msa_stage(1);
            });
            let w2 = w.clone();
            let signed = client.finish_sign_in(&dc, &cancel, &msa::real_sleep, &vesper_core::now_unix, &move |stage| {
                app::post(&w2, move |app| on_stage(app, seq, stage));
            })?;
            if cancel.load(Ordering::Relaxed) {
                return Err(MsaError::Cancelled);
            }
            let store = engine::secret_store(&root);
            accounts::save_sign_in(&root, store.as_ref(), &signed, vesper_core::now_unix())
        })();
        app::post(&weak, move |app| finish_sign_in(app, seq, result));
    });
}

fn finish_sign_in(app: &AppWindow, seq: u64, result: Result<accounts::Entry, MsaError>) {
    if !is_current(seq) {
        return;
    }
    let l = app.global::<Launcher>();
    match result {
        Ok(entry) => {
            crate::UiShared.borrow_mut().msa = None;
            l.set_msa_done_name(ss(&entry.name));
            l.set_msa_done_initial(ss(initial_of(&entry.name)));
            l.set_msa_stage(4);
            load_account_async(app);
        }
        Err(MsaError::Cancelled) => {
            crate::UiShared.borrow_mut().msa = None;
            l.set_msa_open(false);
        }
        Err(e) => {
            crate::UiShared.borrow_mut().msa = None;
            show_error(app, &e);
        }
    }
}

/// Cancel / Close / Done.
pub fn close_sign_in(app: &AppWindow, shared: &Shared) {
    if let Some(s) = shared.borrow_mut().msa.take() {
        s.cancel.store(true, Ordering::Relaxed);
    }
    app.global::<Launcher>().set_msa_open(false);
}

fn flash_copied(app: &AppWindow) {
    app.global::<Launcher>().set_msa_copied(true);
    let weak = app.as_weak();
    COPIED_TIMER.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(3), move || {
            if let Some(app) = weak.upgrade() {
                app.global::<Launcher>().set_msa_copied(false);
            }
        })
    });
}

pub fn copy_code(app: &AppWindow, shared: &Shared) {
    let code = shared.borrow().msa.as_ref().map(|s| s.code.clone()).unwrap_or_default();
    if code.is_empty() {
        return;
    }
    match crate::system::copy_text(&code) {
        Ok(()) => flash_copied(app),
        Err(e) => toast(app, 1, t("Could not copy", "Kopyalanamadı"), &e),
    }
}

/// Opens microsoft.com/link (with the code filled in when Microsoft sent such a link) and puts the
/// code on the clipboard so it can be pasted there.
pub fn open_link(app: &AppWindow, shared: &Shared) {
    let (code, url) = shared.borrow().msa.as_ref().map(|s| (s.code.clone(), s.open_url.clone())).unwrap_or_default();
    if url.is_empty() {
        return;
    }
    if !code.is_empty() && crate::system::copy_text(&code).is_ok() {
        flash_copied(app);
    }
    if let Err(e) = crate::system::open_url(&url) {
        toast(app, 1, t("Could not open the browser", "Tarayıcı açılamadı"), &format!("{} ({e})", tf!("Open {} yourself and enter the code.", "{} adresini kendin açıp kodu gir.", url)));
    }
}

/// "Refresh now" for a Microsoft account: renew the Minecraft token right away.
pub fn refresh_microsoft(app: &AppWindow, shared: &Shared, uuid: String) {
    let st = shared.borrow();
    let (root, settings) = (st.dirs().root.clone(), st.engine.settings.clone());
    drop(st);
    app::set_busy(app, t("Refreshing login", "Giriş yenileniyor"), t("Renewing the Microsoft sign-in", "Microsoft girişi yenileniyor"), 0.0, false);
    app::spawn(
        &app.as_weak(),
        move || {
            let client = engine::msa_client(&settings)?;
            let store = engine::secret_store(&root);
            accounts::launch_microsoft(&root, store.as_ref(), Some(&client), &uuid, vesper_core::now_unix(), true, &|_| {}).map(|a| a.username)
        },
        |app, r| {
            app::clear_busy(app);
            match r {
                Ok(name) => toast(app, 0, t("Login renewed", "Giriş yenilendi"), &tf!("{} is good for another day.", "{} bir gün daha geçerli.", name)),
                Err(e) => {
                    let m = e.user_message(i18n::is_turkish());
                    toast(app, 1, &m.title, &m.body);
                }
            }
            load_account_async(app);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_fraction_is_clamped() {
        assert_eq!(login_fraction(0), 0.0);
        assert_eq!(login_fraction(200_000), 1.0);
        assert!((login_fraction(43_200) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn link_text() {
        assert_eq!(short_link("https://www.microsoft.com/link"), "microsoft.com/link");
        assert_eq!(short_link("https://microsoft.com/devicelogin?otc=ABCD"), "microsoft.com/devicelogin");
        assert_eq!(initial_of("toprak"), "T");
        assert_eq!(initial_of(""), "?");
    }

    #[test]
    fn rows_for_a_fresh_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = vesper_core::settings::Settings::default();
        s.language = "en".into();
        let e = Engine::new(vesper_core::paths::VesperDirs::at(dir.path()), s);
        let v = read_accounts(&e);
        if vesper_auth::accounts::modrinth_app_present() {
            // The Modrinth App is on this machine: its account, as before.
            assert_eq!(v.rows.len(), 1);
            assert_eq!(v.rows[0].id, MODRINTH_ID);
            assert!(v.rows[0].active);
            assert!(v.has_account);
        } else {
            // A fresh public user: no phantom account, Play asks to sign in.
            assert!(v.rows.is_empty());
            assert!(!v.has_account);
            assert!(!v.active.can_play);
        }
    }

    #[test]
    fn modrinth_hint_is_dropped_for_people_without_it() {
        let b = "Your sign-in worked, but Mojang has not approved Vesper yet. Trying again will not help before then. Until then, use the account from the Modrinth App.";
        let out = without_modrinth_hint(b);
        assert!(!out.contains("Modrinth"));
        assert!(out.ends_with("before then."));
    }
}
