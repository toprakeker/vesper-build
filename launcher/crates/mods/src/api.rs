//! Modrinth v2 API. Only what Vesper needs; batch endpoints wherever they exist.

use crate::{ContentKind, ModsError, Result, Target};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use vesper_core::http::Http;

pub const API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hashes {
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionFile {
    pub hashes: Hashes,
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyType {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub file_name: Option<String>,
    pub dependency_type: DependencyType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    pub version_number: String,
    /// release / beta / alpha
    pub version_type: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub files: Vec<VersionFile>,
}

impl Version {
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files.iter().find(|f| f.primary).or_else(|| self.files.first())
    }

    pub fn fits(&self, target: &Target, kind: ContentKind) -> bool {
        let game_ok = self.game_versions.iter().any(|g| g == &target.game_version);
        let loaders = target.loaders_for(kind);
        let loader_ok = match kind {
            // Shader packs and resource packs are loader-agnostic enough; mods must match.
            ContentKind::Mod => self.loaders.iter().any(|l| loaders.contains(l)),
            _ => true,
        };
        game_ok && loader_ok
    }

    fn type_rank(&self) -> u8 {
        match self.version_type.as_str() {
            "release" => 0,
            "beta" => 1,
            _ => 2,
        }
    }
}

/// Newest compatible version, preferring releases, then betas, then alphas.
pub fn pick_version<'a>(versions: &'a [Version], target: &Target, kind: ContentKind) -> Option<&'a Version> {
    let mut fitting: Vec<&Version> = versions.iter().filter(|v| v.fits(target, kind)).collect();
    // Newest first (RFC 3339 strings sort chronologically).
    fitting.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    let best_rank = fitting.iter().map(|v| v.type_rank()).min()?;
    fitting.into_iter().find(|v| v.type_rank() == best_rank)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub project_type: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub project_type: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    #[serde(default)]
    pub offset: u32,
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub total_hits: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub query: String,
    pub kind: ContentKind,
    pub target: Target,
    pub offset: u32,
    pub limit: u32,
    /// relevance / downloads / follows / newest / updated
    pub index: String,
}

impl SearchQuery {
    pub fn facets(&self) -> String {
        let mut f: Vec<Vec<String>> = vec![
            vec![format!("project_type:{}", self.kind.project_type())],
            vec![format!("versions:{}", self.target.game_version)],
        ];
        if self.kind == ContentKind::Mod {
            f.push(vec![format!("categories:{}", self.target.loader)]);
        }
        serde_json::to_string(&f).unwrap_or_default()
    }

    pub fn url(&self) -> String {
        format!(
            "{API}/search?query={}&facets={}&index={}&offset={}&limit={}",
            enc(&self.query),
            enc(&self.facets()),
            enc(if self.index.is_empty() { "relevance" } else { &self.index }),
            self.offset,
            self.limit.clamp(1, 100)
        )
    }
}

/// Percent-encoding for query values.
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What the resolver and installer need from Modrinth. Implemented by [`ModrinthClient`] and by
/// recorded fixtures in tests.
pub trait ModrinthApi: Sync {
    /// Versions of a project that match the target (already filtered server-side where possible).
    fn project_versions(&self, project: &str, kind: ContentKind, target: &Target) -> Result<Vec<Version>>;
    fn versions(&self, ids: &[String]) -> Result<Vec<Version>>;
    fn projects(&self, ids: &[String]) -> Result<Vec<Project>>;
    /// sha1 -> version (files Modrinth knows).
    fn versions_by_hash(&self, sha1s: &[String]) -> Result<HashMap<String, Version>>;
    /// sha1 -> newest compatible version.
    fn updates_by_hash(&self, sha1s: &[String], target: &Target) -> Result<HashMap<String, Version>>;
    fn search(&self, q: &SearchQuery) -> Result<SearchResult>;
    /// Single project by id or slug.
    fn project(&self, id_or_slug: &str) -> Result<Project> {
        self.projects(&[id_or_slug.to_owned()])?
            .into_iter()
            .next()
            .ok_or_else(|| ModsError::Other(format!("project {id_or_slug} not found")))
    }
}

pub struct ModrinthClient<H: Http> {
    pub http: H,
    pub base: String,
}

impl<H: Http> ModrinthClient<H> {
    pub fn new(http: H) -> Self {
        Self { http, base: API.into() }
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T> {
        let b = self.http.get(url)?;
        serde_json::from_slice(&b).map_err(|e| ModsError::Parse(format!("{url}: {e}")))
    }

    fn post_json<T: for<'de> Deserialize<'de>>(&self, url: &str, body: serde_json::Value) -> Result<T> {
        let b = self.http.post_json(url, &body)?;
        serde_json::from_slice(&b).map_err(|e| ModsError::Parse(format!("{url}: {e}")))
    }
}

fn json_list(items: &[String]) -> String {
    enc(&serde_json::to_string(items).unwrap_or_default())
}

impl<H: Http> ModrinthApi for ModrinthClient<H> {
    fn project_versions(&self, project: &str, kind: ContentKind, target: &Target) -> Result<Vec<Version>> {
        let mut url = format!("{}/project/{}/version?game_versions={}", self.base, enc(project), json_list(&[target.game_version.clone()]));
        if kind == ContentKind::Mod {
            url.push_str(&format!("&loaders={}", json_list(&target.loaders_for(kind))));
        }
        self.get_json(&url)
    }

