//! Instance content (mods / resource packs / shaders / worlds / screenshots), the Modrinth browser,
//! the install review and the first-launch picker.

use crate::app::{self, PendingReview, ReviewOrigin, Shared, set_busy, ss, strings, toast};
use crate::engine::{self, Engine};
use crate::i18n::t;
use crate::{AppWindow, BrowseItem, ContentItem, Launcher, OptionalData, PresetData, PresetHeader, ShotData, VersionOption, WorldData, images, tf};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vesper_mods::api::{ModrinthApi, SearchQuery};
use vesper_mods::manifest::{Manifest, Source};
use vesper_mods::resolve::{self, Request};
use vesper_mods::{ContentKind, apply, human_count, presets};

fn icon(st: &app::State, url: &Option<String>) -> (Image, bool) {
    match url.as_ref().and_then(|u| st.icons.get(u)) {
        Some(i) => (i.clone(), true),
        None => (Image::default(), false),
    }
}

/// Rebuilds the visible list for the current tab from the cached manifest.
pub fn push_content(app: &AppWindow, st: &app::State) {
    let l = app.global::<Launcher>();
    let tab = l.get_content_tab();
    let Some(inst) = st.current() else {
        l.set_content(ModelRc::new(VecModel::from(Vec::<ContentItem>::new())));
        return;
    };
    let kind = match tab {
        1 => ContentKind::ResourcePack,
        2 => ContentKind::ShaderPack,
        _ => ContentKind::Mod,
    };
    let q = l.get_content_filter().to_lowercase();
    let titles: HashMap<&str, &str> = st.manifest.entries.iter().map(|e| (e.project_id.as_str(), e.title.as_str())).collect();
    let items: Vec<ContentItem> = st
        .manifest
        .entries
        .iter()
        .filter(|e| e.kind == kind)
        .filter(|e| q.is_empty() || e.title.to_lowercase().contains(&q) || e.file_name.to_lowercase().contains(&q))
        .map(|e| {
            let (img, has) = icon(st, &e.icon_url);
            let needed_by: Vec<&str> = st.manifest.dependents(&e.project_id).iter().map(|d| titles.get(d.project_id.as_str()).copied().unwrap_or("?")).collect();
            ContentItem {
                id: ss(&e.project_id),
                title: ss(&e.title),
                version: ss(&e.version_number),
                description: ss(&e.description),
                icon: img,
                has_icon: has,
                enabled: e.enabled(&inst.dirs),
                kind: kind.index(),
                update: ss(st.updates.get(&e.project_id).map(|u| u.to.version_number.clone()).unwrap_or_default()),
                source: ss(match e.source {
                    Source::Modrinth => "modrinth",
                    Source::Manual => "manual",
                    Source::Vesper => "vesper",
                }),
                dependency: !e.explicit,
                required_by: ss(if e.explicit { String::new() } else { needed_by.join(", ") }),
                file: ss(&e.file_name),
            }
        })
        .collect();
    l.set_content(ModelRc::new(VecModel::from(items)));
    l.set_updates_count(st.updates.len() as i32);
}

/// Re-reads the instance's folders (hash lookup for new manual files), then icons.
pub fn load_content(app: &AppWindow, shared: &Shared) {
    load_content_with(app, shared, true);
}

/// The same without the loading skeleton: the folder watcher's refresh keeps the list on screen
/// and swaps in the new one when it is read.
pub fn load_content_quiet(app: &AppWindow, shared: &Shared) {
    load_content_with(app, shared, false);
}

fn load_content_with(app: &AppWindow, shared: &Shared, skeleton: bool) {
    let st = shared.borrow();
    let Some(inst) = st.current().cloned() else { return };
    let engine = st.engine.clone();
    drop(st);
    if skeleton {
        app.global::<Launcher>().set_content_loading(true);
    }
    crate::watch::watch_current(app);
    let weak = app.as_weak();
    let shared2 = crate::UiShared;
    let inst_id = inst.id.clone();
    app::spawn(
        &weak,
        move || {
            let api = engine.api();
            apply::sync_folder(&api, &inst.dirs, &inst.dirs.manifest_file()).unwrap_or_else(|_| Manifest::load(&inst.dirs.manifest_file()))
        },
        move |app, manifest| {
            {
                let mut st = shared2.borrow_mut();
                if st.current().map(|i| i.id.as_str()) != Some(inst_id.as_str()) {
                    return;
                }
                st.manifest = manifest;
                let app::State { updates, manifest, .. } = &mut *st;
                updates.retain(|pid, _| manifest.get(pid).is_some());
                app.global::<Launcher>().set_content_loading(false);
                push_content(app, &st);
            }
            crate::watch::note_own_change();
            fetch_icons_for_manifest(app, &shared2);
        },
    );
}

