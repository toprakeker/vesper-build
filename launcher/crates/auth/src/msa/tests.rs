//! The whole chain against the local mock server: success, polling rules, every refusal the UI
//! has a message for, refresh-token rotation and per-account "sign in again".

use super::mock::MockServer;
use super::*;
use crate::accounts::{self, LaunchStep, Registry, Source};
use crate::jwt::fake_jwt;
use crate::store::{MemoryStore, SecretStore, mc_token_key, refresh_key};
use std::sync::Mutex;

const DEVICE: &str = "/consumers/oauth2/v2.0/devicecode";
const TOKEN: &str = "/consumers/oauth2/v2.0/token";
const XBL: &str = "/user/authenticate";
const XSTS: &str = "/xsts/authorize";
const LOGIN: &str = "/authentication/login_with_xbox";
const ENT: &str = "/entitlements/mcstore";
const PROFILE: &str = "/minecraft/profile";
const CLIENT: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
const UUID: &str = "069a79f444e94726a5befca90e38aaf5";
const NOW: i64 = 1_800_000_000;

fn msa(s: &MockServer) -> Msa<http::UreqTransport> {
    Msa::new(http::UreqTransport::default(), Endpoints::under(&s.base), ClientId::parse(CLIENT).unwrap())
}

fn device_ok(s: &MockServer, interval: u64, expires: u64) {
    s.on(
        DEVICE,
        200,
        serde_json::json!({
            "device_code": "DEVICE-CODE-SECRET",
            "user_code": "ABCD-EFGH",
            "verification_uri": "https://www.microsoft.com/link",
            "expires_in": expires,
            "interval": interval,
            "message": "To sign in, use a web browser..."
        })
        .to_string(),
    );
}

fn token_ok(refresh: &str) -> String {
    serde_json::json!({ "token_type": "Bearer", "scope": SCOPE, "expires_in": 3600, "access_token": "MS-ACCESS", "refresh_token": refresh }).to_string()
}

fn oauth_err(code: &str) -> String {
    serde_json::json!({ "error": code, "error_description": format!("AADSTS70016: {code}. Trace ID: x Timestamp: y") }).to_string()
}

fn xbox_ok(token: &str) -> String {
    serde_json::json!({ "IssueInstant": "2026-12-15T00:00:00Z", "Token": token, "DisplayClaims": { "xui": [{ "uhs": "1234567890" }] } }).to_string()
}

fn xerr(code: u64) -> String {
    serde_json::json!({ "Identity": "0", "XErr": code, "Message": "", "Redirect": "https://start.ui.xboxlive.com/..." }).to_string()
}

fn mc_token(exp: i64) -> String {
    fake_jwt(exp, exp - 86_400, "2535400000000001")
}

