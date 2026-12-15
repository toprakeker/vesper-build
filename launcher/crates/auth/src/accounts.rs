//! The account list (`accounts.json` in the Vesper folder): which accounts exist, which one plays,
//! and their public data. Secrets are not in here; Microsoft accounts keep theirs in the
//! [`SecretStore`](crate::store::SecretStore).
//!
//! Microsoft accounts: [`launch_microsoft`] hands out a token with at least 10 minutes left,
//! refreshing silently (MSA refresh -> Xbox -> XSTS -> Minecraft) when needed. Microsoft rotates
//! refresh tokens, so the new one is stored before anything else happens. A dead refresh token
//! marks only that account "sign in again".

use crate::msa::http::Transport;
use crate::msa::{Msa, MsaError, SignedIn};
use crate::store::{SecretStore, mc_token_key, refresh_key};
use crate::{Account, MIN_LAUNCH_SECS};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vesper_core::secret::AccessToken;

pub const FILE: &str = "accounts.json";
/// Id of the (single) "account from the Modrinth App" entry.
pub const MODRINTH_ID: &str = "modrinth";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Microsoft,
    Modrinth,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Minecraft profile id (32 hex). For the Modrinth entry: the last one seen there (may be empty).
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub xuid: Option<String>,
    #[serde(default)]
    pub skin_url: Option<String>,
    pub source: Source,
    /// The refresh token died: the user has to sign in again.
    #[serde(default)]
    pub needs_sign_in: bool,
    /// Unix seconds the stored Minecraft token runs out (Microsoft accounts).
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub added_at: i64,
}

impl Entry {
    /// Stable id for selection: the profile uuid, or `modrinth`.
    pub fn id(&self) -> String {
        match self.source {
            Source::Microsoft => self.uuid.clone(),
            Source::Modrinth => MODRINTH_ID.into(),
        }
    }

    pub fn modrinth() -> Self {
        Entry { uuid: String::new(), name: String::new(), xuid: None, skin_url: None, source: Source::Modrinth, needs_sign_in: false, expires_at: 0, added_at: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    /// Id of the account Play uses (see [`Entry::id`]).
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub accounts: Vec<Entry>,
}

impl Default for Registry {
    /// Before any sign-in: the Modrinth App account, as Vesper always did.
    fn default() -> Self {
        Registry { active: Some(MODRINTH_ID.into()), accounts: vec![Entry::modrinth()] }
    }
}

/// Is the Modrinth App (its data or its program) on this computer? Unit tests keep the old default.
pub fn modrinth_app_present() -> bool {
    if cfg!(test) {
        return true;
    }
    crate::ModrinthAppSource::discover().is_ok() || crate::refresh::ModrinthApp::discover().is_some()
}

pub fn normalise_uuid(u: &str) -> String {
    u.replace('-', "").to_ascii_lowercase()
}

impl Registry {
    pub fn path(root: &Path) -> PathBuf {
        root.join(FILE)
    }

    /// The saved list. Without a saved list: the Modrinth App account when the Modrinth App is on this
    /// computer (what Vesper always did), otherwise no account at all (a fresh user).
    pub fn load(root: &Path) -> Registry {
        Self::load_with(root, modrinth_app_present())
    }

    pub fn load_with(root: &Path, modrinth_app: bool) -> Registry {
        match std::fs::read(Self::path(root)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|_| Self::fresh(modrinth_app)),
            Err(_) => Self::fresh(modrinth_app),
        }
    }

    fn fresh(modrinth_app: bool) -> Registry {
        if modrinth_app { Registry::default() } else { Registry { active: None, accounts: Vec::new() } }
    }

    /// Atomic: temp file + rename.
    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        let tmp = root.join("accounts.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, Self::path(root))
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.accounts.iter().find(|e| e.id() == id)
    }

    fn find_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.accounts.iter_mut().find(|e| e.id() == id)
    }

    pub fn active_entry(&self) -> Option<&Entry> {
        self.active.as_deref().and_then(|id| self.find(id))
    }

    pub fn set_active(&mut self, id: &str) -> bool {
        if self.find(id).is_some() {
            self.active = Some(id.to_owned());
            true
        } else {
            false
        }
    }

    /// Adds (or brings back) the Modrinth App entry and makes it active.
    pub fn use_modrinth(&mut self) {
        if self.find(MODRINTH_ID).is_none() {
            self.accounts.push(Entry::modrinth());
        }
        self.active = Some(MODRINTH_ID.into());
    }

    /// Inserts or updates a Microsoft account (by uuid) and makes it active.
    pub fn upsert_microsoft(&mut self, mut e: Entry) {
        e.uuid = normalise_uuid(&e.uuid);
        let id = e.id();
        match self.find_mut(&id) {
            Some(old) => {
                e.added_at = old.added_at;
                *old = e;
            }
            None => self.accounts.push(e),
        }
        self.active = Some(id);
    }