fn fetch_icons_for_manifest(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let urls: Vec<String> = st.manifest.entries.iter().filter_map(|e| e.icon_url.clone()).filter(|u| !st.icons.contains_key(u)).collect();
    if urls.is_empty() {
        return;
    }
    let http = st.engine.http.clone();
    let cache = st.dirs().cache();
    drop(st);
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let px = images::icons_parallel(&http, &cache, &urls);
            urls.into_iter().zip(px).collect::<Vec<_>>()
        },
        move |app, got| {
            let mut st = shared2.borrow_mut();
            for (u, p) in got {
                if let Some(p) = p {
                    st.icons.insert(u, Image::from_rgba8(p));
                }
            }
            push_content(app, &st);
        },
    );
}

pub fn set_tab(app: &AppWindow, shared: &Shared, tab: i32) {
    let l = app.global::<Launcher>();
    // The filter is typed for one list; carried over it hid everything on the next tab.
    if l.get_content_tab() != tab {
        l.set_content_filter(ss(""));
    }
    l.set_content_tab(tab);
    match tab {
        0..=2 => push_content(app, &shared.borrow()),
        3 => load_worlds(app, shared),
        4 => load_shots(app, shared),
        _ => crate::play::load_last_log(app, shared),
    }
}

pub fn toggle(app: &AppWindow, shared: &Shared, id: &str, on: bool) {
    let st = shared.borrow();
    let Some(inst) = st.current() else { return };
    if let Err(e) = apply::set_enabled(&inst.dirs, &st.manifest, id, on) {
        toast(app, 1, t("Could not change it", "Değiştirilemedi"), &e.to_string());
    }
    crate::watch::note_own_change();
    push_content(app, &st);
}

pub fn remove(app: &AppWindow, shared: &Shared, id: &str) {
    let mut st = shared.borrow_mut();
    let Some(inst) = st.current().cloned() else { return };
    let title = st.manifest.get(id).map(|e| e.title.clone()).unwrap_or_default();
    let dependents: Vec<String> = st.manifest.dependents(id).iter().map(|e| e.title.clone()).collect();
    match apply::uninstall(&inst.dirs, &inst.dirs.manifest_file(), id) {
        Ok(orphans) => {
            st.manifest = Manifest::load(&inst.dirs.manifest_file());
            st.updates.remove(id);
            crate::watch::note_own_change();
            push_content(app, &st);
            if !dependents.is_empty() {
                toast(app, 1, &tf!("{} removed", "{} kaldırıldı", title), &tf!("{} needed it and may not start now.", "{} buna ihtiyaç duyuyordu, şimdi açılmayabilir.", dependents.join(", ")));
            } else {
                toast(app, 0, &tf!("{} removed", "{} kaldırıldı", title), "");
            }
            if !orphans.is_empty() {
                let l = app.global::<Launcher>();
                l.set_dialog_title(ss(t("Remove unused dependencies?", "Kullanılmayan bağımlılıklar kaldırılsın mı?")));
                l.set_dialog_body(ss(t("These were installed only because of what you removed. Nothing else needs them now.", "Bunlar yalnızca kaldırdığın şey için kurulmuştu. Artık başka bir şey bunlara ihtiyaç duymuyor.")));
                l.set_dialog_list(strings(orphans.iter().map(|e| e.title.clone())));
                l.set_dialog_confirm(ss(t("Remove them", "Kaldır")));
                l.set_dialog_danger(true);
                l.set_dialog(2);
                st.dialog = Some(app::DialogAction::RemoveOrphans(orphans.into_iter().map(|e| e.project_id).collect()));
            }
        }
        Err(e) => toast(app, 1, t("Could not remove it", "Kaldırılamadı"), &e.to_string()),
    }
}

pub fn remove_orphans(app: &AppWindow, shared: &Shared, ids: Vec<String>) {
    let mut st = shared.borrow_mut();
    let Some(inst) = st.current().cloned() else { return };
    if let Err(e) = apply::remove_entries(&inst.dirs, &inst.dirs.manifest_file(), &ids) {
        toast(app, 1, t("Could not remove them", "Kaldırılamadı"), &e.to_string());
    }
    st.manifest = Manifest::load(&inst.dirs.manifest_file());
    crate::watch::note_own_change();
    push_content(app, &st);
}

