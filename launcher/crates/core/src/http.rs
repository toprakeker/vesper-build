//! HTTP transport used by every network feature (Mojang/Fabric metadata, Modrinth, downloads).
//!
//! The [`Http`] trait keeps the network swappable: tests use recorded fixtures, the app uses
//! [`UreqHttp`]. Every request carries the `toprakeker/vesper/<version>` user agent Modrinth asks for.

use crate::meta::HttpGet;
use crate::{Error, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub const USER_AGENT: &str = concat!("toprakeker/vesper/", env!("CARGO_PKG_VERSION"));

/// Network routing for the UI test (`vesper --ui-test`), read once from `VESPER_TEST_NET`:
/// unset = normal; `offline` = every request fails at once (no retries); `http://127.0.0.1:PORT` =
/// `https://host/path` goes to `http://127.0.0.1:PORT/host/path` (the test's mock server).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestNet {
    Live,
    Offline,
    Mock(String),
}

pub fn test_net() -> &'static TestNet {
    static NET: std::sync::OnceLock<TestNet> = std::sync::OnceLock::new();
    NET.get_or_init(|| match std::env::var("VESPER_TEST_NET").ok().as_deref() {
        Some("offline") => TestNet::Offline,
        Some(base) if base.starts_with("http://127.0.0.1:") => TestNet::Mock(base.trim_end_matches('/').to_owned()),
        _ => TestNet::Live,
    })
}

/// The URL to really call, or `None` when the test network is offline.
pub fn route(url: &str) -> Option<std::borrow::Cow<'_, str>> {
    match test_net() {
        TestNet::Live => Some(std::borrow::Cow::Borrowed(url)),
        TestNet::Offline => None,
        TestNet::Mock(base) => {
            let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
            if url.starts_with(base.as_str()) {
                Some(std::borrow::Cow::Borrowed(url))
            } else {
                Some(std::borrow::Cow::Owned(format!("{base}/{rest}")))
            }
        }
    }
}

fn offline(url: &str) -> Error {
    Error::Http { url: url.to_owned(), message: "no network connection (test)".into(), status: None }
}

/// Full transport: GET (from [`HttpGet`]), JSON POST and streaming downloads.
pub trait Http: HttpGet + Send + Sync {
    fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<Vec<u8>>;

    /// Streams `url` into `out`, calling `on_bytes` with each chunk size. Returns the byte count.
    fn download_to(&self, url: &str, out: &mut dyn Write, on_bytes: &dyn Fn(u64)) -> Result<u64> {
        let body = self.get(url)?;
        out.write_all(&body).map_err(|e| Error::Io(format!("{url}: {e}")))?;
        on_bytes(body.len() as u64);
        Ok(body.len() as u64)
    }
}

/// ureq with rustls and gzip. Retries 429/5xx/network errors with backoff.
#[derive(Clone)]
pub struct UreqHttp {
    agent: ureq::Agent,
    retries: u32,
}

impl Default for UreqHttp {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(45)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .user_agent(USER_AGENT)
            .build();
        Self { agent: config.into(), retries: 3 }
    }
}

fn retryable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(code) => *code == 429 || *code >= 500,
        ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => true,
        _ => false,
    }
}

impl UreqHttp {
    fn with_retry<T>(&self, url: &str, mut f: impl FnMut() -> std::result::Result<T, ureq::Error>) -> Result<T> {
        if route(url).is_none() {
            return Err(offline(url));
        }
        let mut attempt = 0;
        loop {
            match f() {
                Ok(v) => return Ok(v),
                Err(e) if attempt < self.retries && retryable(&e) => {
                    attempt += 1;
                    let wait = if matches!(e, ureq::Error::StatusCode(429)) { 4000 } else { 600 };
                    std::thread::sleep(Duration::from_millis(wait * attempt as u64));
                }
                Err(e) => {
                    let status = if let ureq::Error::StatusCode(c) = &e { Some(*c) } else { None };
                    return Err(Error::Http { url: url.to_owned(), message: e.to_string(), status });
                }
            }
        }
    }
}

impl UreqHttp {
    /// `application/x-www-form-urlencoded` POST (mclo.gs log upload).
    pub fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>> {
        let body: String = fields
            .iter()
            .map(|(k, v)| format!("{}={}", form_enc(k), form_enc(v)))
            .collect::<Vec<_>>()
            .join("&");
        let to = route(url).unwrap_or_default();
        self.with_retry(url, || {
            let mut resp = self
                .agent
                .post(to.as_ref())
                .header("Content-Type", "application/x-www-form-urlencoded")
                .send(body.as_bytes())?;
            resp.body_mut().with_config().limit(8 * 1024 * 1024).read_to_vec()
        })
    }
}

fn form_enc(s: &str) -> String {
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

impl HttpGet for UreqHttp {
    fn get(&self, url: &str) -> Result<Vec<u8>> {
        let to = route(url).unwrap_or_default();
        self.with_retry(url, || {
            let mut resp = self.agent.get(to.as_ref()).call()?;
            resp.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec()
        })
    }
}

impl Http for UreqHttp {
    fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(body).unwrap_or_default();
        let to = route(url).unwrap_or_default();
        self.with_retry(url, || {
            let mut resp = self
                .agent
                .post(to.as_ref())
                .header("Content-Type", "application/json")
                .send(&bytes[..])?;
            resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec()
        })
    }

    fn download_to(&self, url: &str, out: &mut dyn Write, on_bytes: &dyn Fn(u64)) -> Result<u64> {
        let to = route(url).unwrap_or_default();
        let resp = self.with_retry(url, || self.agent.get(to.as_ref()).call())?;
        let mut reader = resp.into_body().into_reader();
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| Error::Http { url: url.to_owned(), message: e.to_string(), status: None })?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| Error::Io(format!("{url}: {e}")))?;
            total += n as u64;
            on_bytes(n as u64);
        }
        Ok(total)
    }
}

/// Checks a path stays inside `base` (zip-slip guard for archives we extract).
pub fn safe_join(base: &Path, rel: &str) -> Option<std::path::PathBuf> {
    let mut out = base.to_path_buf();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_blocks_escape() {
        let b = Path::new("/base");
        assert_eq!(safe_join(b, "a/b.txt").unwrap(), Path::new("/base/a/b.txt"));
        assert!(safe_join(b, "../etc/passwd").is_none());
        assert!(safe_join(b, "a/../../x").is_none());
        assert!(safe_join(b, "C:/x").is_none());
    }

    #[test]
    fn form_encoding() {
        assert_eq!(form_enc("a b&c=d/é"), "a+b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn live_routing_keeps_urls() {
        // VESPER_TEST_NET is not set in unit tests.
        assert_eq!(route("https://api.modrinth.com/v2/search").as_deref(), Some("https://api.modrinth.com/v2/search"));
    }

    #[test]
    fn user_agent_names_the_project() {
        assert!(USER_AGENT.starts_with("toprakeker/vesper/"));
    }
}