/// Xbox + Minecraft side all succeeding.
fn chain_ok(s: &MockServer, mc_exp: i64) {
    s.on(XBL, 200, xbox_ok("XBL-TOKEN"));
    s.on(XSTS, 200, xbox_ok("XSTS-TOKEN"));
    s.on(LOGIN, 200, serde_json::json!({ "username": "some-uuid", "access_token": mc_token(mc_exp), "expires_in": 86400, "token_type": "Bearer" }).to_string());
    s.on(ENT, 200, r#"{"items":[{"name":"product_minecraft","signature":"x"},{"name":"game_minecraft","signature":"y"}],"signature":"z","keyId":"1"}"#);
    s.on(
        PROFILE,
        200,
        serde_json::json!({ "id": UUID, "name": "Toprak", "skins": [{ "id": "s", "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/abc", "variant": "CLASSIC" }], "capes": [] }).to_string(),
    );
}

fn run_sign_in(s: &MockServer) -> (Result<SignedIn, MsaError>, Vec<Stage>) {
    let m = msa(s);
    let stages = Mutex::new(Vec::new());
    let dc = m.request_code().unwrap();
    let cancel = AtomicBool::new(false);
    let r = m.finish_sign_in(&dc, &cancel, &|_| {}, &|| NOW, &|st| stages.lock().unwrap().push(st));
    (r, stages.into_inner().unwrap())
}

#[test]
fn public_skin_lookup() {
    use base64::Engine;
    let s = MockServer::start();
    let tex = serde_json::json!({ "textures": { "SKIN": { "url": "http://textures.minecraft.net/texture/f00" } } }).to_string();
    let value = base64::engine::general_purpose::STANDARD.encode(tex);
    s.on(&format!("/session/minecraft/profile/{UUID}"), 200, serde_json::json!({ "id": UUID, "name": "Toprak", "properties": [{ "name": "textures", "value": value }] }).to_string());
    let t = http::UreqTransport::default();
    assert_eq!(public_skin_url(&t, &s.base, UUID).as_deref(), Some("https://textures.minecraft.net/texture/f00"));
    assert_eq!(public_skin_url(&t, &s.base, "not-a-uuid"), None);
    assert_eq!(public_skin_url(&t, &s.base, "00000000000000000000000000000000"), None, "404 -> no skin");
}

#[test]
fn client_id_rules() {
    assert!(ClientId::parse(CLIENT).is_ok());
    assert_eq!(ClientId::parse(" 0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0 ").unwrap().as_str(), CLIENT);
    assert!(matches!(ClientId::parse("00000000402b5328"), Err(MsaError::BadClient(m)) if m.contains("another launcher")));
    assert!(ClientId::parse("00000000-0000-0000-0000-0000402b5328").is_err());
    assert!(ClientId::parse("not-a-guid").is_err());
    assert!(matches!(client_id(CLIENT), Some(Ok((_, ClientIdSource::Settings)))));
    // Vesper's own app id is valid and the default when the build sets nothing.
    assert!(ClientId::parse(VESPER_CLIENT_ID).is_ok());
    if option_env!("VESPER_MSA_CLIENT_ID").is_none() {
        assert_eq!(client_id("").unwrap().unwrap().0.as_str(), VESPER_CLIENT_ID);
    }
}

#[test]
fn full_sign_in_succeeds_and_sends_the_right_requests() {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 400, oauth_err("authorization_pending"));
    s.on(TOKEN, 200, token_ok("REFRESH-1"));
    chain_ok(&s, NOW + 86_400);
    let (r, stages) = run_sign_in(&s);
    let signed = r.unwrap();
    assert_eq!(signed.session.profile, Profile { id: UUID.into(), name: "Toprak".into(), skin_url: Some("https://textures.minecraft.net/texture/abc".into()) });
    assert!(signed.session.owns_game);
    assert_eq!(signed.session.xuid.as_deref(), Some("2535400000000001"));
    assert_eq!(signed.session.expires_at, NOW + 86_400);
    assert_eq!(signed.refresh_token.expose(), "REFRESH-1");
    assert_eq!(s.hits(TOKEN), 2, "polled until the code was entered");
    assert!(stages.contains(&Stage::SigningInToXbox) && stages.contains(&Stage::CheckingOwnership));
    assert_eq!(*stages.last().unwrap(), Stage::Done);

    let dev = &s.requests(DEVICE)[0];
    assert!(dev.body.contains(&format!("client_id={CLIENT}")));
    assert!(dev.body.contains("scope=XboxLive.signin+offline_access"));
    assert!(s.requests(TOKEN)[0].body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"));
    let xbl = &s.requests(XBL)[0].body;
    assert!(xbl.contains("\"RpsTicket\":\"d=MS-ACCESS\"") && xbl.contains("\"RelyingParty\":\"http://auth.xboxlive.com\""));
    let xsts = &s.requests(XSTS)[0].body;
    assert!(xsts.contains("rp://api.minecraftservices.com/") && xsts.contains("XBL-TOKEN") && xsts.contains("RETAIL"));
    assert!(s.requests(LOGIN)[0].body.contains("XBL3.0 x=1234567890;XSTS-TOKEN"));
    let auth = s.requests(PROFILE)[0].headers.iter().find(|(k, _)| k == "authorization").map(|(_, v)| v.clone()).unwrap();
    assert!(auth.starts_with("Bearer ey"));
    assert_eq!((dev.method.as_str(), s.requests(PROFILE)[0].method.as_str()), ("POST", "GET"));
}

#[test]
fn slow_down_adds_five_seconds_to_the_interval() {
    let s = MockServer::start();
    device_ok(&s, 2, 900);
    s.on(TOKEN, 400, oauth_err("slow_down"));
    s.on(TOKEN, 400, oauth_err("authorization_pending"));
    s.on(TOKEN, 200, token_ok("R"));
    let m = msa(&s);
    let dc = m.request_code().unwrap();
    let slept = Mutex::new(Vec::new());
    let t = m.wait_for_tokens(&dc, &AtomicBool::new(false), &|d| slept.lock().unwrap().push(d.as_millis() as u64), &|_| {}).unwrap();
    assert_eq!(t.refresh_token.expose(), "R");
    // 2 s before the first poll, then 7 s (2 + 5) before each later one.
    assert_eq!(slept.lock().unwrap().iter().sum::<u64>(), 2_000 + 7_000 + 7_000);
    assert!(slept.lock().unwrap().iter().all(|&ms| ms <= 250), "sleeps in short slices so cancel is quick");
}

#[test]
fn code_expiry_from_server_and_from_the_clock() {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 400, oauth_err("expired_token"));
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::CodeExpired);

    // The server keeps saying "pending": Vesper gives up when expires_in has passed.
    let s = MockServer::start();
    device_ok(&s, 5, 12);
    s.on(TOKEN, 400, oauth_err("authorization_pending"));
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::CodeExpired);
    assert_eq!(s.hits(TOKEN), 3, "polls at 5, 10, 15 s then stops");
}

