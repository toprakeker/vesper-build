//! Wire protocol: one command per line on stdin, one JSON object per line on stdout.
//!
//! Commands: `poll`, `toggle`, `next`, `prev`, `seek <ms>`, `art`, `quit` (EOF also quits).
//! Replies (all have a `type`):
//! - `hello` once at start: `{"type":"hello","name":"vesper-media","version":1,"platform":"windows"}`
//! - `state` for `poll`: `{"type":"state","status":"none"}` or `status:"ok"` with the session fields
//! - `ack` for `toggle`/`next`/`prev`/`seek`: `{"type":"ack","cmd":"next","ok":true}`
//! - `state` carries `can_seek` (version 2): whether the session accepts `seek <ms>` (position from the
//!   start of the track, milliseconds)
//! - `art` for `art`: `{"type":"art","art_id":"…","mime":"image/png","data":"<base64>"}` or `art_id:null`
//! - `error` for anything unknown
//!
//! Kept free of platform code and of dependencies so it is unit-tested on every OS.

pub const PROTOCOL_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Poll,
    Toggle,
    Next,
    Prev,
    /// Jump to this many milliseconds from the start of the track.
    Seek(i64),
    Art,
    Quit,
}

impl Command {
    pub fn name(self) -> &'static str {
        match self {
            Command::Poll => "poll",
            Command::Toggle => "toggle",
            Command::Next => "next",
            Command::Prev => "prev",
            Command::Seek(_) => "seek",
            Command::Art => "art",
            Command::Quit => "quit",
        }
    }
}

/// Longest seek target accepted (a day); anything else is not a track position.
const MAX_SEEK_MS: i64 = 86_400_000;

