//! Reads the public claims of a Minecraft access token (a JWT). No signature check: Vesper only
//! needs `exp`/`iat`/`xuid` for scheduling and launch args; Mojang validates the token itself.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Claims {
    pub exp: Option<i64>,
    pub iat: Option<i64>,
    pub xuid: Option<String>,
}

pub fn claims(token: &str) -> Option<Claims> {
    let mut parts = token.split('.');
    let (_header, payload, _sig) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(Claims {
        exp: v.get("exp").and_then(|x| x.as_i64()),
        iat: v.get("iat").and_then(|x| x.as_i64()),
        xuid: v.get("xuid").and_then(|x| match x {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }),
    })
}

#[cfg(test)]
pub(crate) fn fake_jwt(exp: i64, iat: i64, xuid: &str) -> String {
    let payload = serde_json::json!({ "exp": exp, "iat": iat, "xuid": xuid, "sub": "fake" });
    format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#),
        URL_SAFE_NO_PAD.encode(payload.to_string()),
        "fakesig"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claims() {
        let c = claims(&fake_jwt(200, 100, "2535")).unwrap();
        assert_eq!(c, Claims { exp: Some(200), iat: Some(100), xuid: Some("2535".into()) });
    }

    #[test]
    fn rejects_non_jwt() {
        assert!(claims("opaque-token").is_none());
        assert!(claims("a.b").is_none());
        assert!(claims("a.!!!.c").is_none());
        assert!(claims("a.b.c.d").is_none());
    }
}
