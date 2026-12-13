//! Windows resources for Vesper.exe, written straight into a `.res` file that MSVC's link.exe accepts as
//! an input: the app icon (RT_GROUP_ICON 1 + its RT_ICON images, taken from `assets/icon/vesper.ico`)
//! and a VERSIONINFO block, so Explorer, the taskbar and Task Manager show "Vesper" with our icon.
//! No rc.exe and no extra crate needed.

use std::path::Path;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const MOVEABLE_PURE_DISCARDABLE: u16 = 0x1030;
const LANG_EN_US: u16 = 0x0409;

/// Call from build.rs. Does nothing unless the target is Windows with the MSVC linker.
pub fn embed(ico_path: &Path, version: &str) {
    println!("cargo:rerun-if-changed={}", ico_path.display());
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    // MSVC link.exe and LLVM lld (llvm-mingw, windows-gnullvm) both take a .res as an input file.
    let abi = std::env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if os != "windows" || !(env == "msvc" || (env == "gnu" && abi == "llvm")) {
        return;
    }
    let ico = std::fs::read(ico_path).unwrap_or_else(|e| panic!("cannot read {}: {e}", ico_path.display()));
    let res = build_res(&ico, version);
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("vesper.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

fn build_res(ico: &[u8], version: &str) -> Vec<u8> {
    let mut res = Vec::new();
    // A .res file starts with an empty entry.
    entry(&mut res, 0, 0, 0, 0, &[]);

    let rd16 = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]);
    let rd32 = |o: usize| u32::from_le_bytes([ico[o], ico[o + 1], ico[o + 2], ico[o + 3]]);
    assert!(rd16(0) == 0 && rd16(2) == 1, "not an .ico file");
    let count = rd16(4) as usize;
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i;
        let size = rd32(e + 8) as usize;
        let offset = rd32(e + 12) as usize;
        let id = (i + 1) as u16;
        entry(&mut res, RT_ICON, id, MOVEABLE_PURE_DISCARDABLE, LANG_EN_US, &ico[offset..offset + size]);
        // GRPICONDIRENTRY: the ICONDIRENTRY's first 12 bytes, then the RT_ICON id instead of the offset.
        group.extend_from_slice(&ico[e..e + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, MOVEABLE_PURE_DISCARDABLE, LANG_EN_US, &group);
    entry(&mut res, RT_VERSION, 1, MOVEABLE_PURE_DISCARDABLE, LANG_EN_US, &version_info(version));
    res
}

/// RESOURCEHEADER with numeric type and name, then the data, padded to 4 bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, lang: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, name] {
        res.extend_from_slice(&v.to_le_bytes());
    }
    res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&lang.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // Version
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    pad4(res);
}

fn pad4(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0);
    }
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}

/// One VS_VERSIONINFO-style node: wLength, wValueLength, wType, key, padding, value, children.
fn node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&(text as u16).to_le_bytes());
    b.extend_from_slice(&utf16z(key));
    pad4(&mut b);
    b.extend_from_slice(value);
    for c in children {
        pad4(&mut b);
        b.extend_from_slice(c);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info(version: &str) -> Vec<u8> {
    let mut parts = version.split(['.', '-']).map(|p| p.parse::<u16>().unwrap_or(0));
    let (major, minor, patch) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    let ms = (major as u32) << 16 | minor as u32;
    let ls = (patch as u32) << 16;
    let fixed: Vec<u8> = [
        0xFEEF04BDu32, 0x0001_0000, ms, ls, ms, ls, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0,
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect();

    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Vesper"),
        ("FileDescription", "Vesper"),
        ("FileVersion", version),
        ("InternalName", "vesper"),
        ("OriginalFilename", "Vesper.exe"),
        ("ProductName", "Vesper"),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(k, v)| {
        let value = utf16z(v);
        node(k, &value, (value.len() / 2) as u16, true, &[])
    })
    .collect();
    let table = node("040904B0", &[], 0, true, &strings);
    let string_info = node("StringFileInfo", &[], 0, true, &[table]);
    let translation = node("Translation", &0x04B0_0409u32.to_le_bytes(), 4, false, &[]);
    let var_info = node("VarFileInfo", &[], 0, true, &[translation]);
    node("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[string_info, var_info])
}
