//! `fabric.mod.json`: mod ids, versions, provides, nested jars, and the `depends` / `breaks` /
//! `conflicts` declarations Fabric Loader enforces. Vesper checks them before it finishes an install
//! so the game never starts into Fabric's "incompatible mods" screen because of something we added.

use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModInfo {
    pub id: String,
    pub version: String,
    pub name: String,
    pub provides: Vec<String>,
    /// id -> predicates (any of them may match; each is a space-separated AND list).
    pub depends: Vec<(String, Vec<String>)>,
    pub breaks: Vec<(String, Vec<String>)>,
    pub conflicts: Vec<(String, Vec<String>)>,
    pub nested: Vec<ModInfo>,
    /// Jar file name (top-level mods only).
    pub file: String,
}

fn predicates(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
        _ => vec!["*".into()],
    }
}

fn dep_map(v: Option<&Value>) -> Vec<(String, Vec<String>)> {
    v.and_then(Value::as_object)
        .map(|o| o.iter().map(|(k, v)| (k.clone(), predicates(v))).collect())
        .unwrap_or_default()
}

/// Parses `fabric.mod.json` text. Raw control characters (seen in real mods) are tolerated.
pub fn parse_mod_json(text: &[u8]) -> Option<ModInfo> {
    let cleaned: Vec<u8> = text.iter().map(|&b| if b < 0x20 { b' ' } else { b }).collect();
    let cleaned = cleaned.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&cleaned);
    let v: Value = serde_json::from_slice(cleaned).ok()?;
    Some(ModInfo {
        id: v.get("id")?.as_str()?.to_owned(),
        version: v.get("version").and_then(Value::as_str).unwrap_or("0").to_owned(),
        name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
        provides: v
            .get("provides")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        depends: dep_map(v.get("depends")),
        breaks: dep_map(v.get("breaks")),
        conflicts: dep_map(v.get("conflicts")),
        nested: Vec::new(),
        file: String::new(),
    })
}

fn read_zip<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, depth: u32) -> Option<ModInfo> {
    let mut text = Vec::new();
    zip.by_name("fabric.mod.json").ok()?.read_to_end(&mut text).ok()?;
    let mut info = parse_mod_json(&text)?;
    if depth < 2 {
        let nested_names: Vec<String> = (0..zip.len())
            .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_owned()))
            .filter(|n| n.starts_with("META-INF/jars/") && n.ends_with(".jar"))
            .collect();
        for n in nested_names {
            let mut bytes = Vec::new();
            if zip.by_name(&n).ok().and_then(|mut f| f.read_to_end(&mut bytes).ok()).is_none() {
                continue;
            }
            if let Ok(mut inner) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
                if let Some(m) = read_zip(&mut inner, depth + 1) {
                    info.nested.push(m);
                }
            }
        }
    }
    Some(info)
}

/// Reads a mod jar held in memory (e.g. the Vesper jar compiled into the launcher).
pub fn read_jar_bytes(bytes: &[u8], file_name: &str) -> Option<ModInfo> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut info = read_zip(&mut zip, 0)?;
    info.file = file_name.to_owned();
    Some(info)
}

/// Reads a mod jar (top-level + nested jars). `None` for non-Fabric files.
pub fn read_jar(path: &Path) -> Option<ModInfo> {
    let f = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut info = read_zip(&mut zip, 0)?;
    info.file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(info)
}

// ---------------------------------------------------------------- versions

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    parts: Vec<u64>,
    pre: Option<String>,
}

fn parse_version(s: &str) -> Option<SemVer> {
    let s = s.trim().trim_start_matches('v');
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p.to_owned())),
        None => (s, None),
    };
    let parts: Option<Vec<u64>> = core.split('.').map(|p| p.parse().ok()).collect();
    let parts = parts?;
    if parts.is_empty() {
        return None;
    }
    Some(SemVer { parts, pre })
}

fn cmp_pre(a: &str, b: &str) -> Ordering {
    for (x, y) in a.split('.').zip(b.split('.')) {
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(i), Ok(j)) => i.cmp(&j),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            _ => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.split('.').count().cmp(&b.split('.').count())
}

fn cmp_semver(a: &SemVer, b: &SemVer) -> Ordering {
    let n = a.parts.len().max(b.parts.len());
    for i in 0..n {
        let o = a.parts.get(i).unwrap_or(&0).cmp(b.parts.get(i).unwrap_or(&0));
        if o != Ordering::Equal {
            return o;
        }
    }
    match (&a.pre, &b.pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => cmp_pre(x, y),
    }
}