pub fn check_updates(app: &AppWindow, shared: &Shared, quiet: bool) {
    let st = shared.borrow();
    let Some(inst) = st.current().cloned() else { return };
    let engine = st.engine.clone();
    let manifest = st.manifest.clone();
    drop(st);
    if !quiet {
        set_busy(app, t("Checking for updates", "Güncellemeler kontrol ediliyor"), &inst.config.name, 0.0, false);
    }
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || apply::check_updates(&engine.api(), &manifest, &engine::target_of(&inst.config)).map_err(|e| e.to_string()),
        move |app, r| {
            if !quiet {
                app::clear_busy(app);
            }
            let mut st = shared2.borrow_mut();
            match r {
                Ok(ups) => {
                    let n = ups.len();
                    st.updates = ups.into_iter().map(|u| (u.project_id.clone(), u)).collect();
                    push_content(app, &st);
                    if !quiet {
                        if n == 0 {
                            toast(app, 0, t("Everything is up to date", "Her şey güncel"), "");
                        } else {
                            toast(app, 2, &tf!("{} updates available", "{} güncelleme var", n), t("Use \"Update all\" to install them.", "Kurmak için \"Tümünü güncelle\"yi kullan."));
                        }
                    }
                }
                Err(e) => {
                    if !quiet {
                        toast(app, 1, t("Update check failed", "Güncelleme kontrolü başarısız"), &e);
                    }
                }
            }
        },
    );
}

pub fn update_all(app: &AppWindow, shared: &Shared) {
    let reqs: Vec<Request> = {
        let st = shared.borrow();
        let ups: Vec<_> = st.updates.values().cloned().collect();
        apply::update_requests(&ups)
    };
    if reqs.is_empty() {
        return;
    }
    start_review(app, shared, reqs, ReviewOrigin::Updates, t("Update mods", "Modları güncelle").into());
}

// ---------------------------------------------------------------- browser

pub fn open_browser(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let tab = l.get_content_tab();
    // The cached results belong to the kind they were searched for: opening from another tab
    // (Resource packs after Mods) must search again, not show mods under the "Resource packs" pill.
    let kind_changed = tab <= 2 && tab != l.get_browser_kind();
    if kind_changed {
        l.set_browser_kind(tab);
        l.set_browse_page(0);
    }
    l.set_browser_open(true);
    if kind_changed || shared.borrow().browse_hits.is_empty() {
        search(app, shared);
    } else {
        // Installed badges follow what was installed or removed since the last search.
        push_browse(app, &shared.borrow());
    }
}

/// Debounced search (300 ms after the last keystroke).
pub fn search_debounced(app: &AppWindow, shared: &Shared) {
    let weak = app.as_weak();
    let shared = shared.clone();
    app::SEARCH_TIMER.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(300), move || {
            if let Some(app) = weak.upgrade() {
                search(&app, &shared);
            }
        })
    });
}

pub fn search(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let mut st = shared.borrow_mut();
    let Some(inst) = st.current().cloned() else { return };
    st.browse_seq += 1;
    let seq = st.browse_seq;
    let page = l.get_browse_page().max(0) as u32;
    let q = SearchQuery {
        query: l.get_browser_query().to_string(),
        kind: ContentKind::from_index(l.get_browser_kind()),
        target: engine::target_of(&inst.config),
        // "Load more" continues after what is already listed: two quick clicks (page += 2 before
        // the debounced search runs) must not skip a page.
        offset: if page == 0 { 0 } else { st.browse_hits.len() as u32 },
        limit: 20,
        index: ["relevance", "downloads", "newest", "updated"][l.get_browser_sort().clamp(0, 3) as usize].into(),
    };
    if page == 0 {
        st.browse_hits.clear();
        l.set_browse_results(ModelRc::new(VecModel::from(Vec::<BrowseItem>::new())));
        l.set_browse_selected(-1);
    }
    l.set_browse_loading(true);
    l.set_browse_error(ss(""));
    let engine = st.engine.clone();
    drop(st);
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || engine.api().search(&q).map_err(|e| e.to_string()),
        move |app, r| {
            let mut st = shared2.borrow_mut();
            if st.browse_seq != seq {
                return;
            }
            let l = app.global::<Launcher>();
            l.set_browse_loading(false);
            match r {
                Ok(res) => {
                    l.set_browse_total(res.total_hits as i32);
                    st.browse_hits.extend(res.hits);
                    push_browse(app, &st);
                    drop(st);
                    fetch_browse_icons(app, &shared2);
                }
                // With results on screen the error state is hidden: say it in a toast instead.
                Err(e) if !st.browse_hits.is_empty() => {
                    drop(st);
                    toast(app, 1, t("Could not load more results", "Daha fazla sonuç yüklenemedi"), &e.to_string());
                }
                Err(e) => l.set_browse_error(ss(crate::app::explain_error(&e.to_string()))),
            }
        },
    );
}

fn push_browse(app: &AppWindow, st: &app::State) {
    let installed: HashSet<&str> = st.manifest.entries.iter().map(|e| e.project_id.as_str()).collect();
    let items: Vec<BrowseItem> = st
        .browse_hits
        .iter()
        .map(|h| {
            let (img, has) = icon(st, &h.icon_url);
            BrowseItem {
                id: ss(&h.project_id),
                title: ss(&h.title),
                author: ss(&h.author),
                description: ss(&h.description),
                downloads: ss(human_count(h.downloads)),
                icon: img,
                has_icon: has,
                installed: installed.contains(h.project_id.as_str()),
                tags: ss(h.categories.iter().filter(|c| !matches!(c.as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "minecraft")).take(3).cloned().collect::<Vec<_>>().join(" · ")),
            }
        })
        .collect();
    app.global::<Launcher>().set_browse_results(ModelRc::new(VecModel::from(items)));
}

