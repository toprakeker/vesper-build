//! Just enough uncompressed NBT to merge `servers.dat` lists. Strings are kept as raw bytes
//! (Java's modified UTF-8), so every tag the game wrote round-trips byte for byte.

use std::io::{Cursor, Read};

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(Vec<u8>),
    /// Element type id + elements.
    List(u8, Vec<Tag>),
    Compound(Vec<(Vec<u8>, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    pub fn get(&self, name: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(v) => v.iter().find(|(n, _)| n == name.as_bytes()).map(|(_, t)| t),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Tag> {
        match self {
            Tag::Compound(v) => v.iter_mut().find(|(n, _)| n == name.as_bytes()).map(|(_, t)| t),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<String> {
        match self {
            Tag::String(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    }
}

type R<T> = Result<T, String>;

fn take<const N: usize>(c: &mut Cursor<&[u8]>) -> R<[u8; N]> {
    let mut b = [0u8; N];
    c.read_exact(&mut b).map_err(|_| "truncated NBT".to_string())?;
    Ok(b)
}

fn len(c: &mut Cursor<&[u8]>) -> R<usize> {
    let n = i32::from_be_bytes(take::<4>(c)?);
    if n < 0 || n > 64 << 20 {
        return Err("bad NBT length".into());
    }
    Ok(n as usize)
}

fn bytes(c: &mut Cursor<&[u8]>, n: usize) -> R<Vec<u8>> {
    let mut v = vec![0u8; n];
    c.read_exact(&mut v).map_err(|_| "truncated NBT".to_string())?;
    Ok(v)
}

fn string(c: &mut Cursor<&[u8]>) -> R<Vec<u8>> {
    let n = u16::from_be_bytes(take::<2>(c)?) as usize;
    bytes(c, n)
}

fn payload(c: &mut Cursor<&[u8]>, id: u8, depth: u32) -> R<Tag> {
    if depth > 64 {
        return Err("NBT nested too deep".into());
    }
    Ok(match id {
        1 => Tag::Byte(i8::from_be_bytes(take::<1>(c)?)),
        2 => Tag::Short(i16::from_be_bytes(take::<2>(c)?)),
        3 => Tag::Int(i32::from_be_bytes(take::<4>(c)?)),
        4 => Tag::Long(i64::from_be_bytes(take::<8>(c)?)),
        5 => Tag::Float(f32::from_be_bytes(take::<4>(c)?)),
        6 => Tag::Double(f64::from_be_bytes(take::<8>(c)?)),
        7 => {
            let n = len(c)?;
            Tag::ByteArray(bytes(c, n)?)
        }
        8 => Tag::String(string(c)?),
        9 => {
            let el = take::<1>(c)?[0];
            let n = len(c)?;
            let mut v = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                v.push(payload(c, el, depth + 1)?);
            }
            Tag::List(el, v)
        }
        10 => {
            let mut v = Vec::new();
            loop {
                let t = take::<1>(c)?[0];
                if t == 0 {
                    break;
                }
                let name = string(c)?;
                v.push((name, payload(c, t, depth + 1)?));
            }
            Tag::Compound(v)
        }
        11 => {
            let n = len(c)?;
            let mut v = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                v.push(i32::from_be_bytes(take::<4>(c)?));
            }
            Tag::IntArray(v)
        }
        12 => {
            let n = len(c)?;
            let mut v = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                v.push(i64::from_be_bytes(take::<8>(c)?));
            }
            Tag::LongArray(v)
        }
        other => return Err(format!("unknown NBT tag {other}")),
    })
}

/// Reads an uncompressed root compound (`servers.dat`). Returns the root name and tag.
pub fn read(data: &[u8]) -> R<(Vec<u8>, Tag)> {
    let mut c = Cursor::new(data);
    let id = take::<1>(&mut c)?[0];
    if id != 10 {
        return Err("NBT root is not a compound".into());
    }
    let name = string(&mut c)?;
    let tag = payload(&mut c, 10, 0)?;
    Ok((name, tag))
}

fn write_string(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len().min(u16::MAX as usize) as u16).to_be_bytes());
    out.extend_from_slice(&s[..s.len().min(u16::MAX as usize)]);
}

fn write_payload(out: &mut Vec<u8>, t: &Tag) {
    match t {
        Tag::Byte(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => write_string(out, s),
        Tag::List(el, v) => {
            out.push(if v.is_empty() { *el } else { v[0].id() });
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                write_payload(out, x);
            }
        }
        Tag::Compound(v) => {
            for (n, x) in v {
                out.push(x.id());
                write_string(out, n);
                write_payload(out, x);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

pub fn write(name: &[u8], root: &Tag) -> Vec<u8> {
    let mut out = vec![10u8];
    write_string(&mut out, name);
    write_payload(&mut out, root);
    out
}

/// Server address as the game would dial it: lower case, default port dropped.
fn server_key(t: &Tag) -> Option<String> {
    let ip = t.get("ip")?.as_str()?.trim().to_lowercase();
    let ip = ip.strip_suffix(":25565").map(str::to_owned).unwrap_or(ip);
    (!ip.is_empty()).then_some(ip)
}

/// Merged `servers.dat`: every server of `primary` in its order, then the servers of `other` whose
/// address is not in the list yet. Returns the file and how many of `other`'s entries were added.
pub fn merge_servers(primary: &[u8], other: &[u8]) -> R<(Vec<u8>, usize)> {
    let (name, mut root) = read(primary)?;
    let (_, other_root) = read(other)?;
    let theirs: Vec<Tag> = match other_root.get("servers") {
        Some(Tag::List(_, v)) => v.clone(),
        _ => Vec::new(),
    };
    if root.get("servers").is_none() {
        if let Tag::Compound(v) = &mut root {
            v.push((b"servers".to_vec(), Tag::List(10, Vec::new())));
        }
    }
    let Some(Tag::List(_, list)) = root.get_mut("servers") else { return Err("servers is not a list".into()) };
    let mut seen: std::collections::HashSet<String> = list.iter().filter_map(server_key).collect();
    let mut added = 0;
    for s in theirs {
        if let Some(k) = server_key(&s) {
            if seen.insert(k) {
                list.push(s);
                added += 1;
            }
        }
    }
    Ok((write(&name, &root), added))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn servers_dat(list: &[(&str, &str)]) -> Vec<u8> {
        let servers = list
            .iter()
            .map(|(n, ip)| {
                Tag::Compound(vec![
                    (b"name".to_vec(), Tag::String(n.as_bytes().to_vec())),
                    (b"ip".to_vec(), Tag::String(ip.as_bytes().to_vec())),
                    (b"acceptTextures".to_vec(), Tag::Byte(1)),
                ])
            })
            .collect();
        write(b"", &Tag::Compound(vec![(b"servers".to_vec(), Tag::List(10, servers))]))
    }

    fn ips(data: &[u8]) -> Vec<String> {
        let (_, root) = read(data).unwrap();
        match root.get("servers") {
            Some(Tag::List(_, v)) => v.iter().map(|s| s.get("ip").unwrap().as_str().unwrap()).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn round_trip_and_merge() {
        let a = servers_dat(&[("Hypixel", "mc.hypixel.net"), ("Local", "192.0.2.1:25566")]);
        let (n, t) = read(&a).unwrap();
        assert_eq!(write(&n, &t), a, "byte-exact round trip");
        let b = servers_dat(&[("hyp", "MC.Hypixel.net:25565"), ("Other", "play.example.org")]);
        let (merged, added) = merge_servers(&a, &b).unwrap();
        assert_eq!(added, 1);
        assert_eq!(ips(&merged), vec!["mc.hypixel.net", "192.0.2.1:25566", "play.example.org"]);
        assert!(read(&[10, 0, 0, 9]).is_err(), "truncated input is an error, not a panic");
    }
}