/// Compares two mod versions; `None` when either is not SemVer-like.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    Some(cmp_semver(&parse_version(a)?, &parse_version(b)?))
}

fn single(pred: &str, version: &str) -> bool {
    let pred = pred.trim();
    if pred.is_empty() || pred == "*" {
        return true;
    }
    let (op, rest) = ["<=", ">=", "<", ">", "=", "~", "^"]
        .iter()
        .find_map(|op| pred.strip_prefix(op).map(|r| (*op, r.trim())))
        .unwrap_or(("", pred));
    // Wildcards: 1.2.x / 1.2.* -> a prefix match on the numeric parts.
    if op.is_empty() && (rest.ends_with(".x") || rest.ends_with(".X") || rest.ends_with(".*")) {
        let prefix = &rest[..rest.len() - 2];
        let (Some(p), Some(v)) = (parse_version(prefix), parse_version(version)) else { return false };
        return v.parts.len() >= p.parts.len() && v.parts[..p.parts.len()] == p.parts[..];
    }
    let (Some(want), Some(have)) = (parse_version(rest), parse_version(version)) else {
        return (op.is_empty() || op == "=") && rest == version;
    };
    let o = cmp_semver(&have, &want);
    match op {
        "" | "=" => o == Ordering::Equal,
        ">" => o == Ordering::Greater,
        ">=" => o != Ordering::Less,
        "<" => o == Ordering::Less,
        "<=" => o != Ordering::Greater,
        "~" => {
            let mut upper = want.parts.clone();
            upper.truncate(2.min(upper.len()));
            if upper.len() == 2 {
                upper[1] += 1;
            } else {
                upper[0] += 1;
            }
            o != Ordering::Less && cmp_semver(&have, &SemVer { parts: upper, pre: None }) == Ordering::Less
        }
        "^" => {
            let upper = SemVer { parts: vec![want.parts[0] + 1], pre: None };
            o != Ordering::Less && cmp_semver(&have, &upper) == Ordering::Less
        }
        _ => false,
    }
}

/// Fabric predicate list: any entry may match; inside an entry, space-separated parts must all match.
pub fn matches(predicates: &[String], version: &str) -> bool {
    predicates.iter().any(|p| p.split_whitespace().all(|part| single(part, version)) || p.trim().is_empty())
}

// ---------------------------------------------------------------- checks