pub fn parse_command(line: &str) -> Option<Command> {
    let line = line.trim();
    if let Some(arg) = line.strip_prefix("seek ") {
        return arg.trim().parse::<i64>().ok().filter(|ms| (0..=MAX_SEEK_MS).contains(ms)).map(Command::Seek);
    }
    match line {
        "poll" => Some(Command::Poll),
        "toggle" => Some(Command::Toggle),
        "next" => Some(Command::Next),
        "prev" => Some(Command::Prev),
        "art" => Some(Command::Art),
        "quit" => Some(Command::Quit),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// The app that owns the session (AppUserModelId on Windows, e.g. "Spotify.exe").
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Milliseconds; 0 when the app doesn't publish a timeline.
    pub position_ms: i64,
    pub duration_ms: i64,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
    /// The session accepts a new playback position (`seek`).
    pub can_seek: bool,
    /// Stable id of the current artwork (None = no artwork). Fetch the bytes with `art`.
    pub art_id: Option<String>,
}

pub fn hello(platform: &str) -> String {
    format!(
        "{{\"type\":\"hello\",\"name\":\"vesper-media\",\"version\":{},\"platform\":{}}}",
        PROTOCOL_VERSION,
        json_str(platform)
    )
}

pub fn state_none(error: Option<&str>) -> String {
    match error {
        Some(e) => format!("{{\"type\":\"state\",\"status\":\"none\",\"error\":{}}}", json_str(e)),
        None => "{\"type\":\"state\",\"status\":\"none\"}".to_string(),
    }
}

pub fn state(np: &NowPlaying) -> String {
    format!(
        concat!(
            "{{\"type\":\"state\",\"status\":\"ok\",\"app\":{},\"title\":{},\"artist\":{},\"album\":{},",
            "\"playing\":{},\"position_ms\":{},\"duration_ms\":{},",
            "\"can_prev\":{},\"can_next\":{},\"can_toggle\":{},\"can_seek\":{},\"art_id\":{}}}"
        ),
        json_str(&np.app),
        json_str(&np.title),
        json_str(&np.artist),
        json_str(&np.album),
        np.playing,
        np.position_ms.max(0),
        np.duration_ms.max(0),
        np.can_prev,
        np.can_next,
        np.can_toggle,
        np.can_seek,
        np.art_id.as_deref().map(json_str).unwrap_or_else(|| "null".to_string()),
    )
}

pub fn ack(cmd: Command, ok: bool) -> String {
    format!("{{\"type\":\"ack\",\"cmd\":\"{}\",\"ok\":{}}}", cmd.name(), ok)
}

pub fn art(found: Option<(&str, &str, &[u8])>) -> String {
    match found {
        Some((id, mime, data)) => format!(
            "{{\"type\":\"art\",\"art_id\":{},\"mime\":{},\"data\":\"{}\"}}",
            json_str(id),
            json_str(mime),
            base64(data)
        ),
        None => "{\"type\":\"art\",\"art_id\":null}".to_string(),
    }
}

pub fn error(message: &str) -> String {
    format!("{{\"type\":\"error\",\"message\":{}}}", json_str(message))
}

/// JSON string literal with RFC 8259 escaping (control characters as \u00XX).
pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Artwork id: FNV-1a 64 over the track identity, so the client re-fetches art only when the track changes.
pub fn art_id(app: &str, title: &str, artist: &str, album: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [app, title, artist, album] {
        for b in part.bytes().chain(std::iter::once(0u8)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{:016x}", h)
}

/// SMTC position ticks (100 ns, on the session's own timeline that begins at `start_ticks`) for a
/// seek to `ms` from the start of the track, clamped into the track when its end is known.
pub fn seek_ticks(ms: i64, start_ticks: i64, end_ticks: i64) -> i64 {
    let mut t = start_ticks + ms.max(0) * 10_000;
    if end_ticks > start_ticks {
        t = t.min(end_ticks);
    }
    t
}

/// Position of a playing timeline extrapolated to `now`. Times are Windows FILETIME-style 100 ns ticks.
pub fn extrapolate_ms(position_ticks: i64, start_ticks: i64, end_ticks: i64, updated_at: i64, now: i64, playing: bool) -> (i64, i64) {
    let duration = (end_ticks - start_ticks).max(0);
    let mut pos = (position_ticks - start_ticks).max(0);
    // only trust the update time when it is sane (some apps publish 0 or a stale clock)
    if playing && updated_at > 0 && now > updated_at && now - updated_at < 10 * 86_400 * 10_000_000 {
        pos += now - updated_at;
    }
    if duration > 0 {
        pos = pos.min(duration);
    }
    (pos / 10_000, duration / 10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_with_whitespace() {
        assert_eq!(parse_command("poll"), Some(Command::Poll));
        assert_eq!(parse_command("  next\r"), Some(Command::Next));
        assert_eq!(parse_command("prev\n"), Some(Command::Prev));
        assert_eq!(parse_command("toggle"), Some(Command::Toggle));
        assert_eq!(parse_command("art"), Some(Command::Art));
        assert_eq!(parse_command("quit"), Some(Command::Quit));
        assert_eq!(parse_command("POLL"), None);
        assert_eq!(parse_command(""), None);
        assert_eq!(parse_command("rm -rf /"), None);
        assert_eq!(parse_command("seek 61000"), Some(Command::Seek(61_000)));
        assert_eq!(parse_command("  seek   0 \r"), Some(Command::Seek(0)));
        assert_eq!(parse_command("seek"), None);
        assert_eq!(parse_command("seek -5"), None);
        assert_eq!(parse_command("seek 1e3"), None);
        assert_eq!(parse_command("seek 999999999999"), None, "longer than a day is not a position");
        assert_eq!(Command::Seek(5).name(), "seek");
    }

    #[test]
    fn seek_ticks_on_the_session_timeline() {
        let s = 10_000_000; // 1 s in ticks
        assert_eq!(seek_ticks(30_000, 0, 200 * s), 30 * s);
        assert_eq!(seek_ticks(30_000, 5 * s, 200 * s), 35 * s, "timelines may not start at 0");
        assert_eq!(seek_ticks(500_000, 0, 200 * s), 200 * s, "clamped to the end");
        assert_eq!(seek_ticks(500_000, 0, 0), 500 * s, "unknown end: as asked");
        assert_eq!(seek_ticks(-1, 0, 200 * s), 0);
        assert_eq!(ack(Command::Seek(1), false), "{\"type\":\"ack\",\"cmd\":\"seek\",\"ok\":false}");
    }

    #[test]
    fn json_escaping() {
        assert_eq!(json_str("plain"), "\"plain\"");
        assert_eq!(json_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(json_str("l1\nl2\t\r"), "\"l1\\nl2\\t\\r\"");
        assert_eq!(json_str("\u{1}"), "\"\\u0001\"");
        assert_eq!(json_str("Beyoncé — 夜に駆ける 🎵"), "\"Beyoncé — 夜に駆ける 🎵\"");
    }

    #[test]
    fn base64_vectors() {
        // RFC 4648 §10
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn hello_and_none() {
        assert_eq!(hello("windows"), "{\"type\":\"hello\",\"name\":\"vesper-media\",\"version\":2,\"platform\":\"windows\"}");
        assert_eq!(state_none(None), "{\"type\":\"state\",\"status\":\"none\"}");
        assert_eq!(state_none(Some("x\"y")), "{\"type\":\"state\",\"status\":\"none\",\"error\":\"x\\\"y\"}");
    }

    #[test]
    fn state_line() {
        let np = NowPlaying {
            app: "Spotify.exe".into(),
            title: "Song \"1\"".into(),
            artist: "Artist".into(),
            album: "".into(),
            playing: true,
            position_ms: 61_000,
            duration_ms: -5,
            can_prev: true,
            can_next: false,
            can_toggle: true,
            can_seek: true,
            art_id: Some("00ff".into()),
        };
        assert_eq!(
            state(&np),
            "{\"type\":\"state\",\"status\":\"ok\",\"app\":\"Spotify.exe\",\"title\":\"Song \\\"1\\\"\",\"artist\":\"Artist\",\"album\":\"\",\"playing\":true,\"position_ms\":61000,\"duration_ms\":0,\"can_prev\":true,\"can_next\":false,\"can_toggle\":true,\"can_seek\":true,\"art_id\":\"00ff\"}"
        );
        let none_art = NowPlaying { art_id: None, ..np };
        assert!(state(&none_art).ends_with("\"art_id\":null}"));
    }

    #[test]
    fn ack_art_error() {
        assert_eq!(ack(Command::Next, true), "{\"type\":\"ack\",\"cmd\":\"next\",\"ok\":true}");
        assert_eq!(art(None), "{\"type\":\"art\",\"art_id\":null}");
        assert_eq!(art(Some(("id", "image/png", b"foo"))), "{\"type\":\"art\",\"art_id\":\"id\",\"mime\":\"image/png\",\"data\":\"Zm9v\"}");
        assert_eq!(error("unknown command"), "{\"type\":\"error\",\"message\":\"unknown command\"}");
    }

    #[test]
    fn art_id_is_stable_and_field_separated() {
        assert_eq!(art_id("a", "b", "c", "d"), art_id("a", "b", "c", "d"));
        assert_ne!(art_id("ab", "", "c", "d"), art_id("a", "b", "c", "d"));
        assert_eq!(art_id("a", "b", "c", "d").len(), 16);
    }

    #[test]
    fn timeline_extrapolation() {
        let s = 10_000_000; // 1 s in ticks
        // paused: position as published
        assert_eq!(extrapolate_ms(30 * s, 0, 200 * s, 1_000 * s, 1_010 * s, false), (30_000, 200_000));
        // playing: +10 s since the last update
        assert_eq!(extrapolate_ms(30 * s, 0, 200 * s, 1_000 * s, 1_010 * s, true), (40_000, 200_000));
        // clamped to the end
        assert_eq!(extrapolate_ms(195 * s, 0, 200 * s, 1_000 * s, 1_010 * s, true), (200_000, 200_000));
        // no timeline (browsers): zeros stay zeros
        assert_eq!(extrapolate_ms(0, 0, 0, 0, 1_010 * s, true), (0, 0));
        // insane update time is ignored
        assert_eq!(extrapolate_ms(5 * s, 0, 0, 1, 900_000_000 * s, true), (5_000, 0));
    }
}