#[test]
fn declined_and_cancelled() {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 400, oauth_err("authorization_declined"));
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::Declined);

    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 400, oauth_err("authorization_pending"));
    let m = msa(&s);
    let dc = m.request_code().unwrap();
    let cancel = AtomicBool::new(false);
    let r = m.wait_for_tokens(&dc, &cancel, &|_| cancel.store(true, Ordering::Relaxed), &|_| {});
    assert_eq!(r.unwrap_err(), MsaError::Cancelled);
}

#[test]
fn a_misconfigured_app_is_reported_as_such() {
    let s = MockServer::start();
    s.on(DEVICE, 400, serde_json::json!({ "error": "invalid_client", "error_description": "AADSTS7000218: The request body must contain client_assertion. Trace ID: abc" }).to_string());
    assert_eq!(msa(&s).request_code().unwrap_err(), MsaError::BadClient("invalid_client AADSTS7000218".into()));
    let s = MockServer::start();
    s.on(DEVICE, 400, serde_json::json!({ "error": "invalid_request", "error_description": "AADSTS700016: Application with identifier 'x' was not found" }).to_string());
    assert!(matches!(msa(&s).request_code().unwrap_err(), MsaError::BadClient(c) if c.contains("AADSTS700016")));
}

#[test]
fn each_xerr_is_passed_through() {
    for code in [error::XERR_NO_XBOX_ACCOUNT, error::XERR_REGION, error::XERR_ADULT_VERIFICATION, error::XERR_ADULT_VERIFICATION_2, error::XERR_CHILD] {
        let s = MockServer::start();
        device_ok(&s, 1, 900);
        s.on(TOKEN, 200, token_ok("R"));
        s.on(XBL, 200, xbox_ok("XBL-TOKEN"));
        s.on(XSTS, 401, xerr(code));
        let (r, _) = run_sign_in(&s);
        assert_eq!(r.unwrap_err(), MsaError::XErr(code));
        assert_eq!(s.hits(LOGIN), 0);
    }
    // XErr as a string, and a 401 without one.
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok("R"));
    s.on(XBL, 200, xbox_ok("XBL-TOKEN"));
    s.on(XSTS, 401, r#"{"XErr":"2148916238"}"#);
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::XErr(error::XERR_CHILD));
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok("R"));
    s.on(XBL, 400, "");
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::Xbox(400));
}

