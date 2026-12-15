//! The small HTTP surface the Microsoft sign-in needs. Unlike `vesper_core::http`, error statuses are
//! returned with their body (Microsoft, Xbox and Mojang put the reason there), and nothing retries
//! on its own: the flow decides.

use std::time::Duration;

/// One HTTP answer. `body` is kept as text; every endpoint here speaks JSON.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

// Bodies can carry tokens: never print them.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Reply({}, <{} bytes>)", self.status, self.body.len())
    }
}

/// Transport failure (no answer at all).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetError(pub String);

pub trait Transport: Send + Sync {
    /// `application/x-www-form-urlencoded` POST.
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Reply, NetError>;
    /// JSON POST with extra headers.
    fn post_json(&self, url: &str, body: &serde_json::Value, headers: &[(&str, &str)]) -> Result<Reply, NetError>;
    /// GET with an optional bearer token.
    fn get(&self, url: &str, bearer: Option<&str>) -> Result<Reply, NetError>;
}

pub fn form_encode(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// ureq with rustls; status codes never turn into errors.
#[derive(Clone)]
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(45)))
            .http_status_as_error(false)
            .user_agent(vesper_core::http::USER_AGENT)
            .build();
        Self { agent: config.into() }
    }
}

/// The UI test's network routing (`VESPER_TEST_NET`, see `vesper_core::http::route`).
fn to(url: &str) -> Result<String, NetError> {
    vesper_core::http::route(url).map(|u| u.into_owned()).ok_or_else(|| NetError("no network connection (test)".into()))
}

fn read(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Reply, NetError> {
    let mut resp = resp.map_err(|e| NetError(e.to_string()))?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| NetError(e.to_string()))?;
    Ok(Reply { status, body })
}

impl Transport for UreqTransport {
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Reply, NetError> {
        let body = form_encode(fields);
        let url = to(url)?;
        read(
            self.agent
                .post(url.as_str())
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Accept", "application/json")
                .send(body.as_bytes()),
        )
    }

    fn post_json(&self, url: &str, body: &serde_json::Value, headers: &[(&str, &str)]) -> Result<Reply, NetError> {
        let bytes = serde_json::to_vec(body).unwrap_or_default();
        let url = to(url)?;
        let mut req = self.agent.post(url.as_str()).header("Content-Type", "application/json").header("Accept", "application/json");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        read(req.send(&bytes[..]))
    }

    fn get(&self, url: &str, bearer: Option<&str>) -> Result<Reply, NetError> {
        let url = to(url)?;
        let mut req = self.agent.get(url.as_str()).header("Accept", "application/json");
        let auth;
        if let Some(t) = bearer {
            auth = format!("Bearer {t}");
            req = req.header("Authorization", auth.as_str());
        }
        read(req.call())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_encoding_and_debug() {
        assert_eq!(form_encode(&[("scope", "XboxLive.signin offline_access"), ("a", "b&c")]), "scope=XboxLive.signin+offline_access&a=b%26c");
        let r = Reply { status: 200, body: "{\"access_token\":\"secret\"}".into() };
        assert!(!format!("{r:?}").contains("secret"));
    }
}
