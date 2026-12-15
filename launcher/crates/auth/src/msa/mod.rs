//! Vesper's own Microsoft sign-in (docs/LOGIN-MSA.md): OAuth 2.0 device-code flow against the
//! `consumers` tenant with Vesper's own Entra app (public client, no secret), then Xbox Live user
//! token -> XSTS token for `rp://api.minecraftservices.com/` -> Minecraft services token ->
//! entitlements + profile.
//!
//! Rules: the client id is Vesper's own (build-time `VESPER_MSA_CLIENT_ID` or the `msa_client_id`
//! setting); another launcher's id is refused. Tokens only travel inside [`AccessToken`] and never
//! reach logs or error texts.

pub mod error;
pub mod http;

pub use error::{MsaError, UserMessage};
use http::{Reply, Transport};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use vesper_core::secret::AccessToken;

/// Delegated scopes: Xbox Live sign-in + a refresh token.
pub const SCOPE: &str = "XboxLive.signin offline_access";
/// Personal Microsoft accounts only (Minecraft accounts are consumer accounts).
pub const TENANT: &str = "consumers";
/// Where Microsoft tells people to enter the code.
pub const LINK_URL: &str = "https://www.microsoft.com/link";

/// Vesper's own Entra app "Vesper Launcher" (personal Microsoft accounts only, public client flows
/// on, no secret). A client id is public, so it is the default; `VESPER_MSA_CLIENT_ID` at build time
/// replaces it (an empty value builds without Microsoft sign-in), `msa_client_id` in settings.json
/// overrides both.
pub const VESPER_CLIENT_ID: &str = "8f08be95-9c09-45ca-81df-3ae59eb16281";

const BUILD_CLIENT_ID: Option<&str> = match option_env!("VESPER_MSA_CLIENT_ID") {
    Some(v) => Some(v),
    None => Some(VESPER_CLIENT_ID),
};

/// Microsoft's own Minecraft client ids (the official launcher, Minecraft for consoles). Vesper
/// must never sign in as another app: that is impersonation (docs/LOGIN-DECISION.md).
const FOREIGN_CLIENT_IDS: &[&str] = &["00000000402b5328", "00000000441cc96b"];

/// A validated Entra application (client) id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientId(String);

impl ClientId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Checks shape (a GUID, as Entra issues them) and refuses foreign ids.
    pub fn parse(s: &str) -> Result<ClientId, MsaError> {
        let id = s.trim().to_ascii_lowercase();
        if FOREIGN_CLIENT_IDS.iter().any(|f| id.replace('-', "").ends_with(f)) {
            return Err(MsaError::BadClient("another launcher's client id is not allowed".into()));
        }
        let groups: Vec<&str> = id.split('-').collect();
        let lens = [8, 4, 4, 4, 12];
        let ok = groups.len() == 5 && groups.iter().zip(lens).all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()));
        if !ok {
            return Err(MsaError::BadClient("the client id is not a GUID".into()));
        }
        Ok(ClientId(id))
    }
}

/// Where the client id came from, for the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientIdSource {
    Settings,
    Build,
}

/// The client id to use: the settings override if set, else the build's. `None` = not configured.
pub fn client_id(settings_override: &str) -> Option<Result<(ClientId, ClientIdSource), MsaError>> {
    if !settings_override.trim().is_empty() {
        return Some(ClientId::parse(settings_override).map(|c| (c, ClientIdSource::Settings)));
    }
    BUILD_CLIENT_ID.filter(|s| !s.trim().is_empty()).map(|s| ClientId::parse(s).map(|c| (c, ClientIdSource::Build)))
}

/// Endpoint URLs (swappable for the mock server in tests).
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub device_code: String,
    pub token: String,
    pub xbl: String,
    pub xsts: String,
    pub mc_login: String,
    pub entitlements: String,
    pub profile: String,
}

