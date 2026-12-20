//! Local stand-in for every server the launcher talks to, for `--ui-test`. The launcher's HTTP
//! clients send `https://host/path` to `http://127.0.0.1:PORT/host/path` (`VESPER_TEST_NET`), so one
//! listener answers Modrinth, Mojang, GitHub and the Microsoft/Xbox/Minecraft sign-in chain with
//! canned, deterministic data. Nothing here touches the real network.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const GAME: &str = "1.21.11";

#[derive(Default)]
pub struct MockState {
    /// Modrinth answers 503 (API down).
    pub modrinth_down: AtomicBool,
    /// login_with_xbox answers 403 "Invalid app registration" until this many sign-ins have passed.
    pub mc_login_refusals: AtomicU32,
    token_polls: AtomicU32,
    pub requests: Mutex<Vec<String>>,
    /// Every answer waits this long (slow network).
    pub delay_ms: AtomicU32,
    /// GitHub reports a newer launcher release (update available).
    pub update_available: AtomicBool,
    /// Modrinth's version lists fail (the search still works).
    pub versions_down: AtomicBool,
}

pub struct Mock {
    pub base: String,
    pub state: Arc<MockState>,
}

impl Mock {
    pub fn start() -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(MockState::default());
        state.mc_login_refusals.store(1, Ordering::Relaxed);
        let st = state.clone();
        let me = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let st = st.clone();
                let me = me.clone();
                std::thread::spawn(move || {
                    let _ = serve(stream, &st, &me);
                });
            }
        });
        Mock { base, state }
    }
}

fn serve(stream: TcpStream, st: &MockState, me: &str) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let body = String::from_utf8_lossy(&body).into_owned();
    st.requests.lock().unwrap().push(format!("{method} {target}"));
    let delay = st.delay_ms.load(Ordering::Relaxed);
    if delay > 0 {
        std::thread::sleep(std::time::Duration::from_millis(delay as u64));
    }
    let (status, ctype, bytes) = route(st, me, &method, &target, &body);
    let mut out = stream;
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Service Unavailable",
    };
    write!(out, "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len())?;
    out.write_all(&bytes)?;
    out.flush()
}

fn json(status: u16, v: serde_json::Value) -> (u16, &'static str, Vec<u8>) {
    (status, "application/json", serde_json::to_vec(&v).unwrap())
}

fn query(target: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Some((_, q)) = target.split_once('?') {
        for kv in q.split('&') {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            m.insert(k.to_string(), decode(v));
        }
    }
    m
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Search corpus: a few well-known names, long and Unicode titles, then filler up to 57 hits.
fn corpus(kind: &str) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = vec![
        ("sodium".into(), "Sodium".into(), "The fastest and most compatible rendering optimization mod for Minecraft.".into()),
        ("iris".into(), "Iris Shaders".into(), "A modern shader pack loader for Minecraft intended to be compatible with existing OptiFine shader packs.".into()),
        ("zoomify".into(), "Zoomify".into(), "A zoom mod with infinite customizability.".into()),
        ("modmenu".into(), "Mod Menu".into(), "Adds a mod menu to view the list of mods you have installed.".into()),
        ("long-name".into(), "Extremely Long Project Name That Keeps Going Well Past Any Reasonable Width For A Row".into(), "A description that is also far longer than usual so that it has to wrap onto a second line and then get cut off with an ellipsis instead of pushing the layout around.".into()),
        ("turkce".into(), "Türkçe Arayüz Çevirisi — Şık, Ölçekli, Iğdır Ğüşİöç".into(), "Oyunun menülerini Türkçeye çevirir; özel karakterler: ç ğ ı İ ö ş ü Ç Ğ Ö Ş Ü.".into()),
        ("emoji".into(), "Emoji ✨ Pack 日本語".into(), "Mixed scripts: 日本語, العربية, ελληνικά.".into()),
        ("broken-download".into(), "Broken Download".into(), "Its file is not served (install failure).".into()),
    ];
    for i in v.len()..57 {
        v.push((format!("{kind}-filler-{i}"), format!("Filler {kind} {i}"), format!("Placeholder project number {i} for paging.")));
    }
    v
}

fn hit(kind: &str, slug: &str, title: &str, desc: &str, i: usize) -> serde_json::Value {
    serde_json::json!({
        "project_id": pid(slug), "slug": slug, "title": title, "description": desc, "project_type": kind,
        "icon_url": null, "downloads": 10_000_000u64 / (i as u64 + 1), "author": if slug == "long-name" { "an-author-with-a-very-long-handle-indeed" } else { "vesper-test" },
        "categories": ["optimization", "utility"], "versions": [GAME], "latest_version": format!("v-{slug}"),
    })
}