fn fetch_browse_icons(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let urls: Vec<String> = st.browse_hits.iter().filter_map(|h| h.icon_url.clone()).filter(|u| !st.icons.contains_key(u)).collect();
    if urls.is_empty() {
        return;
    }
    let http = st.engine.http.clone();
    let cache = st.dirs().cache();
    drop(st);
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let px = images::icons_parallel(&http, &cache, &urls);
            urls.into_iter().zip(px).collect::<Vec<_>>()
        },
        move |app, got| {
            let mut st = shared2.borrow_mut();
            for (u, p) in got.into_iter() {
                if let Some(p) = p {
                    st.icons.insert(u, Image::from_rgba8(p));
                }
            }
            push_browse(app, &st);
        },
    );
}

pub fn select_hit(app: &AppWindow, shared: &Shared, i: i32) {
    let l = app.global::<Launcher>();
    l.set_browse_selected(i);
    let st = shared.borrow();
    let (Some(hit), Some(inst)) = (st.browse_hits.get(i.max(0) as usize).cloned(), st.current().cloned()) else { return };
    let engine = st.engine.clone();
    drop(st);
    l.set_versions_loading(true);
    l.set_versions_error(ss(""));
    l.set_versions(ModelRc::new(VecModel::from(Vec::<VersionOption>::new())));
    let shared2 = crate::UiShared;
    let pid = hit.project_id.clone();
    app::spawn(
        &app.as_weak(),
        move || {
            let kind = ContentKind::from_project_type(&hit.project_type);
            // A failed request is not "no version for your Minecraft version": keep the error.
            let mut v = engine.api().project_versions(&hit.project_id, kind, &engine::target_of(&inst.config)).map_err(|e| e.to_string())?;
            v.retain(|x| x.fits(&engine::target_of(&inst.config), kind));
            v.sort_by(|a, b| b.date_published.cmp(&a.date_published));
            Ok::<_, String>(v)
        },
        move |app, versions| {
            let mut st = shared2.borrow_mut();
            let l = app.global::<Launcher>();
            if st.browse_hits.get(l.get_browse_selected().max(0) as usize).map(|h| h.project_id.as_str()) != Some(pid.as_str()) {
                return;
            }
            let versions = match versions {
                Ok(v) => v,
                Err(e) => {
                    l.set_versions_error(ss(crate::app::explain_error(&e)));
                    l.set_versions_loading(false);
                    st.versions.clear();
                    return;
                }
            };
            let best = vesper_mods::api::pick_version(&versions, &engine::target_of(&st.current().map(|i| i.config.clone()).unwrap_or_default()), ContentKind::Mod)
                .map(|b| b.id.clone());
            let opts: Vec<VersionOption> = versions
                .iter()
                .map(|v| VersionOption {
                    id: ss(&v.id),
                    label: ss(format!("{}{}", v.version_number, if v.version_type == "release" { String::new() } else { format!(" ({})", v.version_type) })),
                    kind: ss(&v.version_type),
                    date: ss(v.date_published.get(..10).unwrap_or("")),
                })
                .collect();
            let choice = best.and_then(|b| versions.iter().position(|v| v.id == b)).unwrap_or(0);
            l.set_version_labels(strings(opts.iter().map(|o| o.label.to_string())));
            l.set_versions(ModelRc::new(VecModel::from(opts)));
            l.set_version_choice(choice as i32);
            l.set_versions_loading(false);
            st.versions = versions;
        },
    );
}

pub fn install_selected(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    let st = shared.borrow();
    let Some(hit) = st.browse_hits.get(l.get_browse_selected().max(0) as usize).cloned() else { return };
    let Some(v) = st.versions.get(l.get_version_choice().max(0) as usize).cloned() else { return };
    drop(st);
    start_review(app, shared, vec![Request::version(&hit.project_id, &v.id)], ReviewOrigin::Browser, tf!("Install {}", "{} kur", hit.title));
}

// ---------------------------------------------------------------- review

pub fn start_review(app: &AppWindow, shared: &Shared, requests: Vec<Request>, origin: ReviewOrigin, title: String) {
    let Some(inst_id) = shared.borrow().current().map(|i| i.id.clone()) else { return };
    shared.borrow_mut().review = Some(PendingReview { instance_id: inst_id, requests, plan: None, accepted_optional: HashSet::new(), origin });
    let l = app.global::<Launcher>();
    l.set_review_title(ss(title));
    l.set_review_installs(strings(Vec::new()));
    l.set_review_warnings(strings(Vec::new()));
    l.set_review_conflicts(strings(Vec::new()));
    l.set_review_optional(ModelRc::new(VecModel::from(Vec::<OptionalData>::new())));
    l.set_review_open(true);
    resolve_review(app, shared);
}