/// Mod ids that are part of the game/loader, never Modrinth projects.
pub const BUILTIN_IDS: &[&str] = &["minecraft", "java", "fabricloader", "fabric-loader", "mixinextras"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JarCheck {
    /// `breaks` that apply: installing must stop.
    pub errors: Vec<String>,
    /// `conflicts` that apply: Fabric only warns.
    pub warnings: Vec<String>,
    /// Required mod ids nothing provides (id, wanted by).
    pub missing: Vec<(String, String)>,
}

/// Checks a full mod set the way Fabric Loader would.
pub fn check(mods: &[ModInfo]) -> JarCheck {
    let mut present: HashMap<String, (String, String)> = HashMap::new(); // id -> (version, display name)
    fn add(m: &ModInfo, present: &mut HashMap<String, (String, String)>) {
        let label = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
        present.entry(m.id.clone()).or_insert((m.version.clone(), label.clone()));
        for p in &m.provides {
            present.entry(p.clone()).or_insert((m.version.clone(), label.clone()));
        }
        for n in &m.nested {
            add(n, present);
        }
    }
    for m in mods {
        add(m, &mut present);
    }
    let mut out = JarCheck::default();
    let label = |m: &ModInfo| if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
    for m in mods {
        for (id, preds) in &m.breaks {
            if let Some((ver, name)) = present.get(id) {
                if id != &m.id && matches(preds, ver) {
                    out.errors.push(format!("{} does not work with {} {}", label(m), name, ver));
                }
            }
        }
        for (id, preds) in &m.conflicts {
            if let Some((ver, name)) = present.get(id) {
                if id != &m.id && matches(preds, ver) {
                    out.warnings.push(format!("{} may conflict with {} {}", label(m), name, ver));
                }
            }
        }
        for (id, _) in &m.depends {
            if !BUILTIN_IDS.contains(&id.as_str()) && !present.contains_key(id) {
                out.missing.push((id.clone(), label(m)));
            }
        }
    }
    out.errors.sort();
    out.errors.dedup();
    out.warnings.sort();
    out.warnings.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(json: &str) -> ModInfo {
        parse_mod_json(json.as_bytes()).unwrap()
    }

    #[test]
    fn version_predicates() {
        assert!(matches(&["*".into()], "1.0"));
        assert!(matches(&[">=1.14.4+kotlin.2.5.0".into()], "1.14.4+kotlin.2.5.0"));
        assert!(!matches(&[">=1.14.4".into()], "1.13.7+kotlin.2.1.0"));
        assert!(matches(&["<0.8.12-beta.1".into()], "0.8.11"));
        assert!(!matches(&["<0.8.12-beta.1".into()], "0.8.15"));
        assert!(matches(&["<0.8.12-beta.1".into()], "0.8.12-alpha.3"));
        assert!(matches(&["0.8.x".into()], "0.8.15"));
        assert!(!matches(&["0.8.x".into()], "0.9.0"));
        assert!(matches(&["~1.21.11".into()], "1.21.11"));
        assert!(!matches(&["~1.21.11".into()], "1.22.0"));
        assert!(matches(&["^1.10.0".into()], "1.12.3"));
        assert!(!matches(&["^1.10.0".into()], "2.0.0"));
        assert!(matches(&[">=1.21.11 <26".into()], "1.21.11"));
        assert!(!matches(&[">=1.21.11 <26".into()], "26.1"));
        assert!(matches(&["<=1.21-4.5".into(), "=9".into()], "9"));
        assert!(matches(&["weird-version".into()], "weird-version"));
        assert_eq!(compare("1.10", "1.9"), Some(Ordering::Greater));
    }

    #[test]
    fn breaks_and_conflicts_from_real_metadata() {
        // Declarations copied from Polydium 1.4.42, Sodium 0.8.15 and VulkanMod's id.
        let polydium = m(r#"{"id":"polydium","version":"1.4.42","name":"Polydium","breaks":{"gpu_booster":"*","sodium":"<0.8.12-beta.1"},"conflicts":{"vulkanmod":"*"},"depends":{"minecraft":"1.21.11","fabric-api":"*","oneconfigv1":">=1.11.2"}}"#);
        let sodium_new = m(r#"{"id":"sodium","version":"0.8.15+mc1.21.11","name":"Sodium","breaks":{"vulkanmod":"*","iris":"<=1.10.7"}}"#);
        let sodium_old = m(r#"{"id":"sodium","version":"0.8.11+mc1.21.11","name":"Sodium"}"#);
        let iris_old = m(r#"{"id":"iris","version":"1.10.7","name":"Iris"}"#);
        let fapi = m(r#"{"id":"fabric-api","version":"0.141.7","provides":["fabric"]}"#);
        let oneconfig = m(r#"{"id":"oneconfig","version":"1.11.2","provides":["oneconfigv1"]}"#);

        let ok = check(&[polydium.clone(), sodium_new.clone(), fapi.clone(), oneconfig.clone()]);
        assert!(ok.errors.is_empty(), "{:?}", ok.errors);
        assert!(ok.missing.is_empty(), "provides satisfies oneconfigv1: {:?}", ok.missing);

        let bad = check(&[polydium.clone(), sodium_old, fapi.clone(), oneconfig.clone()]);
        assert_eq!(bad.errors, vec!["Polydium does not work with Sodium 0.8.11+mc1.21.11".to_string()]);

        let iris = check(&[sodium_new, iris_old]);
        assert_eq!(iris.errors.len(), 1);

        let missing = check(&[polydium]);
        assert!(missing.missing.iter().any(|(id, by)| id == "fabric-api" && by == "Polydium"));
        assert!(!missing.missing.iter().any(|(id, _)| id == "minecraft"));
    }

    #[test]
    fn tolerant_parsing_and_jar_reading() {
        let raw = b"{\"id\":\"x\",\"version\":\"1\",\"description\":\"line one\nline two\"}";
        assert_eq!(parse_mod_json(raw).unwrap().id, "x");

        // A jar with a nested jar.
        let inner = {
            let mut buf = Vec::new();
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            z.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut z, br#"{"id":"inner-lib","version":"2.0"}"#).unwrap();
            z.finish().unwrap();
            buf
        };
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("outer.jar");
        {
            let f = std::fs::File::create(&p).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("fabric.mod.json", o).unwrap();
            std::io::Write::write_all(&mut z, br#"{"id":"outer","version":"1.0","depends":{"inner-lib":">=2"}}"#).unwrap();
            z.start_file("META-INF/jars/inner.jar", o).unwrap();
            std::io::Write::write_all(&mut z, &inner).unwrap();
            z.finish().unwrap();
        }
        let info = read_jar(&p).unwrap();
        assert_eq!(info.file, "outer.jar");
        assert_eq!(info.nested[0].id, "inner-lib");
        assert!(check(&[info]).missing.is_empty());
        assert!(read_jar(&dir.path().join("missing.jar")).is_none());
    }
}