/// Stable 8-char project id from a slug.
pub fn pid(slug: &str) -> String {
    match slug {
        "fabric-api" => "P7dR8mSH".into(),
        "sodium" => "AANobbMI".into(),
        _ => {
            let mut h: u64 = 1469598103934665603;
            for b in slug.bytes() {
                h = (h ^ b as u64).wrapping_mul(1099511628211);
            }
            let a = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            (0..8).map(|i| a[((h >> (i * 6)) & 63) as usize % a.len()] as char).collect()
        }
    }
}

fn slug_of(id_or_slug: &str) -> String {
    for k in ["mod", "resourcepack", "shader"] {
        for (s, _, _) in corpus(k) {
            if s == id_or_slug || pid(&s) == id_or_slug {
                return s;
            }
        }
    }
    for s in KNOWN {
        if *s == id_or_slug || pid(s) == id_or_slug {
            return s.to_string();
        }
    }
    id_or_slug.to_string()
}

const KNOWN: &[&str] = &[
    "fabric-api", "polycompose", "fabric-language-kotlin", "oneconfig", "lithium", "polydium", "ferrite-core", "immediatelyfast",
    "modernfix", "appleskin", "ukus-armor-hud", "effecttimerplus", "shulkerboxtooltip", "low-fire-pack", "short-pvp-swords", "pvp-crosshair",
];

fn kind_of(slug: &str) -> &'static str {
    if slug.contains("pack") || slug.contains("crosshair") || slug.contains("swords") || slug.starts_with("resourcepack") {
        "resourcepack"
    } else if slug.starts_with("shader") {
        "shader"
    } else {
        "mod"
    }
}

fn title_of(slug: &str) -> String {
    for k in ["mod", "resourcepack", "shader"] {
        if let Some((_, t, _)) = corpus(k).into_iter().find(|(s, _, _)| s == slug) {
            return t;
        }
    }
    slug.split('-').map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    }).collect::<Vec<_>>().join(" ")
}

fn project(slug: &str) -> serde_json::Value {
    let kind = kind_of(slug);
    // ModernFix has no build for this version (shown as unavailable in the picker).
    let versions: Vec<&str> = if slug == "modernfix" { vec!["1.21.1"] } else { vec![GAME] };
    serde_json::json!({
        "id": pid(slug), "slug": slug, "title": title_of(slug), "description": format!("Test project {slug}."),
        "project_type": kind, "icon_url": null, "downloads": 1234567, "categories": ["utility"],
        "game_versions": versions, "loaders": if kind == "mod" { vec!["fabric"] } else { vec!["minecraft"] },
    })
}