impl Endpoints {
    pub fn live() -> Self {
        Self {
            device_code: format!("https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/devicecode"),
            token: format!("https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/token"),
            xbl: "https://user.auth.xboxlive.com/user/authenticate".into(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".into(),
            mc_login: "https://api.minecraftservices.com/authentication/login_with_xbox".into(),
            entitlements: "https://api.minecraftservices.com/entitlements/mcstore".into(),
            profile: "https://api.minecraftservices.com/minecraft/profile".into(),
        }
    }

    /// Same paths under one base URL (`http://127.0.0.1:port`).
    pub fn under(base: &str) -> Self {
        let b = base.trim_end_matches('/');
        Self {
            device_code: format!("{b}/{TENANT}/oauth2/v2.0/devicecode"),
            token: format!("{b}/{TENANT}/oauth2/v2.0/token"),
            xbl: format!("{b}/user/authenticate"),
            xsts: format!("{b}/xsts/authorize"),
            mc_login: format!("{b}/authentication/login_with_xbox"),
            entitlements: format!("{b}/entitlements/mcstore"),
            profile: format!("{b}/minecraft/profile"),
        }
    }
}

/// What the device-code request returned. `device_code` stays secret (it can be exchanged for
/// tokens); the user code and URL are shown.
#[derive(Debug)]
pub struct DeviceCode {
    pub device_code: AccessToken,
    pub user_code: String,
    pub verification_uri: String,
    /// Some servers return a link with the code filled in.
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
}

impl DeviceCode {
    /// The page to open: the prefilled link when Microsoft sent one.
    pub fn open_url(&self) -> &str {
        self.verification_uri_complete.as_deref().unwrap_or(&self.verification_uri)
    }
}

/// Microsoft OAuth tokens.
#[derive(Debug)]
pub struct MsTokens {
    pub access_token: AccessToken,
    pub refresh_token: AccessToken,
    pub expires_in: u64,
}

/// A Minecraft profile (public data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// 32 hex digits, no dashes (as Mojang returns it).
    pub id: String,
    pub name: String,
    pub skin_url: Option<String>,
}

/// Result of the Xbox -> Minecraft part of the chain.
#[derive(Debug)]
pub struct McSession {
    pub access_token: AccessToken,
    /// Unix seconds.
    pub expires_at: i64,
    pub profile: Profile,
    pub xuid: Option<String>,
    pub owns_game: bool,
}

/// A finished sign-in: the Minecraft session plus the refresh token to keep.
#[derive(Debug)]
pub struct SignedIn {
    pub session: McSession,
    pub refresh_token: AccessToken,
}

/// Progress of a sign-in, for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    RequestingCode,
    /// Waiting for the user to enter the code; seconds until it expires.
    WaitingForUser { expires_in_secs: u64 },
    SigningInToXbox,
    CheckingOwnership,
    Done,
}

enum Poll {
    Done(MsTokens),
    Pending,
    SlowDown,
}

/// The sign-in client.
pub struct Msa<T: Transport> {
    pub http: T,
    pub endpoints: Endpoints,
    pub client_id: ClientId,
}

fn net(e: http::NetError) -> MsaError {
    MsaError::Network(e.0)
}

/// `AADSTS70016`-style code from an error description (no trace ids or timestamps).
fn aadsts(desc: &str) -> Option<String> {
    let i = desc.find("AADSTS")?;
    let code: String = desc[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    Some(code)
}

/// Maps an OAuth error body from the devicecode/token endpoints.
fn oauth_error(r: &Reply, refreshing: bool) -> MsaError {
    let v = r.json();
    let code = v.get("error").and_then(|x| x.as_str()).unwrap_or("").to_owned();
    let desc = v.get("error_description").and_then(|x| x.as_str()).unwrap_or("");
    match code.as_str() {
        "expired_token" | "code_expired" => MsaError::CodeExpired,
        "authorization_declined" | "access_denied" => MsaError::Declined,
        "invalid_grant" if refreshing => MsaError::SignInAgain,
        "invalid_client" | "unauthorized_client" | "invalid_scope" => {
            MsaError::BadClient(aadsts(desc).map(|a| format!("{code} {a}")).unwrap_or(code))
        }
        // AADSTS700016 (unknown app), AADSTS7000218 (not a public client) come as invalid_request.
        "invalid_request" if aadsts(desc).is_some_and(|a| a.starts_with("AADSTS7000") || a.starts_with("AADSTS50020") || a == "AADSTS70002") => {
            MsaError::BadClient(format!("{code} {}", aadsts(desc).unwrap_or_default()))
        }
        "" => MsaError::Microsoft { status: r.status, code: "no error code".into() },
        _ => MsaError::Microsoft { status: r.status, code: aadsts(desc).map(|a| format!("{code} {a}")).unwrap_or(code) },
    }
}

fn str_field(v: &serde_json::Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_owned)
}