    /// Removes an entry; the next account becomes active if it was. Returns the removed entry.
    pub fn remove(&mut self, id: &str) -> Option<Entry> {
        let i = self.accounts.iter().position(|e| e.id() == id)?;
        let e = self.accounts.remove(i);
        if self.active.as_deref() == Some(id) {
            self.active = self.accounts.iter().find(|e| !e.needs_sign_in).or(self.accounts.first()).map(|e| e.id());
        }
        Some(e)
    }
}

/// Stores a finished sign-in: secrets into the store, the entry into the registry (active).
pub fn save_sign_in(root: &Path, store: &dyn SecretStore, s: &SignedIn, now: i64) -> Result<Entry, MsaError> {
    let p = &s.session.profile;
    let uuid = normalise_uuid(&p.id);
    store.set(&refresh_key(&uuid), s.refresh_token.expose()).map_err(|e| MsaError::Store(e.0))?;
    store.set(&mc_token_key(&uuid), s.session.access_token.expose()).map_err(|e| MsaError::Store(e.0))?;
    let entry = Entry {
        uuid: uuid.clone(),
        name: p.name.clone(),
        xuid: s.session.xuid.clone(),
        skin_url: p.skin_url.clone(),
        source: Source::Microsoft,
        needs_sign_in: false,
        expires_at: s.session.expires_at,
        added_at: now,
    };
    let mut reg = Registry::load(root);
    reg.upsert_microsoft(entry.clone());
    reg.save(root).map_err(|e| MsaError::Store(e.to_string()))?;
    Ok(entry)
}

/// Removes an account and, for Microsoft accounts, its secrets.
pub fn remove_account(root: &Path, store: &dyn SecretStore, id: &str) -> Result<(), MsaError> {
    let mut reg = Registry::load(root);
    if let Some(e) = reg.remove(id) {
        if e.source == Source::Microsoft {
            let _ = store.delete(&refresh_key(&e.uuid));
            let _ = store.delete(&mc_token_key(&e.uuid));
        }
    }
    reg.save(root).map_err(|e| MsaError::Store(e.to_string()))
}

fn mark(root: &Path, uuid: &str, f: impl FnOnce(&mut Entry)) {
    let mut reg = Registry::load(root);
    if let Some(e) = reg.find_mut(uuid) {
        f(e);
        let _ = reg.save(root);
    }
}

/// What happened while getting a launch token (for logs / the task card).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchStep {
    UsingStoredToken,
    RefreshingMicrosoft,
    SigningInToXbox,
}

/// A Minecraft token for the Microsoft account `uuid` with at least 10 minutes left. Refreshes
/// (and stores the rotated refresh token first) when the stored one is short or `force`. `msa` is
/// `None` when this build has no client id: a stored token still works, a refresh cannot.
pub fn launch_microsoft<T: Transport>(
    root: &Path,
    store: &dyn SecretStore,
    msa: Option<&Msa<T>>,
    uuid: &str,
    now: i64,
    force: bool,
    on: &dyn Fn(LaunchStep),
) -> Result<Account, MsaError> {
    let uuid = normalise_uuid(uuid);
    let reg = Registry::load(root);
    let entry = reg.find(&uuid).cloned().ok_or(MsaError::SignInAgain)?;
    if entry.needs_sign_in {
        return Err(MsaError::SignInAgain);
    }
    if !force {
        if let Some(tok) = store.get(&mc_token_key(&uuid)).map_err(|e| MsaError::Store(e.0))? {
            let claims = crate::jwt::claims(tok.expose());
            let exp = claims.as_ref().and_then(|c| c.exp).unwrap_or(entry.expires_at);
            if exp - now >= MIN_LAUNCH_SECS {
                on(LaunchStep::UsingStoredToken);
                return Ok(Account {
                    uuid: entry.uuid.clone(),
                    username: entry.name.clone(),
                    xuid: entry.xuid.clone().or_else(|| claims.as_ref().and_then(|c| c.xuid.clone())),
                    expires_at: exp,
                    issued_at: claims.and_then(|c| c.iat),
                    access_token: tok,
                });
            }
        }
    }
    // Without a configured client id there is nothing to refresh with.
    let msa = msa.ok_or(MsaError::NotConfigured)?;
    on(LaunchStep::RefreshingMicrosoft);
    let refresh = store.get(&refresh_key(&uuid)).map_err(|e| MsaError::Store(e.0))?;
    let Some(refresh) = refresh.filter(|r| !r.is_empty()) else {
        mark(root, &uuid, |e| e.needs_sign_in = true);
        return Err(MsaError::SignInAgain);
    };
    let ms = match msa.refresh(&refresh) {
        Ok(t) => t,
        Err(MsaError::SignInAgain) => {
            mark(root, &uuid, |e| e.needs_sign_in = true);
            return Err(MsaError::SignInAgain);
        }
        Err(e) => return Err(e),
    };
    // Rotation: the old refresh token may already be invalid. Keep the new one before going on.
    store.set(&refresh_key(&uuid), ms.refresh_token.expose()).map_err(|e| MsaError::Store(e.0))?;
    on(LaunchStep::SigningInToXbox);
    let session = msa.minecraft_session(&ms.access_token, now, &|_| {})?;
    if normalise_uuid(&session.profile.id) != uuid {
        // The refresh token belongs to another profile (should not happen): never mix them up.
        return Err(MsaError::BadReply("profile id changed"));
    }
    store.set(&mc_token_key(&uuid), session.access_token.expose()).map_err(|e| MsaError::Store(e.0))?;
    let (name, skin, xuid, exp) = (session.profile.name.clone(), session.profile.skin_url.clone(), session.xuid.clone(), session.expires_at);
    mark(root, &uuid, |e| {
        e.name = name.clone();
        e.skin_url = skin.or(e.skin_url.take());
        e.xuid = xuid.clone().or(e.xuid.take());
        e.expires_at = exp;
        e.needs_sign_in = false;
    });
    let iat = crate::jwt::claims(session.access_token.expose()).and_then(|c| c.iat);
    Ok(Account { uuid, username: name, xuid, expires_at: exp, issued_at: iat, access_token: session.access_token })
}

