//! Dependency resolution against Modrinth metadata.
//!
//! Breadth-first over the dependency graph, one batch of API calls per layer:
//! - required deps are installed recursively: the pinned `version_id` when the dependency names one
//!   (falling back to the newest compatible version when the pin does not fit the instance), otherwise
//!   the newest compatible version of `project_id` (release > beta > alpha);
//! - anything already in the instance (by project, including manual jars matched by hash) satisfies
//!   a dependency and is not touched;
//! - optional deps are offered (the caller passes back the ones the user ticked);
//! - `incompatible` declarations in either direction (planned vs planned, planned vs installed) make
//!   the plan refuse to install; two different pinned versions of one project do too.
//!
//! The jar-level check (`fabric.mod.json` breaks/conflicts) runs after download, in [`crate::apply`].

use crate::api::{DependencyType, ModrinthApi, Project, Version, pick_version};
use crate::manifest::{Entry, Manifest};
use crate::{ContentKind, ModsError, Result, Target};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub project_id: String,
    /// Install exactly this version (version picker / update); `None` = newest compatible.
    pub version_id: Option<String>,
}

impl Request {
    pub fn project(id: &str) -> Self {
        Self { project_id: id.into(), version_id: None }
    }
    pub fn version(project: &str, version: &str) -> Self {
        Self { project_id: project.into(), version_id: Some(version.into()) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedInstall {
    pub version: Version,
    pub project: Option<Project>,
    pub kind: ContentKind,
    pub explicit: bool,
    /// Titles of the planned/installed projects that need this one.
    pub required_by: Vec<String>,
    /// Project ids this version requires.
    pub requires: Vec<String>,
    pub incompatible: Vec<String>,
    /// Existing entry this install replaces (update / version change).
    pub replaces: Option<Entry>,
}

impl PlannedInstall {
    pub fn title(&self) -> String {
        self.project.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| self.version.project_id.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalOffer {
    pub project_id: String,
    pub title: String,
    pub wanted_by: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub installs: Vec<PlannedInstall>,
    /// (project title, reason) for requests/deps that needed nothing.
    pub satisfied: Vec<(String, String)>,
    pub optional: Vec<OptionalOffer>,
    pub warnings: Vec<String>,
    /// Non-empty = do not install.
    pub conflicts: Vec<String>,
}

impl Plan {
    pub fn ok(&self) -> bool {
        self.conflicts.is_empty()
    }
    pub fn is_noop(&self) -> bool {
        self.installs.is_empty()
    }
}

#[derive(Debug, Clone)]
struct Pending {
    project_id: Option<String>,
    version_id: Option<String>,
    explicit: bool,
    required_by: Option<String>,
}

struct Constraint {
    from_title: String,
    from_project: String,
    project: Option<String>,
    version: Option<String>,
}

const CONCURRENCY: usize = 4;

/// Fetch newest-compatible candidates for several projects, 4 at a time.
pub fn fetch_versions(
    api: &dyn ModrinthApi,
    projects: &[(String, ContentKind)],
    target: &Target,
) -> Result<HashMap<String, Vec<Version>>> {
    let mut out = HashMap::new();
    for chunk in projects.chunks(CONCURRENCY) {
        let results: Vec<(String, Result<Vec<Version>>)> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(p, k)| {
                    let p = p.clone();
                    let k = *k;
                    s.spawn(move || {
                        let r = api.project_versions(&p, k, target);
                        (p, r)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().expect("resolver thread panicked")).collect()
        });
        for (p, r) in results {
            out.insert(p, r?);
        }
    }
    Ok(out)
}

pub fn resolve(
    api: &dyn ModrinthApi,
    target: &Target,
    manifest: &Manifest,
    requests: &[Request],
    accept_optional: &HashSet<String>,
) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut planned: BTreeMap<String, usize> = BTreeMap::new(); // project id -> index in plan.installs
    let mut projects: HashMap<String, Project> = HashMap::new();
    let mut constraints: Vec<Constraint> = Vec::new();
    let mut offered: HashSet<String> = HashSet::new();

    let mut queue: Vec<Pending> = requests
        .iter()
        .map(|r| Pending { project_id: Some(r.project_id.clone()), version_id: r.version_id.clone(), explicit: true, required_by: None })
        .collect();

    let mut guard = 0;
    while !queue.is_empty() {
        guard += 1;
        if guard > 64 {
            return Err(ModsError::Other("dependency chain too deep (cycle?)".into()));
        }
        let layer = std::mem::take(&mut queue);

        // 1. Pinned versions in one batch.
        let pinned_ids: Vec<String> = {
            let mut v: Vec<String> = layer.iter().filter_map(|p| p.version_id.clone()).collect();
            v.sort();
            v.dedup();
            v
        };
        let pinned: HashMap<String, Version> =
            if pinned_ids.is_empty() { HashMap::new() } else { api.versions(&pinned_ids)?.into_iter().map(|v| (v.id.clone(), v)).collect() };

        // 2. Project metadata (title, icon, type) for everything new in this layer, one batch.
        let mut want: Vec<String> = layer
            .iter()
            .filter_map(|p| p.project_id.clone().or_else(|| p.version_id.as_ref().and_then(|v| pinned.get(v)).map(|v| v.project_id.clone())))
            .filter(|p| !projects.contains_key(p))
            .collect();
        want.sort();
        want.dedup();
        if !want.is_empty() {
            let fetched = if want.len() == 1 { api.project(&want[0]).map(|p| vec![p]).unwrap_or_default() } else { api.projects(&want)? };
            for p in fetched {
                // Requests may use slugs; index by both.
                projects.insert(p.slug.clone(), p.clone());
                projects.insert(p.id.clone(), p);
            }
        }
        let canonical = |id: &str, projects: &HashMap<String, Project>| projects.get(id).map(|p| p.id.clone()).unwrap_or_else(|| id.to_owned());
        let kind_of = |id: &str, projects: &HashMap<String, Project>| {
            projects.get(id).map(|p| ContentKind::from_project_type(&p.project_type)).unwrap_or(ContentKind::Mod)
        };

        // 3. Candidate lists for unpinned projects (and pins that do not fit), 4 in parallel.
        let mut need_lists: Vec<(String, ContentKind)> = Vec::new();
        for p in &layer {
            let pin_fits = p.version_id.as_ref().and_then(|v| pinned.get(v)).is_some_and(|v| {
                let pid = v.project_id.clone();
                v.fits(target, kind_of(&pid, &projects))
            });
            if !pin_fits {
                let pid = p
                    .project_id
                    .clone()
                    .map(|id| canonical(&id, &projects))
                    .or_else(|| p.version_id.as_ref().and_then(|v| pinned.get(v)).map(|v| v.project_id.clone()));
                if let Some(pid) = pid {
                    if !planned.contains_key(&pid) && !need_lists.iter().any(|(x, _)| x == &pid) {
                        let installed_dep = !p.explicit && manifest.get(&pid).is_some();
                        if !installed_dep {
                            need_lists.push((pid.clone(), kind_of(&pid, &projects)));
                        }
                    }
                }
            }
        }
        let lists = fetch_versions(api, &need_lists, target)?;

        // 4. Decide each pending item.
        for p in layer {
            let pinned_v = p.version_id.as_ref().and_then(|v| pinned.get(v));
            let Some(pid) = p
                .project_id
                .clone()
                .map(|id| canonical(&id, &projects))
                .or_else(|| pinned_v.map(|v| v.project_id.clone()))
            else {
                plan.warnings.push(format!("A dependency of {} points to an unknown version and was skipped.", p.required_by.clone().unwrap_or_default()));
                continue;
            };
            let kind = kind_of(&pid, &projects);
            let title = projects.get(&pid).map(|x| x.title.clone()).unwrap_or_else(|| pid.clone());

            // Already planned in this run.
            if let Some(&i) = planned.get(&pid) {
                let conflict = {
                    let existing = &plan.installs[i];
                    match &p.version_id {
                        Some(want) if want != &existing.version.id && pinned_v.is_some_and(|v| v.fits(target, kind)) && !existing.explicit => {
                            Some(format!(
                                "{} needs {title} {} but another mod needs {title} {}.",
                                p.required_by.clone().unwrap_or_else(|| "You".into()),
                                pinned_v.map(|v| v.version_number.clone()).unwrap_or_else(|| want.clone()),
                                existing.version.version_number
                            ))
                        }
                        _ => None,
                    }
                };
                if let Some(c) = conflict {
                    plan.conflicts.push(c);
                }
                if let Some(by) = &p.required_by {
                    let existing = &mut plan.installs[i];
                    if !existing.required_by.contains(by) {
                        existing.required_by.push(by.clone());
                    }
                }
                continue;
            }

            // Already in the instance.
            if let Some(installed) = manifest.get(&pid) {
                if !p.explicit {
                    if let Some(v) = pinned_v {
                        if v.id != installed.version_id {
                            plan.warnings.push(format!(
                                "{} asks for {title} {}; keeping the installed {}.",
                                p.required_by.clone().unwrap_or_default(),
                                v.version_number,
                                installed.version_number
                            ));
                        }
                    }
                    plan.satisfied.push((title.clone(), "already installed".into()));
                    continue;
                }
                let chosen = match pinned_v {
                    Some(v) => Some(v.clone()),
                    None => lists.get(&pid).and_then(|l| pick_version(l, target, kind)).cloned(),
                };
                match chosen {
                    Some(v) if v.id == installed.version_id => {
                        plan.satisfied.push((title.clone(), "already installed".into()));
                        continue;
                    }
                    Some(v) => {
                        push_install(&mut plan, &mut planned, &mut queue, &mut constraints, &mut offered, manifest, accept_optional, &projects, v, kind, true, None, Some(installed.clone()));
                        continue;
                    }
                    None => {
                        plan.satisfied.push((title.clone(), "installed; no other compatible version".into()));
                        continue;
                    }
                }
            }

            // New install: pinned (if it fits) or newest compatible.
            let chosen = match pinned_v {
                Some(v) if v.fits(target, kind) => Some(v.clone()),
                Some(v) => {
                    let alt = lists.get(&pid).and_then(|l| pick_version(l, target, kind)).cloned();
                    if alt.is_some() {
                        plan.warnings.push(format!(
                            "{title} {} does not support Minecraft {}; using the newest version that does.",
                            v.version_number, target.game_version
                        ));
                    }
                    alt
                }
                None => lists.get(&pid).and_then(|l| pick_version(l, target, kind)).cloned(),
            };
            match chosen {
                Some(v) => push_install(&mut plan, &mut planned, &mut queue, &mut constraints, &mut offered, manifest, accept_optional, &projects, v, kind, p.explicit, p.required_by.clone(), None),
                None => plan.conflicts.push(match &p.required_by {
                    Some(by) => format!("{by} needs {title}, which has no version for Minecraft {} ({}).", target.game_version, target.loader),
                    None => format!("{title} has no version for Minecraft {} ({}).", target.game_version, target.loader),
                }),
            }
        }
    }

    // 5. Incompatibilities, both directions.
    let replaced: HashSet<String> = plan.installs.iter().filter_map(|i| i.replaces.as_ref().map(|e| e.project_id.clone())).collect();
    let present = |project: &str, version: Option<&str>| -> Option<String> {
        if let Some(&i) = planned.get(project) {
            let inst = &plan.installs[i];
            if version.is_none_or(|v| v == inst.version.id) {
                return Some(inst.title());
            }
        }
        if let Some(e) = manifest.get(project) {
            if !replaced.contains(project) && version.is_none_or(|v| v == e.version_id) {
                return Some(e.title.clone());
            }
        }
        None
    };
    let mut conflicts = Vec::new();
    for c in &constraints {
        let other = match (&c.project, &c.version) {
            (Some(p), v) => present(p, v.as_deref()),
            (None, Some(v)) => {
                // Version-only incompatibility: match against everything by version id.
                plan.installs
                    .iter()
                    .find(|i| &i.version.id == v)
                    .map(|i| i.title())
                    .or_else(|| manifest.entries.iter().find(|e| &e.version_id == v).map(|e| e.title.clone()))
            }
            (None, None) => None,
        };
        if let Some(other) = other {
            if other != c.from_title && c.project.as_deref() != Some(c.from_project.as_str()) {
                conflicts.push(format!("{} is incompatible with {other}.", c.from_title));
            }
        }
    }
    for e in &manifest.entries {
        if replaced.contains(&e.project_id) {
            continue;
        }
        for bad in &e.incompatible {
            if let Some(&i) = planned.get(bad) {
                conflicts.push(format!("{} (installed) is incompatible with {}.", e.title, plan.installs[i].title()));
            }
        }
    }
    conflicts.sort();
    conflicts.dedup();
    plan.conflicts.extend(conflicts);
    plan.optional.retain(|o| !planned.contains_key(&o.project_id) && manifest.get(&o.project_id).is_none());
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
fn push_install(
    plan: &mut Plan,
    planned: &mut BTreeMap<String, usize>,
    queue: &mut Vec<Pending>,
    constraints: &mut Vec<Constraint>,
    offered: &mut HashSet<String>,
    manifest: &Manifest,
    accept_optional: &HashSet<String>,
    projects: &HashMap<String, Project>,
    v: Version,
    kind: ContentKind,
    explicit: bool,
    required_by: Option<String>,
    replaces: Option<Entry>,
) {
    let pid = v.project_id.clone();
    let title = projects.get(&pid).map(|p| p.title.clone()).unwrap_or_else(|| pid.clone());
    let mut requires = Vec::new();
    let mut incompatible = Vec::new();
    for d in &v.dependencies {
        match d.dependency_type {
            DependencyType::Required => {
                if let Some(p) = &d.project_id {
                    requires.push(p.clone());
                }
                if d.project_id.is_some() || d.version_id.is_some() {
                    queue.push(Pending {
                        project_id: d.project_id.clone(),
                        version_id: d.version_id.clone(),
                        explicit: false,
                        required_by: Some(title.clone()),
                    });
                }
            }
            DependencyType::Optional => {
                let Some(p) = &d.project_id else { continue };
                if accept_optional.contains(p) {
                    queue.push(Pending { project_id: Some(p.clone()), version_id: None, explicit: true, required_by: Some(title.clone()) });
                } else if manifest.get(p).is_none() && offered.insert(p.clone()) {
                    plan.optional.push(OptionalOffer {
                        project_id: p.clone(),
                        title: projects.get(p).map(|x| x.title.clone()).unwrap_or_else(|| p.clone()),
                        wanted_by: title.clone(),
                    });
                }
            }
            DependencyType::Incompatible => {
                if let Some(p) = &d.project_id {
                    incompatible.push(p.clone());
                }
                constraints.push(Constraint {
                    from_title: title.clone(),
                    from_project: pid.clone(),
                    project: d.project_id.clone(),
                    version: d.version_id.clone(),
                });
            }
            DependencyType::Embedded => {}
        }
    }
    planned.insert(pid, plan.installs.len());
    plan.installs.push(PlannedInstall {
        project: projects.get(&v.project_id).cloned(),
        version: v,
        kind,
        explicit,
        required_by: required_by.into_iter().collect(),
        requires,
        incompatible,
        replaces,
    });
}

/// Fills in optional-offer titles with one batch call (offers are created before their project
/// metadata is known).
pub fn name_offers(api: &dyn ModrinthApi, plan: &mut Plan) {
    let ids: Vec<String> = plan.optional.iter().filter(|o| o.title == o.project_id).map(|o| o.project_id.clone()).collect();
    if ids.is_empty() {
        return;
    }
    if let Ok(ps) = if ids.len() == 1 { api.project(&ids[0]).map(|p| vec![p]) } else { api.projects(&ids) } {
        for o in &mut plan.optional {
            if let Some(p) = ps.iter().find(|p| p.id == o.project_id) {
                o.title = p.title.clone();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::{Dependency, Hashes, SearchQuery, SearchResult, VersionFile};
    use crate::manifest::Source;
    use std::sync::Mutex;

    /// Recorded Modrinth responses (tests/fixtures/modrinth) plus synthetic projects.
    #[derive(Default)]
    pub struct FixtureApi {
        pub versions: HashMap<String, Vec<Version>>, // project -> versions
        pub projects: HashMap<String, Project>,
        pub calls: Mutex<Vec<String>>,
    }

    impl FixtureApi {
        pub fn recorded() -> Self {
            let mut api = FixtureApi::default();
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modrinth");
            for e in std::fs::read_dir(dir.join("project_versions")).unwrap().flatten() {
                let vs: Vec<Version> = serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap();
                let pid = e.path().file_stem().unwrap().to_string_lossy().into_owned();
                api.versions.insert(pid, vs);
            }
            for e in std::fs::read_dir(dir.join("version")).unwrap().flatten() {
                let v: Version = serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap();
                let list = api.versions.entry(v.project_id.clone()).or_default();
                if !list.iter().any(|x| x.id == v.id) {
                    list.push(v);
                }
            }
            for (id, slug, title) in [
                ("P7dR8mSH", "fabric-api", "Fabric API"),
                ("eHe8QhtD", "polycompose", "PolyCompose"),
                ("Ha28R6CL", "fabric-language-kotlin", "Fabric Language Kotlin"),
                ("AibBIVmj", "oneconfig", "OneConfig"),
                ("AANobbMI", "sodium", "Sodium"),
                ("YL57xq9U", "iris", "Iris Shaders"),
                ("hbSfT032", "polydium", "Polydium"),
                ("mOgUt4GM", "modmenu", "Mod Menu"),
                ("w7ThoJFB", "zoomify", "Zoomify"),
            ] {
                api.add_project(id, slug, title, "mod");
            }
            api
        }

        pub fn add_project(&mut self, id: &str, slug: &str, title: &str, ty: &str) {
            self.projects.insert(
                id.into(),
                Project {
                    id: id.into(),
                    slug: slug.into(),
                    title: title.into(),
                    description: String::new(),
                    project_type: ty.into(),
                    icon_url: None,
                    downloads: 0,
                    categories: vec![],
                    game_versions: vec![],
                    loaders: vec![],
                },
            );
        }

        pub fn add_version(&mut self, project: &str, id: &str, number: &str, date: &str, deps: Vec<Dependency>) -> Version {
            let v = Version {
                id: id.into(),
                project_id: project.into(),
                name: number.into(),
                version_number: number.into(),
                version_type: "release".into(),
                game_versions: vec!["1.21.11".into()],
                loaders: vec!["fabric".into()],
                date_published: date.into(),
                dependencies: deps,
                files: vec![VersionFile {
                    hashes: Hashes { sha1: format!("{id}-sha1"), sha512: format!("{id}-sha512") },
                    url: format!("https://cdn.example/{id}.jar"),
                    filename: format!("{project}-{number}.jar"),
                    primary: true,
                    size: 10,
                }],
            };
            self.versions.entry(project.into()).or_default().push(v.clone());
            v
        }

        fn find_project(&self, id: &str) -> Option<&Project> {
            self.projects.get(id).or_else(|| self.projects.values().find(|p| p.slug == id))
        }
    }

    pub fn dep(t: DependencyType, project: Option<&str>, version: Option<&str>) -> Dependency {
        Dependency { project_id: project.map(Into::into), version_id: version.map(Into::into), file_name: None, dependency_type: t }
    }

    impl ModrinthApi for FixtureApi {
        fn project_versions(&self, project: &str, kind: ContentKind, target: &Target) -> Result<Vec<Version>> {
            self.calls.lock().unwrap().push(format!("versions:{project}"));
            let id = self.find_project(project).map(|p| p.id.clone()).unwrap_or_else(|| project.to_owned());
            Ok(self.versions.get(&id).cloned().unwrap_or_default().into_iter().filter(|v| v.fits(target, kind)).collect())
        }
        fn versions(&self, ids: &[String]) -> Result<Vec<Version>> {
            self.calls.lock().unwrap().push(format!("batch-versions:{}", ids.len()));
            Ok(self.versions.values().flatten().filter(|v| ids.contains(&v.id)).cloned().collect())
        }
        fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
            Ok(ids.iter().filter_map(|i| self.find_project(i).cloned()).collect())
        }
        fn versions_by_hash(&self, sha1s: &[String]) -> Result<HashMap<String, Version>> {
            let mut out = HashMap::new();
            for v in self.versions.values().flatten() {
                for f in &v.files {
                    if sha1s.contains(&f.hashes.sha1) {
                        out.insert(f.hashes.sha1.clone(), v.clone());
                    }
                }
            }
            Ok(out)
        }
        fn updates_by_hash(&self, sha1s: &[String], target: &Target) -> Result<HashMap<String, Version>> {
            let by_hash = self.versions_by_hash(sha1s)?;
            Ok(by_hash
                .into_iter()
                .filter_map(|(h, v)| {
                    let list = self.versions.get(&v.project_id)?;
                    pick_version(list, target, ContentKind::Mod).map(|n| (h, n.clone()))
                })
                .collect())
        }
        fn search(&self, _q: &SearchQuery) -> Result<SearchResult> {
            Ok(SearchResult { hits: vec![], offset: 0, limit: 0, total_hits: 0 })
        }
    }

    fn t() -> Target {
        Target::fabric("1.21.11")
    }

    fn ids(plan: &Plan) -> Vec<String> {
        let mut v: Vec<String> = plan.installs.iter().map(|i| i.version.project_id.clone()).collect();
        v.sort();
        v
    }

    fn installed(pid: &str, version: &str, title: &str) -> Entry {
        Entry { project_id: pid.into(), version_id: version.into(), title: title.into(), explicit: true, source: Source::Modrinth, ..Default::default() }
    }

    #[test]
    fn default_template_from_recorded_metadata() {
        // Fabric API + PolyCompose: PolyCompose requires Fabric Language Kotlin and Fabric API.
        let api = FixtureApi::recorded();
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("fabric-api"), Request::project("polycompose")], &HashSet::new()).unwrap();
        assert!(plan.ok(), "{:?}", plan.conflicts);
        assert_eq!(ids(&plan), vec!["Ha28R6CL", "P7dR8mSH", "eHe8QhtD"]);
        let flk = plan.installs.iter().find(|i| i.version.project_id == "Ha28R6CL").unwrap();
        assert!(!flk.explicit);
        assert_eq!(flk.required_by, vec!["PolyCompose".to_string()]);
        // Fabric API was explicit and also required: stays explicit, gains the dependent.
        let fapi = plan.installs.iter().find(|i| i.version.project_id == "P7dR8mSH").unwrap();
        assert!(fapi.explicit);
        assert!(plan.installs.iter().all(|i| i.version.fits(&t(), ContentKind::Mod)));
    }

    #[test]
    fn diamond_dependencies_install_once() {
        // Polydium -> OneConfig -> PolyCompose -> FLK; Polydium -> FLK, Fabric API; OneConfig -> Fabric API...
        let api = FixtureApi::recorded();
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("polydium")], &HashSet::new()).unwrap();
        assert!(plan.ok(), "{:?}", plan.conflicts);
        assert_eq!(ids(&plan), vec!["AibBIVmj", "Ha28R6CL", "P7dR8mSH", "eHe8QhtD", "hbSfT032"]);
        let flk = plan.installs.iter().find(|i| i.version.project_id == "Ha28R6CL").unwrap();
        assert!(flk.required_by.len() >= 2, "FLK is needed by several: {:?}", flk.required_by);
    }

    #[test]
    fn pinned_dependency_version_is_used() {
        // Iris pins Sodium to a specific version (rkdTcxoT), not the newest one.
        let api = FixtureApi::recorded();
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("iris")], &HashSet::new()).unwrap();
        assert!(plan.ok());
        let sodium = plan.installs.iter().find(|i| i.version.project_id == "AANobbMI").unwrap();
        assert_eq!(sodium.version.id, "rkdTcxoT");
        let newest = pick_version(&api.versions["AANobbMI"], &t(), ContentKind::Mod).unwrap();
        assert_ne!(newest.id, "rkdTcxoT", "fixture must show the pin differs from newest");
    }

    #[test]
    fn already_installed_dependency_is_skipped() {
        let api = FixtureApi::recorded();
        let mut m = Manifest::default();
        // FLK detected in the folder by hash (manual jar) counts as installed.
        m.upsert(Entry { source: Source::Manual, ..installed("Ha28R6CL", "old-flk", "Fabric Language Kotlin") });
        let plan = resolve(&api, &t(), &m, &[Request::project("polycompose")], &HashSet::new()).unwrap();
        assert_eq!(ids(&plan), vec!["P7dR8mSH", "eHe8QhtD"]);
        assert!(plan.satisfied.iter().any(|(t, _)| t == "Fabric Language Kotlin"));
        // Explicitly requesting an installed project at its current version is a no-op.
        let fapi_newest = pick_version(&api.versions["P7dR8mSH"], &t(), ContentKind::Mod).unwrap().id.clone();
        let mut m2 = Manifest::default();
        m2.upsert(installed("P7dR8mSH", &fapi_newest, "Fabric API"));
        let plan = resolve(&api, &t(), &m2, &[Request::project("fabric-api")], &HashSet::new()).unwrap();
        assert!(plan.is_noop());
    }

    #[test]
    fn explicit_request_replaces_older_installed_version() {
        let api = FixtureApi::recorded();
        let mut m = Manifest::default();
        m.upsert(installed("AANobbMI", "rkdTcxoT", "Sodium"));
        let plan = resolve(&api, &t(), &m, &[Request::project("sodium")], &HashSet::new()).unwrap();
        assert_eq!(plan.installs.len(), 1);
        assert_eq!(plan.installs[0].replaces.as_ref().unwrap().version_id, "rkdTcxoT");
    }

    #[test]
    fn incompatible_is_refused_both_ways() {
        let mut api = FixtureApi::default();
        api.add_project("A", "a", "Renderer A", "mod");
        api.add_project("B", "b", "Renderer B", "mod");
        api.add_version("A", "a1", "1.0", "2026-01-01", vec![dep(DependencyType::Incompatible, Some("B"), None)]);
        api.add_version("B", "b1", "1.0", "2026-01-01", vec![]);
        // Together in one request.
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("A"), Request::project("B")], &HashSet::new()).unwrap();
        assert!(!plan.ok());
        assert!(plan.conflicts[0].contains("Renderer A is incompatible with Renderer B"), "{:?}", plan.conflicts);
        // B installed, then A requested.
        let mut m = Manifest::default();
        m.upsert(installed("B", "b1", "Renderer B"));
        assert!(!resolve(&api, &t(), &m, &[Request::project("A")], &HashSet::new()).unwrap().ok());
        // A installed (its manifest entry remembers the incompatibility), then B requested.
        let mut m = Manifest::default();
        m.upsert(Entry { incompatible: vec!["B".into()], ..installed("A", "a1", "Renderer A") });
        let plan = resolve(&api, &t(), &m, &[Request::project("B")], &HashSet::new()).unwrap();
        assert!(!plan.ok());
        assert!(plan.conflicts[0].contains("(installed)"));
    }

    #[test]
    fn conflicting_pins_and_missing_versions() {
        let mut api = FixtureApi::default();
        for (id, t) in [("X", "X mod"), ("Y", "Y mod"), ("L", "Lib"), ("M", "Missing")] {
            api.add_project(id, &id.to_lowercase(), t, "mod");
        }
        api.add_version("L", "l1", "1", "2026-01-01", vec![]);
        api.add_version("L", "l2", "2", "2026-02-01", vec![]);
        api.add_version("X", "x1", "1", "2026-01-01", vec![dep(DependencyType::Required, Some("L"), Some("l1"))]);
        api.add_version("Y", "y1", "1", "2026-01-01", vec![dep(DependencyType::Required, Some("L"), Some("l2"))]);
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("X"), Request::project("Y")], &HashSet::new()).unwrap();
        assert!(!plan.ok(), "two different pins of Lib must conflict");
        // A required dependency with no 1.21.11 version blocks the install.
        let mut v = api.add_version("M", "m-old", "1", "2020-01-01", vec![]);
        v.game_versions = vec!["1.20.1".into()];
        api.versions.insert("M".into(), vec![v]);
        api.add_version("Y", "y2", "2", "2026-03-01", vec![dep(DependencyType::Required, Some("M"), None)]);
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("Y")], &HashSet::new()).unwrap();
        assert!(!plan.ok());
        assert!(plan.conflicts[0].contains("Y mod needs Missing"), "{:?}", plan.conflicts);
    }

    #[test]
    fn optional_dependencies_are_offered_then_installed() {
        let api = FixtureApi::recorded();
        // Zoomify: Mod Menu is optional.
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("zoomify")], &HashSet::new()).unwrap();
        assert!(plan.optional.iter().any(|o| o.project_id == "mOgUt4GM" && o.wanted_by == "Zoomify"));
        assert!(!ids(&plan).contains(&"mOgUt4GM".to_string()));
        let accept: HashSet<String> = ["mOgUt4GM".to_string()].into();
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("zoomify")], &accept).unwrap();
        assert!(ids(&plan).contains(&"mOgUt4GM".to_string()));
        assert!(plan.optional.iter().all(|o| o.project_id != "mOgUt4GM"));
    }

    #[test]
    fn missing_dependency_project_from_other_repo_is_reported_not_panicking() {
        // Zoomify needs YACL (1eAoo2KR) which is not in the fixture set: reported as a conflict.
        let api = FixtureApi::recorded();
        let plan = resolve(&api, &t(), &Manifest::default(), &[Request::project("zoomify")], &HashSet::new()).unwrap();
        assert!(plan.conflicts.iter().any(|c| c.contains("1eAoo2KR")), "{:?}", plan.conflicts);
    }
}