fn xerr_of(r: &Reply) -> Option<u64> {
    let v = r.json();
    v.get("XErr").and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
}

/// Mojang's answer for a Microsoft app that is not on its allow list.
fn is_invalid_app(r: &Reply) -> bool {
    r.status == 403 && r.body.to_ascii_lowercase().contains("invalid app registration")
}

fn mc_error(r: &Reply) -> MsaError {
    if is_invalid_app(r) {
        MsaError::AppNotApproved
    } else if r.status == 429 {
        MsaError::RateLimited
    } else {
        MsaError::Minecraft { status: r.status }
    }
}

impl<T: Transport> Msa<T> {
    pub fn new(http: T, endpoints: Endpoints, client_id: ClientId) -> Self {
        Self { http, endpoints, client_id }
    }

    /// Step 1: ask Microsoft for a device code.
    pub fn request_code(&self) -> Result<DeviceCode, MsaError> {
        let r = self.http.post_form(&self.endpoints.device_code, &[("client_id", self.client_id.as_str()), ("scope", SCOPE)]).map_err(net)?;
        if !r.ok() {
            return Err(oauth_error(&r, false));
        }
        let v = r.json();
        let device_code = str_field(&v, "device_code").ok_or(MsaError::BadReply("devicecode"))?;
        let user_code = str_field(&v, "user_code").ok_or(MsaError::BadReply("devicecode"))?;
        let verification_uri = str_field(&v, "verification_uri").or_else(|| str_field(&v, "verification_url")).unwrap_or_else(|| LINK_URL.into());
        Ok(DeviceCode {
            device_code: AccessToken::new(device_code),
            user_code,
            verification_uri,
            verification_uri_complete: str_field(&v, "verification_uri_complete"),
            expires_in: v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(900),
            interval: v.get("interval").and_then(|x| x.as_u64()).unwrap_or(5).max(1),
        })
    }