#[test]
fn mojang_invalid_app_registration_means_not_approved() {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok("R"));
    chain_ok(&s, NOW + 86_400);
    s.reset(LOGIN);
    s.on(LOGIN, 403, r#"{"path":"/authentication/login_with_xbox","errorMessage":"Invalid app registration, see https://aka.ms/AppRegInfo for more information"}"#);
    let e = run_sign_in(&s).0.unwrap_err();
    assert_eq!(e, MsaError::AppNotApproved);
    assert!(e.user_message(false).title.contains("Waiting for Mojang"));
    assert!(e.user_message(false).body.contains("Mojang has not approved Vesper"));
    // Other 403s and 429 are not confused with it.
    s.reset(LOGIN);
    s.on(LOGIN, 429, "{}");
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::RateLimited);
}

#[test]
fn no_profile_vs_no_game() {
    // Owns the game but never picked a name.
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok("R"));
    chain_ok(&s, NOW + 86_400);
    s.reset(PROFILE);
    s.on(PROFILE, 404, r#"{"path":"/minecraft/profile","errorType":"NOT_FOUND","error":"NOT_FOUND","errorMessage":"The server has not found anything matching the request URI"}"#);
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::NoProfile);
    // No entitlement and no profile: does not own Minecraft.
    s.reset(ENT);
    s.on(ENT, 200, r#"{"items":[],"signature":"z","keyId":"1"}"#);
    assert_eq!(run_sign_in(&s).0.unwrap_err(), MsaError::NoGame);
}

// ---------------------------------------------------------------- stored accounts

fn signed_in_account(root: &std::path::Path, store: &dyn SecretStore, mc_exp: i64, refresh: &str) {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok(refresh));
    chain_ok(&s, mc_exp);
    let signed = run_sign_in(&s).0.unwrap();
    accounts::save_sign_in(root, store, &signed, NOW).unwrap();
}

#[test]
fn stored_token_is_used_while_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    signed_in_account(dir.path(), &store, NOW + 86_400, "REFRESH-1");
    let reg = Registry::load(dir.path());
    assert_eq!(reg.active.as_deref(), Some(UUID));
    assert_eq!(reg.find(UUID).unwrap().source, Source::Microsoft);
    let text = std::fs::read_to_string(Registry::path(dir.path())).unwrap();
    assert!(!text.contains("REFRESH-1") && !text.contains("eyJ"), "no secrets in accounts.json");

    let offline = MockServer::start(); // answers 404 to everything: must not be called
    let steps = Mutex::new(Vec::new());
    let acc = accounts::launch_microsoft(dir.path(), &store, Some(&msa(&offline)), UUID, NOW + 3600, false, &|st| steps.lock().unwrap().push(st)).unwrap();
    assert_eq!(acc.username, "Toprak");
    assert_eq!(acc.xuid.as_deref(), Some("2535400000000001"));
    assert_eq!(*steps.lock().unwrap(), vec![LaunchStep::UsingStoredToken]);
    assert_eq!(offline.hits(TOKEN), 0);
    // A build without a client id can still play with a fresh stored token, but not refresh.
    let none: Option<&Msa<http::UreqTransport>> = None;
    assert!(accounts::launch_microsoft(dir.path(), &store, none, UUID, NOW + 3600, false, &|_| {}).is_ok());
    assert_eq!(accounts::launch_microsoft(dir.path(), &store, none, UUID, NOW + 86_000, false, &|_| {}).unwrap_err(), MsaError::NotConfigured);
}

#[test]
fn refresh_rotates_and_stores_the_new_refresh_token() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    signed_in_account(dir.path(), &store, NOW + 300, "REFRESH-1"); // < 10 min left
    let s = MockServer::start();
    s.on(TOKEN, 200, token_ok("REFRESH-2"));
    chain_ok(&s, NOW + 86_400);
    let acc = accounts::launch_microsoft(dir.path(), &store, Some(&msa(&s)), UUID, NOW, false, &|_| {}).unwrap();
    assert_eq!(acc.expires_at, NOW + 86_400);
    let req = &s.requests(TOKEN)[0].body;
    assert!(req.contains("grant_type=refresh_token") && req.contains("refresh_token=REFRESH-1") && req.contains("scope=XboxLive.signin+offline_access"));
    assert_eq!(store.get(&refresh_key(UUID)).unwrap().unwrap().expose(), "REFRESH-2", "rotated token persisted");
    assert_eq!(store.get(&mc_token_key(UUID)).unwrap().unwrap().expose(), acc.access_token.expose());
    assert_eq!(Registry::load(dir.path()).find(UUID).unwrap().expires_at, NOW + 86_400);

    // Even when the Xbox part fails afterwards, the rotated refresh token is already saved.
    let s = MockServer::start();
    s.on(TOKEN, 200, token_ok("REFRESH-3"));
    s.on(XBL, 503, "");
    let e = accounts::launch_microsoft(dir.path(), &store, Some(&msa(&s)), UUID, NOW, true, &|_| {}).unwrap_err();
    assert_eq!(e, MsaError::Xbox(503));
    assert_eq!(store.get(&refresh_key(UUID)).unwrap().unwrap().expose(), "REFRESH-3");
}