fn resolve_review(app: &AppWindow, shared: &Shared) {
    let st = shared.borrow();
    let (Some(review), Some(inst)) = (st.review.as_ref(), st.current().cloned()) else { return };
    let reqs = review.requests.clone();
    let accepted = review.accepted_optional.clone();
    let engine = st.engine.clone();
    drop(st);
    app.global::<Launcher>().set_review_loading(true);
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let api = engine.api();
            let manifest = apply::sync_folder(&api, &inst.dirs, &inst.dirs.manifest_file()).unwrap_or_default();
            let mut plan = resolve::resolve(&api, &engine::target_of(&inst.config), &manifest, &reqs, &accepted).map_err(|e| e.to_string())?;
            resolve::name_offers(&api, &mut plan);
            Ok::<_, String>(plan)
        },
        move |app, r| {
            let mut st = shared2.borrow_mut();
            let l = app.global::<Launcher>();
            l.set_review_loading(false);
            let Some(review) = st.review.as_mut() else { return };
            match r {
                Ok(plan) => {
                    l.set_review_installs(strings(plan.installs.iter().map(|p| {
                        let why = if p.explicit {
                            String::new()
                        } else {
                            tf!(" — needed by {}", " — {} için gerekli", p.required_by.join(", "))
                        };
                        let upd = p.replaces.as_ref().map(|e| tf!(" (replaces {})", " ({} yerine)", e.version_number)).unwrap_or_default();
                        format!("{} {}{upd}{why}", p.title(), p.version.version_number)
                    })));
                    let mut warnings = plan.warnings.clone();
                    warnings.extend(plan.satisfied.iter().filter(|(_, why)| why != "already installed").map(|(t, why)| format!("{t}: {why}")));
                    l.set_review_warnings(strings(warnings));
                    l.set_review_conflicts(strings(plan.conflicts.clone()));
                    let accepted = review.accepted_optional.clone();
                    let mut opts: Vec<OptionalData> = plan
                        .optional
                        .iter()
                        .map(|o| OptionalData { id: ss(&o.project_id), title: ss(&o.title), wanted_by: ss(&o.wanted_by), checked: false })
                        .collect();
                    // Keep ticked extras visible (they are part of the plan now).
                    for id in accepted {
                        if let Some(p) = plan.installs.iter().find(|p| p.version.project_id == id) {
                            opts.push(OptionalData { id: ss(&id), title: ss(p.title()), wanted_by: ss(p.required_by.join(", ")), checked: true });
                        }
                    }
                    l.set_review_optional(ModelRc::new(VecModel::from(opts)));
                    if plan.is_noop() && plan.conflicts.is_empty() {
                        l.set_review_installs(strings(vec![t("Nothing to install: everything is already there.", "Kurulacak bir şey yok: hepsi zaten var.").to_string()]));
                    }
                    review.plan = Some(plan);
                }
                Err(e) => l.set_review_conflicts(strings(vec![e])),
            }
        },
    );
}

pub fn toggle_optional(app: &AppWindow, shared: &Shared, i: i32, on: bool) {
    let l = app.global::<Launcher>();
    let Some(row) = l.get_review_optional().row_data(i.max(0) as usize) else { return };
    {
        let mut st = shared.borrow_mut();
        let Some(review) = st.review.as_mut() else { return };
        if on {
            review.accepted_optional.insert(row.id.to_string());
        } else {
            review.accepted_optional.remove(row.id.as_str());
        }
    }
    resolve_review(app, shared);
}

pub fn cancel_review(app: &AppWindow, shared: &Shared) {
    let origin = shared.borrow_mut().review.take().map(|r| r.origin);
    app.global::<Launcher>().set_review_open(false);
    if origin == Some(ReviewOrigin::Onboarding) {
        // Back to the picker.
        app.global::<Launcher>().set_onboarding_open(true);
    }
}

pub fn confirm_review(app: &AppWindow, shared: &Shared) {
    let mut st = shared.borrow_mut();
    let Some(review) = st.review.take() else { return };
    let Some(plan) = review.plan.clone() else { st.review = Some(review); return };
    let Some(inst) = st.instances.iter().find(|i| i.id == review.instance_id).cloned() else { return };
    let engine = st.engine.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    st.cancel = Some(cancel.clone());
    drop(st);
    app.global::<Launcher>().set_review_open(false);
    app.global::<Launcher>().set_browser_open(false);
    run_plan(app, shared, engine, inst, plan, cancel, review.origin);
}

