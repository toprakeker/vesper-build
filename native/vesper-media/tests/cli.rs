//! Runs the real binary over pipes, exactly like the game does.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let k = format!("\"{}\":", key);
    let at = line.find(&k)? + k.len();
    let rest = &line[at..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim_matches('"'))
}

#[test]
fn speaks_the_protocol_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vesper-media"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn helper");
    {
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(b"poll\nbogus\n\nart\nseek 1000\nseek nope\nquit\n").unwrap();
    }
    let lines: Vec<String> = BufReader::new(child.stdout.take().unwrap()).lines().map(|l| l.unwrap()).collect();
    let status = child.wait().unwrap();
    assert!(status.success(), "helper exit status {status:?}");
    assert_eq!(lines.len(), 6, "hello + poll + error + art + seek ack + error, got {lines:#?}");
    assert_eq!(field(&lines[0], "type"), Some("hello"));
    assert_eq!(field(&lines[0], "version"), Some("2"));
    assert_eq!(field(&lines[1], "type"), Some("state"));
    let st = field(&lines[1], "status").unwrap();
    assert!(st == "none" || st == "ok", "status {st}");
    assert_eq!(field(&lines[2], "type"), Some("error"));
    assert_eq!(field(&lines[3], "type"), Some("art"));
    assert_eq!(field(&lines[4], "type"), Some("ack"));
    assert_eq!(field(&lines[4], "cmd"), Some("seek"));
    if st == "ok" {
        assert!(field(&lines[1], "can_seek").is_some(), "state lines carry can_seek");
    }
    assert_eq!(field(&lines[5], "type"), Some("error"), "a bad seek argument is an error, not a crash");
}

#[test]
fn exits_when_stdin_closes() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vesper-media"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn helper");
    drop(child.stdin.take());
    let status = child.wait().unwrap();
    assert!(status.success());
}
