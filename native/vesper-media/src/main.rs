//! vesper-media: the Vesper client's now-playing helper. Started by the game (never by the user), it answers
//! line commands on stdin with JSON lines on stdout (see `proto`). It reads the system media session, never
//! touches the network and exits when stdin closes, so it can't outlive the game.
//!
//! Windows: GlobalSystemMediaTransportControlsSessionManager (WinRT). Other platforms: always "none" (the game
//! uses MPRIS / nowplaying-cli there); the binary still builds so the protocol tests run everywhere.

mod proto;

#[cfg(windows)]
mod smtc;

#[cfg(not(windows))]
mod smtc {
    use crate::proto::{Command, NowPlaying};
    pub struct Media;
    impl Media {
        pub fn new() -> Self {
            Media
        }
        pub fn poll(&mut self) -> Result<Option<NowPlaying>, String> {
            Ok(None)
        }
        pub fn command(&mut self, _c: Command) -> Result<bool, String> {
            Ok(false)
        }
        pub fn art(&mut self) -> Result<Option<(String, String, Vec<u8>)>, String> {
            Ok(None)
        }
    }
}

use std::io::{self, BufRead, Write};

const PLATFORM: &str = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" };

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if writeln!(out, "{}", proto::hello(PLATFORM)).and_then(|_| out.flush()).is_err() {
        return;
    }
    let mut media = smtc::Media::new();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match proto::parse_command(&line) {
            Some(proto::Command::Quit) => break,
            Some(proto::Command::Poll) => match media.poll() {
                Ok(Some(np)) => proto::state(&np),
                Ok(None) => proto::state_none(None),
                Err(e) => proto::state_none(Some(&e)),
            },
            Some(proto::Command::Art) => match media.art() {
                Ok(Some((id, mime, data))) => proto::art(Some((&id, &mime, &data))),
                _ => proto::art(None),
            },
            Some(cmd) => proto::ack(cmd, media.command(cmd).unwrap_or(false)),
            None => proto::error("unknown command"),
        };
        if writeln!(out, "{}", reply).and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}