fn run_plan(app: &AppWindow, shared: &Shared, engine: Engine, inst: vesper_core::instance::Instance, plan: vesper_mods::resolve::Plan, cancel: Arc<AtomicBool>, origin: ReviewOrigin) {
    let n = plan.installs.len();
    set_busy(app, &tf!("Installing {} items", "{} öğe kuruluyor", n), &inst.config.name, 0.0, true);
    let weak = app.as_weak();
    let shared2 = crate::UiShared;
    let weak2 = weak.clone();
    app::spawn(
        &weak,
        move || {
            engine.apply_plan(&inst, &plan, &cancel, &move |p| {
                let f = p.fraction();
                let detail = tf!("{} of {} files · {}", "{} / {} dosya · {}", p.done_files, p.total_files, crate::i18n::bytes(p.done_bytes));
                app::post(&weak2, move |app| {
                    let l = app.global::<Launcher>();
                    l.set_busy_progress(f);
                    l.set_busy_detail(app::ss(detail));
                });
            })
        },
        move |app, r| {
            app::clear_busy(app);
            shared2.borrow_mut().cancel = None;
            match r {
                Ok(report) => {
                    let body = report.installed.join(", ");
                    if report.warnings.is_empty() {
                        toast(app, 0, &tf!("Installed {} items", "{} öğe kuruldu", report.installed.len()), &body);
                    } else {
                        toast(app, 1, &tf!("Installed {} items, with notes", "{} öğe kuruldu, notlarla", report.installed.len()), &report.warnings.join(" "));
                    }
                    shared2.borrow_mut().updates.clear();
                    load_content(app, &shared2);
                    if origin == ReviewOrigin::Onboarding {
                        finish_onboarding(app, &shared2);
                    }
                }
                Err(e) => {
                    toast(app, 1, t("Install stopped", "Kurulum durdu"), &e);
                    if origin == ReviewOrigin::Onboarding {
                        app.global::<Launcher>().set_onboarding_open(true);
                    }
                }
            }
        },
    );
}

// ---------------------------------------------------------------- onboarding

pub fn open_onboarding(app: &AppWindow, shared: &Shared) {
    let l = app.global::<Launcher>();
    l.set_onboarding_open(true);
    let st = shared.borrow();
    if !st.presets.is_empty() {
        push_presets(app, &st);
        return;
    }
    let Some(inst) = st.current().cloned() else { return };
    let engine = st.engine.clone();
    drop(st);
    l.set_presets_loading(true);
    l.set_presets_error(ss(""));
    let shared2 = crate::UiShared;
    app::spawn(
        &app.as_weak(),
        move || {
            let items = presets::load(&engine.api(), &engine::target_of(&inst.config)).map_err(|e| e.to_string())?;
            let urls: Vec<String> = items.iter().map(|i| i.project.as_ref().and_then(|p| p.icon_url.clone()).unwrap_or_default()).collect();
            let px = images::icons_parallel(&engine.http, &engine.dirs.cache(), &urls);
            Ok::<_, String>((items, urls, px))
        },
        move |app, r| {
            let mut st = shared2.borrow_mut();
            let l = app.global::<Launcher>();
            l.set_presets_loading(false);
            match r {
                Ok((items, urls, px)) => {
                    for (u, p) in urls.into_iter().zip(px) {
                        if let Some(p) = p {
                            st.icons.insert(u, Image::from_rgba8(p));
                        }
                    }
                    st.preset_selected = items.iter().map(|i| i.preset.default_on && i.available).collect();
                    st.presets = items;
                    push_presets(app, &st);
                }
                Err(e) => l.set_presets_error(ss(tf!("{} You can skip this and add mods later under Mods.", "{} Bunu atlayıp modları sonra Modlar'dan ekleyebilirsin.", crate::app::explain_error(&e.to_string())))),
            }
        },
    );
}

fn preset_blurb_tr(slug: &str) -> Option<&'static str> {
    Some(match slug {
        "sodium" => "Çok daha hızlı görüntü, daha dengeli kare süreleri.",
        "lithium" => "Oyun mantığını hızlandırır, davranışı değiştirmez.",
        "polydium" => "Polyfrost'un Vulkan görüntü motoru (VulkanMod+). Bunu ya da klasik kurulumu seç.",
        "ferrite-core" => "Belirgin şekilde daha az bellek kullanır.",
        "immediatelyfast" => "HUD, yazı ve varlık çizimini hızlandırır.",
        "modernfix" => "Daha hızlı açılış, daha az bellek.",
        "appleskin" => "Açlık ve doygunluğu HUD'da gösterir.",
        "ukus-armor-hud" => "Zırh dayanıklılığı hotbar'ın yanında.",
        "effecttimerplus" => "Efekt simgelerinde kalan süre.",
        "shulkerboxtooltip" => "Shulker kutularının içini ipucundan gör.",
        "modmenu" => "Modlarını listeler, ayarlarını açar.",
        "zoomify" => "Kaydırmalı, yumuşak yakınlaştırma.",
        "low-fire-pack" => "Dövüşte görüşü açan alçak ateş efekti.",
        "short-pvp-swords" => "Daha net görüş için kısa kılıç modelleri.",
        "pvp-crosshair" => "Temiz ve hassas nişangâh.",
        _ => return None,
    })
}