    fn poll_once(&self, dc: &DeviceCode) -> Result<Poll, MsaError> {
        let r = self
            .http
            .post_form(
                &self.endpoints.token,
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", self.client_id.as_str()),
                    ("device_code", dc.device_code.expose()),
                ],
            )
            .map_err(net)?;
        if r.ok() {
            return ms_tokens(&r).map(Poll::Done);
        }
        let code = str_field(&r.json(), "error").unwrap_or_default();
        match code.as_str() {
            "authorization_pending" => Ok(Poll::Pending),
            "slow_down" => Ok(Poll::SlowDown),
            _ => Err(oauth_error(&r, false)),
        }
    }

    /// Step 2: poll the token endpoint until the user has entered the code. Honours `interval`
    /// (+5 s on every `slow_down`), the code's lifetime and `cancel`. `sleep` is injected so tests
    /// run instantly; it is called in slices of at most 250 ms.
    pub fn wait_for_tokens(&self, dc: &DeviceCode, cancel: &AtomicBool, sleep: &dyn Fn(Duration), on: &dyn Fn(Stage)) -> Result<MsTokens, MsaError> {
        let mut interval = dc.interval;
        let mut waited_ms: u64 = 0;
        let limit_ms = dc.expires_in * 1000;
        loop {
            let mut slept = 0;
            while slept < interval * 1000 {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MsaError::Cancelled);
                }
                let step = (interval * 1000 - slept).min(250);
                sleep(Duration::from_millis(step));
                slept += step;
            }
            waited_ms += slept;
            if cancel.load(Ordering::Relaxed) {
                return Err(MsaError::Cancelled);
            }
            match self.poll_once(dc)? {
                Poll::Done(t) => return Ok(t),
                Poll::Pending => {}
                Poll::SlowDown => interval += 5,
            }
            if waited_ms >= limit_ms {
                return Err(MsaError::CodeExpired);
            }
            on(Stage::WaitingForUser { expires_in_secs: (limit_ms - waited_ms) / 1000 });
        }
    }

    /// Exchanges a refresh token. Microsoft rotates it: the caller must store the new one at once.
    pub fn refresh(&self, refresh_token: &AccessToken) -> Result<MsTokens, MsaError> {
        let r = self
            .http
            .post_form(
                &self.endpoints.token,
                &[
                    ("grant_type", "refresh_token"),
                    ("client_id", self.client_id.as_str()),
                    ("refresh_token", refresh_token.expose()),
                    ("scope", SCOPE),
                ],
            )
            .map_err(net)?;
        if !r.ok() {
            return Err(oauth_error(&r, true));
        }
        let mut t = ms_tokens(&r)?;
        // Microsoft may skip a new refresh token; then the old one stays valid.
        if t.refresh_token.is_empty() {
            t.refresh_token = AccessToken::new(refresh_token.expose().to_owned());
        }
        Ok(t)
    }

    /// Xbox Live user token + user hash.
    fn xbox_user(&self, ms_access: &AccessToken) -> Result<(AccessToken, String), MsaError> {
        let body = serde_json::json!({
            "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={}", ms_access.expose()) },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        });
        let r = self.http.post_json(&self.endpoints.xbl, &body, &[("x-xbl-contract-version", "1")]).map_err(net)?;
        if !r.ok() {
            return Err(xerr_of(&r).map(MsaError::XErr).unwrap_or(MsaError::Xbox(r.status)));
        }
        xbox_token(&r.json(), "xbl")
    }

    /// XSTS token for Minecraft services.
    fn xsts(&self, xbl: &AccessToken) -> Result<(AccessToken, String), MsaError> {
        let body = serde_json::json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl.expose()] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        });
        let r = self.http.post_json(&self.endpoints.xsts, &body, &[("x-xbl-contract-version", "1")]).map_err(net)?;
        if !r.ok() {
            return Err(xerr_of(&r).map(MsaError::XErr).unwrap_or(MsaError::Xbox(r.status)));
        }
        xbox_token(&r.json(), "xsts")
    }

    fn minecraft_login(&self, uhs: &str, xsts: &AccessToken, now: i64) -> Result<(AccessToken, i64), MsaError> {
        let body = serde_json::json!({ "identityToken": format!("XBL3.0 x={uhs};{}", xsts.expose()) });
        let r = self.http.post_json(&self.endpoints.mc_login, &body, &[]).map_err(net)?;
        if !r.ok() {
            return Err(mc_error(&r));
        }
        let v = r.json();
        let token = str_field(&v, "access_token").ok_or(MsaError::BadReply("login_with_xbox"))?;
        let expires_in = v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(86_400);
        let token = AccessToken::new(token);
        let exp = crate::jwt::claims(token.expose()).and_then(|c| c.exp).map(|e| e.min(now + expires_in)).unwrap_or(now + expires_in);
        Ok((token, exp))
    }

    fn owns_game(&self, mc: &AccessToken) -> Result<bool, MsaError> {
        let r = self.http.get(&self.endpoints.entitlements, Some(mc.expose())).map_err(net)?;
        if !r.ok() {
            return Err(mc_error(&r));
        }
        let v = r.json();
        let items = v.get("items").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        Ok(items.iter().filter_map(|i| i.get("name").and_then(|n| n.as_str())).any(|n| n == "product_minecraft" || n == "game_minecraft"))
    }

    fn profile(&self, mc: &AccessToken, owns: bool) -> Result<Profile, MsaError> {
        let r = self.http.get(&self.endpoints.profile, Some(mc.expose())).map_err(net)?;
        if r.status == 404 {
            return Err(if owns { MsaError::NoProfile } else { MsaError::NoGame });
        }
        if !r.ok() {
            return Err(mc_error(&r));
        }
        let v = r.json();
        let id = str_field(&v, "id").ok_or(MsaError::BadReply("profile"))?;
        let name = str_field(&v, "name").ok_or(MsaError::BadReply("profile"))?;
        let skin_url = v
            .get("skins")
            .and_then(|s| s.as_array())
            .and_then(|a| a.iter().find(|s| s.get("state").and_then(|x| x.as_str()) == Some("ACTIVE")).or_else(|| a.first()))
            .and_then(|s| str_field(s, "url"))
            .map(|u| u.replacen("http://", "https://", 1));
        Ok(Profile { id: id.replace('-', ""), name, skin_url })
    }

    /// Step 3: Microsoft access token -> Xbox -> XSTS -> Minecraft token -> ownership + profile.
    pub fn minecraft_session(&self, ms_access: &AccessToken, now: i64, on: &dyn Fn(Stage)) -> Result<McSession, MsaError> {
        on(Stage::SigningInToXbox);
        let (xbl, _) = self.xbox_user(ms_access)?;
        let (xsts, uhs) = self.xsts(&xbl)?;
        let (mc, expires_at) = self.minecraft_login(&uhs, &xsts, now)?;
        on(Stage::CheckingOwnership);
        let owns = self.owns_game(&mc)?;
        let profile = self.profile(&mc, owns)?;
        let xuid = crate::jwt::claims(mc.expose()).and_then(|c| c.xuid);
        Ok(McSession { access_token: mc, expires_at, profile, xuid, owns_game: owns })
    }

    /// Steps 2 + 3 for a code the UI already shows.
    pub fn finish_sign_in(&self, dc: &DeviceCode, cancel: &AtomicBool, sleep: &dyn Fn(Duration), now: &dyn Fn() -> i64, on: &dyn Fn(Stage)) -> Result<SignedIn, MsaError> {
        on(Stage::WaitingForUser { expires_in_secs: dc.expires_in });
        let ms = self.wait_for_tokens(dc, cancel, sleep, on)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(MsaError::Cancelled);
        }
        let session = self.minecraft_session(&ms.access_token, now(), on)?;
        on(Stage::Done);
        Ok(SignedIn { session, refresh_token: ms.refresh_token })
    }
}

