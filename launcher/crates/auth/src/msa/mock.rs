//! A tiny local HTTP server for the sign-in tests: canned answers per path (served in order, the
//! last one repeats), every request recorded. No real Microsoft/Xbox/Mojang calls in tests.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

type Routes = Arc<Mutex<HashMap<String, VecDeque<(u16, String)>>>>;

pub struct MockServer {
    pub base: String,
    routes: Routes,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Routes = Arc::default();
        let requests: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let (r2, q2) = (routes.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.is_empty() {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let target = parts.next().unwrap_or("/").to_owned();
                let path = target.split('?').next().unwrap_or("/").to_owned();
                let mut headers = Vec::new();
                let mut len = 0usize;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = h.trim_end().split_once(':') {
                        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_owned());
                        if k == "content-length" {
                            len = v.parse().unwrap_or(0);
                        }
                        headers.push((k, v));
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                q2.lock().unwrap().push(Recorded { method, path: path.clone(), headers, body: String::from_utf8_lossy(&body).into_owned() });
                let (status, reply) = {
                    let mut routes = r2.lock().unwrap();
                    match routes.get_mut(&path) {
                        Some(q) if q.len() > 1 => q.pop_front().unwrap(),
                        Some(q) if q.len() == 1 => q[0].clone(),
                        _ => (404, "{\"error\":\"NOT_FOUND\"}".to_owned()),
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });
        Self { base, routes, requests }
    }

    /// Queues an answer for `path` (e.g. `/consumers/oauth2/v2.0/token`).
    pub fn on(&self, path: &str, status: u16, body: impl Into<String>) -> &Self {
        self.routes.lock().unwrap().entry(path.to_owned()).or_default().push_back((status, body.into()));
        self
    }

    /// Replaces every queued answer for `path`.
    pub fn reset(&self, path: &str) {
        self.routes.lock().unwrap().remove(path);
    }

    pub fn requests(&self, path: &str) -> Vec<Recorded> {
        self.requests.lock().unwrap().iter().filter(|r| r.path == path).cloned().collect()
    }

    pub fn hits(&self, path: &str) -> usize {
        self.requests(path).len()
    }
}
