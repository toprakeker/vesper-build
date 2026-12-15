//! Account access for Vesper. Two sources:
//!
//! - **Microsoft** ([`msa`], [`accounts`], [`store`]): Vesper's own device-code sign-in with its own
//!   Entra app id (docs/LOGIN-MSA.md). Refresh and Minecraft tokens live in the OS secure store,
//!   the account list (public data only) in `accounts.json`.
//! - **Modrinth App** ([`ModrinthAppSource`], [`refresh`]): the account signed in there, strictly
//!   read-only (docs/LOGIN-DECISION.md).
//!
//! Rules this crate keeps:
//! - never writes to the Modrinth database and never uses its refresh token or Xbox device key;
//! - never uses another launcher's Microsoft client id;
//! - tokens live only in [`vesper_core::secret::AccessToken`], which redacts itself.

pub mod accounts;
mod jwt;
mod modrinth;
pub mod msa;
pub mod refresh;
pub mod store;

pub use modrinth::ModrinthAppSource;
pub use vesper_core::secret::AccessToken;

use vesper_core::launch::LaunchAuth;

/// Refuse to launch with less than this much token lifetime left.
pub const MIN_LAUNCH_SECS: i64 = 10 * 60;
/// Warn on the home screen below this much lifetime.
pub const WARN_SECS: i64 = 2 * 60 * 60;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("Modrinth App database not found (looked in: {0})")]
    NotFound(String),
    #[error("could not read the Modrinth App database: {0}")]
    Sqlite(String),
    #[error("Modrinth App database layout changed ({0}); Vesper needs an update")]
    SchemaChanged(String),
    #[error("could not copy the database for reading: {0}")]
    Io(String),
}

/// Somewhere a signed-in Minecraft account can be read from.
pub trait AccountSource {
    /// Human name for UI text, e.g. "Modrinth App".
    fn name(&self) -> &'static str;
    /// The selected account, or `None` when nobody is signed in there.
    fn active_account(&self) -> Result<Option<Account>, AuthError>;
}

/// A Minecraft account ready to launch with. `Debug` is safe: the token redacts itself.
#[derive(Debug)]
pub struct Account {
    pub uuid: String,
    pub username: String,
    pub xuid: Option<String>,
    /// Unix seconds; the earlier of the source's own expiry and the token's `exp` claim.
    pub expires_at: i64,
    /// Unix seconds, from the token's `iat` claim (when it was last refreshed).
    pub issued_at: Option<i64>,
    pub access_token: AccessToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// Plenty of time left.
    Fresh { remaining_secs: i64 },
    /// Launchable, but expires within [`WARN_SECS`].
    ExpiringSoon { remaining_secs: i64 },
    /// Expired or under [`MIN_LAUNCH_SECS`]: open the Modrinth App to refresh.
    Expired,
}

impl Freshness {
    pub fn can_launch(&self) -> bool {
        !matches!(self, Freshness::Expired)
    }
}

impl Account {
    pub fn freshness(&self, now_unix: i64) -> Freshness {
        let remaining = self.expires_at - now_unix;
        if remaining < MIN_LAUNCH_SECS {
            Freshness::Expired
        } else if remaining < WARN_SECS {
            Freshness::ExpiringSoon { remaining_secs: remaining }
        } else {
            Freshness::Fresh { remaining_secs: remaining }
        }
    }

    /// Days since the token was last refreshed (Microsoft refresh tokens die after ~90 idle days).
    pub fn days_since_refresh(&self, now_unix: i64) -> Option<i64> {
        self.issued_at.map(|iat| (now_unix - iat) / 86_400)
    }

    pub fn into_launch_auth(self) -> LaunchAuth {
        LaunchAuth {
            username: self.username,
            uuid: self.uuid,
            xuid: self.xuid,
            access_token: self.access_token,
        }
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(expires_at: i64) -> Account {
        Account {
            uuid: "u".into(),
            username: "Steve".into(),
            xuid: None,
            expires_at,
            issued_at: Some(0),
            access_token: AccessToken::new("not-a-real-token-123".into()),
        }
    }

    #[test]
    fn freshness_thresholds() {
        assert_eq!(account(1000).freshness(1000), Freshness::Expired);
        assert_eq!(account(1000 + MIN_LAUNCH_SECS - 1).freshness(1000), Freshness::Expired);
        assert_eq!(
            account(1000 + MIN_LAUNCH_SECS).freshness(1000),
            Freshness::ExpiringSoon { remaining_secs: MIN_LAUNCH_SECS }
        );
        assert_eq!(account(1000 + WARN_SECS).freshness(1000), Freshness::Fresh { remaining_secs: WARN_SECS });
        assert!(!Freshness::Expired.can_launch());
    }

    #[test]
    fn debug_hides_token() {
        let a = account(5);
        assert!(!format!("{a:?}").contains("not-a-real-token"));
        assert_eq!(a.days_since_refresh(86_400 * 3), Some(3));
    }
}