fn push_presets(app: &AppWindow, st: &app::State) {
    let l = app.global::<Launcher>();
    let mut out = Vec::new();
    let mut headers = Vec::new();
    let mut rows = 0;
    for (gi, g) in presets::GROUPS.iter().enumerate() {
        let in_group: Vec<usize> = st.presets.iter().enumerate().filter(|(_, p)| p.preset.group == *g).map(|(i, _)| i).collect();
        if in_group.is_empty() {
            continue;
        }
        headers.push(PresetHeader { group: gi as i32, rows_before: rows, headers_before: headers.len() as i32 });
        let hb = headers.len() as i32;
        for (k, &i) in in_group.iter().enumerate() {
            let p = &st.presets[i];
            let (img, has) = icon(st, &p.project.as_ref().and_then(|x| x.icon_url.clone()));
            let title = p.project.as_ref().map(|x| x.title.clone()).unwrap_or_else(|| p.preset.slug.to_owned());
            let blurb = if crate::i18n::is_turkish() { preset_blurb_tr(p.preset.slug).unwrap_or(p.preset.blurb) } else { p.preset.blurb };
            out.push(PresetData {
                id: ss(p.project.as_ref().map(|x| x.id.clone()).unwrap_or_default()),
                slug: ss(p.preset.slug),
                title: ss(title),
                description: ss(blurb),
                group: ss(*g),
                icon: img,
                has_icon: has,
                selected: st.preset_selected.get(i).copied().unwrap_or(false),
                available: p.available,
                note: ss(if p.project.is_none() {
                    t("Not found on Modrinth.", "Modrinth'te bulunamadı.").to_string()
                } else {
                    tf!("No version for Minecraft {} yet.", "Minecraft {} için henüz sürümü yok.", st.current().map(|i| i.config.game_version.clone()).unwrap_or_default())
                }),
                col: (k % 2) as i32,
                rows_before: rows + (k / 2) as i32,
                headers_before: hb,
            });
        }
        rows += in_group.len().div_ceil(2) as i32;
    }
    l.set_preset_rows(rows);
    l.set_preset_headers(ModelRc::new(VecModel::from(headers)));
    l.set_presets(ModelRc::new(VecModel::from(out)));
}

pub fn toggle_preset(app: &AppWindow, shared: &Shared, row: i32, on: bool) {
    let l = app.global::<Launcher>();
    let Some(item) = l.get_presets().row_data(row.max(0) as usize) else { return };
    let mut st = shared.borrow_mut();
    if let Some(i) = st.presets.iter().position(|p| p.preset.slug == item.slug.as_str()) {
        if let Some(s) = st.preset_selected.get_mut(i) {
            *s = on;
        }
    }
    push_presets(app, &st);
}

pub fn onboarding_install(app: &AppWindow, shared: &Shared) {
    let reqs: Vec<Request> = {
        let st = shared.borrow();
        st.presets
            .iter()
            .zip(&st.preset_selected)
            .filter(|(p, on)| **on && p.available)
            .filter_map(|(p, _)| p.project.as_ref().map(|x| Request::project(&x.id)))
            .collect()
    };
    app.global::<Launcher>().set_onboarding_open(false);
    if reqs.is_empty() {
        finish_onboarding(app, shared);
        return;
    }
    start_review(app, shared, reqs, ReviewOrigin::Onboarding, t("Install your picks", "Seçtiklerini kur").into());
}

pub fn onboarding_skip(app: &AppWindow, shared: &Shared) {
    app.global::<Launcher>().set_onboarding_open(false);
    finish_onboarding(app, shared);
}

/// Marks the instance as set up and continues to Play if that is how we got here.
pub fn finish_onboarding(app: &AppWindow, shared: &Shared) {
    let (go, qj) = {
        let mut st = shared.borrow_mut();
        if let Some(inst) = st.current_mut() {
            inst.config.onboarded = true;
            let _ = inst.save();
        }
        let go = std::mem::take(&mut st.play_after_onboarding);
        (go, st.quick_join_pending.take())
    };
    if go {
        crate::play::play(app, shared, qj);
    }
}

// ---------------------------------------------------------------- worlds & screenshots