/// The stored Minecraft token's remaining life, without network (for the account page).
pub fn stored_expiry(store: &dyn SecretStore, entry: &Entry) -> Option<i64> {
    let tok = store.get(&mc_token_key(&entry.uuid)).ok().flatten()?;
    Some(crate::jwt::claims(tok.expose()).and_then(|c| c.exp).unwrap_or(entry.expires_at))
}

/// True when a refresh token is stored for the account.
pub fn has_refresh_token(store: &dyn SecretStore, uuid: &str) -> bool {
    store.get(&refresh_key(&normalise_uuid(uuid))).ok().flatten().is_some_and(|t: AccessToken| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(uuid: &str, name: &str) -> Entry {
        Entry { uuid: uuid.into(), name: name.into(), xuid: None, skin_url: None, source: Source::Microsoft, needs_sign_in: false, expires_at: 0, added_at: 1 }
    }

    #[test]
    fn default_is_the_modrinth_account() {
        let dir = tempfile::tempdir().unwrap();
        let r = Registry::load(dir.path());
        assert_eq!(r.active.as_deref(), Some(MODRINTH_ID));
        assert_eq!(r.active_entry().unwrap().source, Source::Modrinth);
    }

    #[test]
    fn fresh_user_without_the_modrinth_app_has_no_account() {
        let dir = tempfile::tempdir().unwrap();
        let r = Registry::load_with(dir.path(), false);
        assert!(r.active.is_none());
        assert!(r.accounts.is_empty());
        assert!(r.active_entry().is_none());
        assert_eq!(Registry::load_with(dir.path(), true).active.as_deref(), Some(MODRINTH_ID));
    }

    #[test]
    fn add_switch_remove() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Registry::default();
        r.upsert_microsoft(ms("AAAA-bbbb", "Steve"));
        assert_eq!(r.active.as_deref(), Some("aaaabbbb"));
        r.upsert_microsoft(ms("cccc", "Alex"));
        assert_eq!(r.accounts.len(), 3);
        assert!(r.set_active("aaaabbbb"));
        assert!(!r.set_active("nope"));
        // Re-adding keeps the first added_at and does not duplicate.
        let mut again = ms("aaaabbbb", "Steve2");
        again.added_at = 99;
        r.upsert_microsoft(again);
        assert_eq!(r.accounts.len(), 3);
        assert_eq!(r.find("aaaabbbb").unwrap().added_at, 1);
        r.save(dir.path()).unwrap();
        assert_eq!(Registry::load(dir.path()), r);
        r.remove("aaaabbbb");
        assert_eq!(r.active.as_deref(), Some(MODRINTH_ID), "first remaining account becomes active");
        r.remove(MODRINTH_ID);
        assert_eq!(r.active.as_deref(), Some("cccc"));
        r.use_modrinth();
        assert_eq!(r.active.as_deref(), Some(MODRINTH_ID));
        // The file never holds secrets.
        let text = std::fs::read_to_string(Registry::path(dir.path())).unwrap();
        assert!(!text.contains("token"));
    }
}