fn ms_tokens(r: &Reply) -> Result<MsTokens, MsaError> {
    let v = r.json();
    let access = str_field(&v, "access_token").ok_or(MsaError::BadReply("token"))?;
    Ok(MsTokens {
        access_token: AccessToken::new(access),
        refresh_token: AccessToken::new(str_field(&v, "refresh_token").unwrap_or_default()),
        expires_in: v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(3600),
    })
}

fn xbox_token(v: &serde_json::Value, who: &'static str) -> Result<(AccessToken, String), MsaError> {
    let token = str_field(v, "Token").ok_or(MsaError::BadReply(who))?;
    let uhs = v
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(|x| x.as_str())
        .map(str::to_owned)
        .ok_or(MsaError::BadReply(who))?;
    Ok((AccessToken::new(token), uhs))
}

/// Mojang's public profile service (no sign-in needed).
pub const SESSION_SERVER: &str = "https://sessionserver.mojang.com";

/// The skin URL of any profile, from the public session server (for heads of accounts whose skin
/// Vesper has not seen yet, e.g. the Modrinth App account).
pub fn public_skin_url(http: &dyn Transport, base: &str, uuid: &str) -> Option<String> {
    use base64::Engine;
    let id = uuid.replace('-', "");
    if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = http.get(&format!("{}/session/minecraft/profile/{id}", base.trim_end_matches('/')), None).ok()?;
    if !r.ok() {
        return None;
    }
    let v = r.json();
    let props = v.get("properties")?.as_array()?;
    let value = props.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some("textures"))?.get("value")?.as_str()?;
    let decoded = base64::engine::general_purpose::STANDARD.decode(value).ok()?;
    let tex: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    tex.pointer("/textures/SKIN/url").and_then(|u| u.as_str()).map(|u| u.replacen("http://", "https://", 1))
}

/// Real sleep for production use.
pub fn real_sleep(d: Duration) {
    std::thread::sleep(d);
}

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