pub fn load_worlds(app: &AppWindow, shared: &Shared) {
    let Some(inst) = shared.borrow().current().cloned() else { return };
    app::spawn(
        &app.as_weak(),
        move || {
            let mut v: Vec<(String, String, i64, u64, Option<images::Pixels>)> = std::fs::read_dir(inst.dirs.saves())
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.path().join("level.dat").is_file())
                        .map(|e| {
                            let p = e.path();
                            let modified = std::fs::metadata(p.join("level.dat")).and_then(|m| m.modified()).ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
                            let size = vesper_core::install::dir_size(&p);
                            let icon = images::thumb(&p.join("icon.png"), 96);
                            (e.file_name().to_string_lossy().into_owned(), p.display().to_string(), modified, size, icon)
                        })
                        .collect()
                })
                .unwrap_or_default();
            v.sort_by(|a, b| b.2.cmp(&a.2));
            v
        },
        |app, v| {
            let items: Vec<WorldData> = v
                .into_iter()
                .map(|(name, folder, modified, size, icon)| WorldData {
                    name: ss(&name),
                    folder: ss(folder),
                    detail: ss(format!("{} · {}", crate::i18n::ago(Some(modified)), crate::i18n::bytes(size))),
                    has_icon: icon.is_some(),
                    icon: icon.map(Image::from_rgba8).unwrap_or_default(),
                })
                .collect();
            app.global::<Launcher>().set_worlds(ModelRc::new(VecModel::from(items)));
        },
    );
}

pub fn load_shots(app: &AppWindow, shared: &Shared) {
    let Some(inst) = shared.borrow().current().cloned() else { return };
    app::spawn(
        &app.as_weak(),
        move || {
            let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(inst.dirs.screenshots())
                .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect())
                .unwrap_or_default();
            files.sort();
            files.reverse();
            files.truncate(60);
            files.into_iter().map(|p| { let t = images::thumb(&p, 480); (p, t) }).collect::<Vec<_>>()
        },
        |app, v| {
            let items: Vec<ShotData> = v
                .into_iter()
                .map(|(p, px)| ShotData {
                    name: ss(p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
                    path: ss(p.display().to_string()),
                    thumb: px.map(Image::from_rgba8).unwrap_or_default(),
                })
                .collect();
            app.global::<Launcher>().set_shots(ModelRc::new(VecModel::from(items)));
        },
    );
}

/// Zips a world into `<instance>/backups/<world>-<time>.zip`.
pub fn backup_world(app: &AppWindow, folder: &str) {
    let src = std::path::PathBuf::from(folder);
    let Some(inst_root) = src.parent().and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.to_path_buf()) else { return };
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    set_busy(app, &tf!("Backing up {}", "{} yedekleniyor", name), "", 0.0, false);
    app::spawn(
        &app.as_weak(),
        move || zip_dir(&src, &inst_root.join("backups").join(format!("{name}-{}.zip", vesper_core::now_unix()))),
        |app, r: Result<std::path::PathBuf, String>| {
            app::clear_busy(app);
            match r {
                Ok(p) => {
                    toast(app, 0, t("World backed up", "Dünya yedeklendi"), &p.display().to_string());
                    let _ = crate::system::open_path(p.parent().unwrap_or(&p));
                }
                Err(e) => toast(app, 1, t("Backup failed", "Yedekleme başarısız"), &e),
            }
        },
    );
}

pub fn zip_dir(src: &std::path::Path, out: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    std::fs::create_dir_all(out.parent().unwrap_or(std::path::Path::new("."))).map_err(|e| e.to_string())?;
    let f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    fn walk(z: &mut zip::ZipWriter<std::fs::File>, base: &std::path::Path, dir: &std::path::Path, opts: zip::write::SimpleFileOptions) -> Result<(), String> {
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                walk(z, base, &p, opts)?;
            } else if p.file_name().is_some_and(|n| n != "session.lock") {
                z.start_file(rel, opts).map_err(|e| e.to_string())?;
                let mut f = std::fs::File::open(&p).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, z).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    let base = src.parent().unwrap_or(src);
    walk(&mut z, base, src, opts)?;
    let mut f = z.finish().map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;
    Ok(out.to_path_buf())
}

#[cfg(test)]
mod tests {
    #[test]
    fn zips_a_world() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path().join("saves/My World");
        std::fs::create_dir_all(w.join("region")).unwrap();
        std::fs::write(w.join("level.dat"), b"x").unwrap();
        std::fs::write(w.join("session.lock"), b"x").unwrap();
        std::fs::write(w.join("region/r.0.0.mca"), b"y").unwrap();
        let out = super::zip_dir(&w, &d.path().join("backups/w.zip")).unwrap();
        let z = zip::ZipArchive::new(std::fs::File::open(out).unwrap()).unwrap();
        let mut names: Vec<_> = z.file_names().map(str::to_owned).collect();
        names.sort();
        assert_eq!(names, vec!["My World/level.dat", "My World/region/r.0.0.mca"]);
    }
}
