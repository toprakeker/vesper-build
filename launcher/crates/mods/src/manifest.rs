//! `vesper-content.json`: every file Vesper put into an instance (or found there), with its
//! Modrinth ids, hashes, and whether the user asked for it (explicit) or it came in as a dependency.

use crate::ContentKind;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use vesper_core::paths::InstanceDirs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Modrinth,
    /// A jar the user dropped in by hand (matched to Modrinth by hash when possible).
    Manual,
    /// The Vesper client mod shipped with the launcher.
    Vesper,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Entry {
    /// Modrinth project id; `file:<name>` for files Modrinth does not know.
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub version_number: String,
    pub kind: ContentKind,
    /// File name without the `.disabled` suffix.
    pub file_name: String,
    pub sha1: String,
    pub sha512: String,
    pub url: String,
    pub size: u64,
    pub explicit: bool,
    pub source: Source,
    /// Project ids this version requires.
    pub requires: Vec<String>,
    /// Project ids this version declares incompatible.
    pub incompatible: Vec<String>,
    pub icon_url: Option<String>,
    pub description: String,
    pub installed_at: i64,
}

impl Entry {
    pub fn is_modrinth(&self) -> bool {
        !self.project_id.starts_with("file:")
    }

    /// Where the file lives: `<game>/<folder>/<name>` or the same with `.disabled`.
    pub fn path(&self, inst: &InstanceDirs) -> PathBuf {
        let base = inst.game().join(self.kind.folder()).join(&self.file_name);
        if base.exists() {
            return base;
        }
        let disabled = disabled_path(&base);
        if disabled.exists() { disabled } else { base }
    }

    pub fn enabled(&self, inst: &InstanceDirs) -> bool {
        inst.game().join(self.kind.folder()).join(&self.file_name).exists()
    }
}

pub fn disabled_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".disabled");
    PathBuf::from(s)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub format: u32,
    pub entries: Vec<Entry>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self { format: 1, entries: Vec::new() }
    }
}

impl Manifest {
    pub fn load(path: &Path) -> Manifest {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> vesper_core::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| vesper_core::Error::Other(e.to_string()))?;
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| vesper_core::Error::io(p.display(), e))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| vesper_core::Error::io(tmp.display(), e))?;
        vesper_core::download::replace_file(&tmp, path)
    }

    pub fn get(&self, project_id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.project_id == project_id)
    }

    pub fn by_sha1(&self, sha1: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.sha1.eq_ignore_ascii_case(sha1))
    }

    pub fn by_file(&self, kind: ContentKind, file_name: &str) -> Option<&Entry> {
        let base = file_name.strip_suffix(".disabled").unwrap_or(file_name);
        self.entries.iter().find(|e| e.kind == kind && e.file_name == base)
    }

    /// Insert or replace (same project id). Keeps `explicit` if either side is explicit.
    pub fn upsert(&mut self, mut entry: Entry) {
        if let Some(old) = self.entries.iter_mut().find(|e| e.project_id == entry.project_id) {
            entry.explicit |= old.explicit;
            *old = entry;
        } else {
            self.entries.push(entry);
        }
        self.entries.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    }

    pub fn remove(&mut self, project_id: &str) -> Option<Entry> {
        let i = self.entries.iter().position(|e| e.project_id == project_id)?;
        Some(self.entries.remove(i))
    }

    /// Projects still needed: everything reachable from explicit entries through `requires`.
    pub fn reachable(&self) -> HashSet<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack: Vec<&str> = self
            .entries
            .iter()
            .filter(|e| e.explicit || e.source != Source::Modrinth)
            .map(|e| e.project_id.as_str())
            .collect();
        while let Some(p) = stack.pop() {
            if !seen.insert(p.to_owned()) {
                continue;
            }
            if let Some(e) = self.get(p) {
                stack.extend(e.requires.iter().map(String::as_str));
            }
        }
        seen
    }

    /// Auto-installed dependencies nothing needs any more.
    pub fn orphans(&self) -> Vec<&Entry> {
        let keep = self.reachable();
        self.entries.iter().filter(|e| !keep.contains(&e.project_id)).collect()
    }

    /// Who (by title) requires `project_id`.
    pub fn dependents(&self, project_id: &str) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.requires.iter().any(|r| r == project_id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, explicit: bool, requires: &[&str]) -> Entry {
        Entry {
            project_id: id.into(),
            title: id.into(),
            explicit,
            requires: requires.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn orphans_after_removal() {
        // a -> lib, b -> lib -> core; removing a keeps lib (b needs it), removing b too orphans lib + core.
        let mut m = Manifest::default();
        for x in [e("a", true, &["lib"]), e("b", true, &["lib"]), e("lib", false, &["core"]), e("core", false, &[]), e("stray", false, &[])] {
            m.upsert(x);
        }
        assert_eq!(m.orphans().iter().map(|e| e.project_id.as_str()).collect::<Vec<_>>(), vec!["stray"]);
        m.remove("stray");
        m.remove("a");
        assert!(m.orphans().is_empty());
        m.remove("b");
        let mut o: Vec<_> = m.orphans().iter().map(|e| e.project_id.clone()).collect();
        o.sort();
        assert_eq!(o, vec!["core", "lib"]);
        assert_eq!(m.dependents("core").len(), 1);
    }

    #[test]
    fn upsert_keeps_explicit_and_roundtrips() {
        let mut m = Manifest::default();
        m.upsert(e("x", true, &[]));
        m.upsert(Entry { version_id: "v2".into(), ..e("x", false, &[]) });
        assert!(m.get("x").unwrap().explicit);
        assert_eq!(m.get("x").unwrap().version_id, "v2");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.json");
        m.save(&p).unwrap();
        assert_eq!(Manifest::load(&p), m);
        assert_eq!(Manifest::load(&dir.path().join("none.json")), Manifest::default());
    }

    #[test]
    fn manual_files_are_never_orphans() {
        let mut m = Manifest::default();
        m.upsert(Entry { source: Source::Manual, ..e("file:x.jar", false, &[]) });
        assert!(m.orphans().is_empty());
    }
}