#[test]
fn dead_refresh_token_marks_only_that_account() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    signed_in_account(dir.path(), &store, NOW + 300, "REFRESH-1");
    // A second, healthy account.
    let mut reg = Registry::load(dir.path());
    reg.upsert_microsoft(accounts::Entry { uuid: "ffff".into(), name: "Other".into(), xuid: None, skin_url: None, source: Source::Microsoft, needs_sign_in: false, expires_at: NOW + 80_000, added_at: NOW });
    reg.save(dir.path()).unwrap();
    store.set(&mc_token_key("ffff"), &mc_token(NOW + 80_000)).unwrap();

    let s = MockServer::start();
    s.on(TOKEN, 400, serde_json::json!({ "error": "invalid_grant", "error_description": "AADSTS70000: The provided value for the 'refresh_token' is not valid." }).to_string());
    let e = accounts::launch_microsoft(dir.path(), &store, Some(&msa(&s)), UUID, NOW, false, &|_| {}).unwrap_err();
    assert_eq!(e, MsaError::SignInAgain);
    assert!(e.needs_sign_in());
    let reg = Registry::load(dir.path());
    assert!(reg.find(UUID).unwrap().needs_sign_in);
    assert!(!reg.find("ffff").unwrap().needs_sign_in);
    // The other account still launches; the marked one fails fast without network.
    assert!(accounts::launch_microsoft(dir.path(), &store, Some(&msa(&s)), "ffff", NOW, false, &|_| {}).is_ok());
    let calls = s.hits(TOKEN);
    assert_eq!(accounts::launch_microsoft(dir.path(), &store, Some(&msa(&s)), UUID, NOW, false, &|_| {}).unwrap_err(), MsaError::SignInAgain);
    assert_eq!(s.hits(TOKEN), calls);
    // Signing in again clears the mark.
    signed_in_account(dir.path(), &store, NOW + 86_400, "REFRESH-9");
    assert!(!Registry::load(dir.path()).find(UUID).unwrap().needs_sign_in);
}

#[test]
fn removing_an_account_deletes_its_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    signed_in_account(dir.path(), &store, NOW + 86_400, "REFRESH-1");
    accounts::remove_account(dir.path(), &store, UUID).unwrap();
    assert!(store.get(&refresh_key(UUID)).unwrap().is_none());
    assert!(store.get(&mc_token_key(UUID)).unwrap().is_none());
    assert_eq!(Registry::load(dir.path()).active.as_deref(), Some(crate::accounts::MODRINTH_ID));
}

#[test]
fn errors_never_carry_tokens() {
    let s = MockServer::start();
    device_ok(&s, 1, 900);
    s.on(TOKEN, 200, token_ok("REFRESH-SECRET"));
    s.on(XBL, 200, xbox_ok("XBL-SECRET"));
    s.on(XSTS, 401, xerr(error::XERR_CHILD));
    let e = run_sign_in(&s).0.unwrap_err();
    let all = format!("{e:?} {e} {:?} {:?}", e.user_message(false), e.user_message(true));
    assert!(!all.contains("SECRET") && !all.contains("MS-ACCESS"));
    let m = msa(&s);
    let dc = m.request_code().unwrap();
    assert!(!format!("{dc:?}").contains("DEVICE-CODE-SECRET"));
}