    fn versions(&self, ids: &[String]) -> Result<Vec<Version>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let mut v: Vec<Version> = self.get_json(&format!("{}/versions?ids={}", self.base, json_list(chunk)))?;
            out.append(&mut v);
        }
        Ok(out)
    }

    fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
        if ids.len() == 1 {
            // Single lookups go through /project/{id|slug} so slugs work too.
            return match self.get_json::<Project>(&format!("{}/project/{}", self.base, enc(&ids[0]))) {
                Ok(p) => Ok(vec![p]),
                Err(ModsError::Core(e)) if e.is_not_found() => Ok(Vec::new()),
                Err(e) => Err(e),
            };
        }
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let mut v: Vec<Project> = self.get_json(&format!("{}/projects?ids={}", self.base, json_list(chunk)))?;
            out.append(&mut v);
        }
        Ok(out)
    }

    fn versions_by_hash(&self, sha1s: &[String]) -> Result<HashMap<String, Version>> {
        if sha1s.is_empty() {
            return Ok(HashMap::new());
        }
        self.post_json(
            &format!("{}/version_files", self.base),
            serde_json::json!({ "hashes": sha1s, "algorithm": "sha1" }),
        )
    }

    fn updates_by_hash(&self, sha1s: &[String], target: &Target) -> Result<HashMap<String, Version>> {
        if sha1s.is_empty() {
            return Ok(HashMap::new());
        }
        self.post_json(
            &format!("{}/version_files/update", self.base),
            serde_json::json!({
                "hashes": sha1s,
                "algorithm": "sha1",
                "loaders": [target.loader],
                "game_versions": [target.game_version],
            }),
        )
    }

    fn search(&self, q: &SearchQuery) -> Result<SearchResult> {
        self.get_json(&q.url())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: &str, kind: &str, date: &str, game: &str) -> Version {
        Version {
            id: id.into(),
            project_id: "p".into(),
            name: id.into(),
            version_number: id.into(),
            version_type: kind.into(),
            game_versions: vec![game.into()],
            loaders: vec!["fabric".into()],
            date_published: date.into(),
            dependencies: vec![],
            files: vec![],
        }
    }

    #[test]
    fn picks_newest_release_over_newer_beta() {
        let t = Target::fabric("1.21.11");
        let vs = vec![
            v("beta-new", "beta", "2026-12-01T00:00:00Z", "1.21.11"),
            v("rel-old", "release", "2026-10-01T00:00:00Z", "1.21.11"),
            v("rel-new", "release", "2026-11-01T00:00:00Z", "1.21.11"),
            v("rel-other-game", "release", "2026-12-05T00:00:00Z", "1.21.10"),
        ];
        assert_eq!(pick_version(&vs, &t, ContentKind::Mod).unwrap().id, "rel-new");
        // Only betas: newest beta.
        let only_beta = vec![v("b1", "beta", "2026-01-01", "1.21.11"), v("b2", "beta", "2026-02-01", "1.21.11")];
        assert_eq!(pick_version(&only_beta, &t, ContentKind::Mod).unwrap().id, "b2");
        assert!(pick_version(&[], &t, ContentKind::Mod).is_none());
    }

    #[test]
    fn search_url() {
        let q = SearchQuery {
            query: "low fire".into(),
            kind: ContentKind::ResourcePack,
            target: Target::fabric("1.21.11"),
            offset: 20,
            limit: 20,
            index: String::new(),
        };
        let u = q.url();
        assert!(u.starts_with("https://api.modrinth.com/v2/search?query=low%20fire&facets="));
        assert!(u.contains("project_type%3Aresourcepack"));
        assert!(!u.contains("categories"), "resource packs are not filtered by loader");
        assert!(u.ends_with("&index=relevance&offset=20&limit=20"));
    }

    #[test]
    fn parses_recorded_versions() {
        let raw = include_str!("../tests/fixtures/modrinth/project_versions/YL57xq9U.json");
        let vs: Vec<Version> = serde_json::from_str(raw).unwrap();
        let iris = pick_version(&vs, &Target::fabric("1.21.11"), ContentKind::Mod).unwrap();
        assert!(iris.dependencies.iter().any(|d| d.dependency_type == DependencyType::Required && d.version_id.is_some()));
        assert!(iris.primary_file().unwrap().hashes.sha512.len() == 128);
    }
}