/// A minimal mod jar with a fabric.mod.json (deterministic, so hashes are stable).
fn jar(slug: &str) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        if kind_of(slug) == "mod" {
            let id = slug.replace('-', "_");
            z.start_file("fabric.mod.json", opts).unwrap();
            let _ = z.write_all(serde_json::json!({ "schemaVersion": 1, "id": id, "version": "1.0.0", "name": title_of(slug) }).to_string().as_bytes());
        } else {
            z.start_file("pack.mcmeta", opts).unwrap();
            let _ = z.write_all(br#"{"pack":{"pack_format":46,"description":"test"}}"#);
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn sha1_hex(b: &[u8]) -> String {
    vesper_core::sha1_hex(b)
}

fn sha512_hex(b: &[u8]) -> String {
    vesper_core::sha512_hex(b)
}

/// Required/optional dependencies of the test projects (by slug).
fn deps(slug: &str) -> Vec<(&'static str, &'static str)> {
    match slug {
        "iris" => vec![("sodium", "required"), ("modmenu", "optional")],
        "long-name" => vec![("fabric-api", "required"), ("turkce", "required"), ("emoji", "optional")],
        "zoomify" => vec![("fabric-api", "required"), ("fabric-language-kotlin", "required")],
        _ => vec![],
    }
}

fn version(_me: &str, slug: &str, n: usize) -> serde_json::Value {
    let kind = kind_of(slug);
    let bytes = jar(slug);
    let ext = if kind == "mod" { "jar" } else { "zip" };
    let file = format!("{slug}-{}.{ext}", 3 - n);
    let id = format!("v{}{}", n, &pid(slug)[1..]);
    let deps: Vec<serde_json::Value> = deps(slug)
        .iter()
        .map(|(d, t)| serde_json::json!({ "project_id": pid(d), "version_id": null, "file_name": null, "dependency_type": t }))
        .collect();
    serde_json::json!({
        "id": id, "project_id": pid(slug), "name": format!("{} 3.{}", title_of(slug), 2 - n),
        "version_number": format!("3.{}.0+{GAME}", 2 - n), "version_type": if n == 2 { "beta" } else { "release" },
        "game_versions": [GAME], "loaders": if kind == "mod" { vec!["fabric"] } else { vec!["minecraft"] },
        "date_published": format!("2026-12-0{}T10:00:00Z", 9 - n), "dependencies": deps,
        "files": [{ "hashes": { "sha1": sha1_hex(&bytes), "sha512": sha512_hex(&bytes) }, "url": format!("https://cdn.modrinth.com/data/{}/versions/{id}/{file}", pid(slug)), "filename": file, "primary": true, "size": bytes.len() }],
    })
}

fn route(st: &MockState, me: &str, method: &str, target: &str, body: &str) -> (u16, &'static str, Vec<u8>) {
    let path = target.split('?').next().unwrap_or("");
    let q = query(target);
    // ---- Modrinth ----
    if path.starts_with("/api.modrinth.com/") {
        if st.modrinth_down.load(Ordering::Relaxed) {
            return json(503, serde_json::json!({ "error": "service_unavailable" }));
        }
        let p = path.trim_start_matches("/api.modrinth.com/v2");
        if p == "/search" {
            let query = q.get("query").cloned().unwrap_or_default().to_lowercase();
            if query.contains("error500") {
                return json(500, serde_json::json!({ "error": "internal" }));
            }
            let facets = q.get("facets").cloned().unwrap_or_default();
            let kind = if facets.contains("resourcepack") { "resourcepack" } else if facets.contains("shader") { "shader" } else { "mod" };
            let all: Vec<_> = corpus(kind)
                .into_iter()
                .enumerate()
                .filter(|(_, (s, t, d))| query.is_empty() || s.contains(&query) || t.to_lowercase().contains(&query) || d.to_lowercase().contains(&query))
                .collect();
            let offset: usize = q.get("offset").and_then(|v| v.parse().ok()).unwrap_or(0);
            let limit: usize = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(20);
            let hits: Vec<_> = all.iter().skip(offset).take(limit).map(|(i, (s, t, d))| hit(kind, s, t, d, *i)).collect();
            return json(200, serde_json::json!({ "hits": hits, "offset": offset, "limit": limit, "total_hits": all.len() }));
        }
        if p == "/projects" {
            let ids: Vec<String> = serde_json::from_str(q.get("ids").map(String::as_str).unwrap_or("[]")).unwrap_or_default();
            return json(200, serde_json::Value::Array(ids.iter().map(|i| project(&slug_of(i))).collect()));
        }
        if p == "/versions" {
            let ids: Vec<String> = serde_json::from_str(q.get("ids").map(String::as_str).unwrap_or("[]")).unwrap_or_default();
            let mut out = Vec::new();
            for id in ids {
                for s in KNOWN.iter().map(|s| s.to_string()).chain(["sodium", "iris", "zoomify", "modmenu", "long-name", "turkce", "emoji", "broken-download"].map(String::from)) {
                    for n in 0..3 {
                        let v = version(me, &s, n);
                        if v["id"] == serde_json::Value::String(id.clone()) {
                            out.push(v);
                        }
                    }
                }
            }
            return json(200, serde_json::Value::Array(out));
        }
        if let Some(rest) = p.strip_prefix("/project/") {
            let mut it = rest.split('/');
            let slug = slug_of(it.next().unwrap_or(""));
            if it.next() == Some("version") {
                if st.versions_down.load(Ordering::Relaxed) {
                    return json(503, serde_json::json!({ "error": "service_unavailable" }));
                }
                if slug == "modernfix" {
                    return json(200, serde_json::json!([]));
                }
                return json(200, serde_json::Value::Array((0..3).map(|n| version(me, &slug, n)).collect()));
            }
            return json(200, project(&slug));
        }
        if p == "/version_files" || p == "/version_files/update" {
            let _ = body;
            return json(200, serde_json::json!({}));
        }
        return json(404, serde_json::json!({ "error": "not_found" }));
    }
    if path.starts_with("/cdn.modrinth.com/data/") {
        let file = path.rsplit('/').next().unwrap_or("x.jar");
        let slug = file.rsplit_once('-').map(|(s, _)| s).unwrap_or(file);
        if slug.starts_with("broken-download") {
            return json(503, serde_json::json!({ "error": "cdn down" }));
        }
        return (200, "application/java-archive", jar(slug));
    }
    // ---- Mojang version list (game files beyond it are not served: Play ends in an error state) ----
    if path.ends_with("/version_manifest_v2.json") {
        let v: Vec<_> = ["1.21.11", "1.21.10", "1.21.9", "1.21.8", "1.21.4", "1.21.1", "1.20.1"]
            .iter()
            .map(|id| serde_json::json!({ "id": id, "type": "release", "url": format!("https://piston-meta.mojang.com/v1/packages/x/{id}.json"), "time": "2026-12-01T00:00:00+00:00", "releaseTime": "2026-12-01T00:00:00+00:00", "sha1": "0000000000000000000000000000000000000000", "complianceLevel": 1 }))
            .collect();
        return json(200, serde_json::json!({ "latest": { "release": GAME, "snapshot": GAME }, "versions": v }));
    }
    // ---- GitHub releases (launcher update check) ----
    if path.starts_with("/api.github.com/") {
        if st.update_available.load(Ordering::Relaxed) {
            let rel = serde_json::json!({ "tag_name": "v9.9.0", "name": "Vesper 9.9.0", "html_url": "https://github.com/x/releases/v9.9.0" });
            return json(200, if path.ends_with("/latest") { rel } else { serde_json::json!([rel]) });
        }
        return json(404, serde_json::json!({ "message": "Not Found" }));
    }
    // ---- Microsoft / Xbox / Minecraft sign-in ----
    if path.ends_with("/oauth2/v2.0/devicecode") {
        st.token_polls.store(0, Ordering::Relaxed);
        return json(200, serde_json::json!({ "device_code": "DEVICE", "user_code": "HQ4BX7RK", "verification_uri": "https://www.microsoft.com/link", "expires_in": 900, "interval": 1, "message": "x" }));
    }
    if path.ends_with("/oauth2/v2.0/token") {
        if body.contains("refresh_token") {
            return json(200, serde_json::json!({ "token_type": "Bearer", "expires_in": 3600, "access_token": "MS", "refresh_token": "RT2" }));
        }
        if st.token_polls.fetch_add(1, Ordering::Relaxed) < 4 {
            return json(400, serde_json::json!({ "error": "authorization_pending", "error_description": "AADSTS70016: pending" }));
        }
        return json(200, serde_json::json!({ "token_type": "Bearer", "expires_in": 3600, "access_token": "MS", "refresh_token": "RT1" }));
    }
    if path.ends_with("/user/authenticate") || path.ends_with("/xsts/authorize") {
        return json(200, serde_json::json!({ "IssueInstant": "2026-12-15T00:00:00Z", "Token": "XBOX", "DisplayClaims": { "xui": [{ "uhs": "1234567890" }] } }));
    }
    if path.ends_with("/authentication/login_with_xbox") {
        let left = st.mc_login_refusals.load(Ordering::Relaxed);
        if left > 0 {
            st.mc_login_refusals.store(left - 1, Ordering::Relaxed);
            return json(403, serde_json::json!({ "path": "/authentication/login_with_xbox", "errorMessage": "Invalid app registration, see https://aka.ms/AppRegInfo for more information" }));
        }
        let exp = vesper_core::now_unix() + 86_400;
        return json(200, serde_json::json!({ "username": "x", "access_token": fake_jwt(exp), "expires_in": 86400, "token_type": "Bearer" }));
    }
    if path.ends_with("/entitlements/mcstore") {
        return json(200, serde_json::json!({ "items": [{ "name": "product_minecraft" }, { "name": "game_minecraft" }] }));
    }
    if path.ends_with("/minecraft/profile") {
        return json(200, serde_json::json!({ "id": "069a79f444e94726a5befca90e38aaf5", "name": "Kayra_2011", "skins": [], "capes": [] }));
    }
    let _ = method;
    json(404, serde_json::json!({ "error": "not served by the UI test mock" }))
}

fn b64url(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..(c.len() + 1) {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn fake_jwt(exp: i64) -> String {
    let head = b64url(br#"{"alg":"none","typ":"JWT"}"#);
    let body = b64url(serde_json::json!({ "xuid": "2535400000000001", "exp": exp, "iat": exp - 86_400 }).to_string().as_bytes());
    format!("{head}.{body}.c2ln")
}
