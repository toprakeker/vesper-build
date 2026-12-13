//! A Minecraft access token that cannot leak through `Debug`, `Display` or serde.

use zeroize::Zeroize;

/// Minecraft services bearer token. Wiped from memory on drop.
///
/// `Debug`/`Display` print `<redacted len=N>`. There is deliberately no `Serialize`,
/// `Clone` or `Deref`; the only way out is [`AccessToken::expose`], used when the
/// game process is spawned.
pub struct AccessToken(String);

impl AccessToken {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The raw token. Only for handing it to the game process; never log the result.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Replace every occurrence of the token in `text` (log lines, crash reports).
    pub fn redact_in(&self, text: &str) -> String {
        if self.0.len() < 8 {
            return text.to_owned();
        }
        text.replace(&self.0, "<redacted access token>")
    }
}

impl Drop for AccessToken {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AccessToken(<redacted len={}>)", self.0.len())
    }
}

impl std::fmt::Display for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<redacted len={}>", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_prints_the_value() {
        let t = AccessToken::new("eyJsecret.payload.sig".into());
        assert!(!format!("{t:?}").contains("secret"));
        assert!(!format!("{t}").contains("secret"));
        assert_eq!(format!("{t}"), "<redacted len=21>");
        assert_eq!(t.redact_in("x eyJsecret.payload.sig y"), "x <redacted access token> y");
    }
}
