//! The first-launch content picker: a curated, grouped list of Modrinth projects. Titles, icons and
//! descriptions are fetched live; availability is checked per project for the instance's game
//! version and loader, so items without a fitting version show up as unavailable instead of failing.

use crate::api::{ModrinthApi, Project, pick_version};
use crate::{ContentKind, Result, Target};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub slug: &'static str,
    pub group: &'static str,
    /// Ticked when the picker opens.
    pub default_on: bool,
    /// Our own one-liner (English; the UI translates by slug).
    pub blurb: &'static str,
}

pub const GROUPS: &[&str] = &["Performance", "HUD & QoL", "Resource packs"];

pub const PRESETS: &[Preset] = &[
    Preset { slug: "sodium", group: "Performance", default_on: true, blurb: "Much faster rendering, steadier frame times." },
    Preset { slug: "lithium", group: "Performance", default_on: true, blurb: "Faster game logic without changing behaviour." },
    Preset { slug: "polydium", group: "Performance", default_on: false, blurb: "Polyfrost's Vulkan renderer (VulkanMod+). Pick it or a classic setup." },
    Preset { slug: "ferrite-core", group: "Performance", default_on: true, blurb: "Uses noticeably less memory." },
    Preset { slug: "immediatelyfast", group: "Performance", default_on: true, blurb: "Speeds up HUD, text and entity drawing." },
    Preset { slug: "modernfix", group: "Performance", default_on: false, blurb: "Faster start-up and lower memory use." },
    Preset { slug: "appleskin", group: "HUD & QoL", default_on: true, blurb: "Shows hunger and saturation on the HUD." },
    Preset { slug: "ukus-armor-hud", group: "HUD & QoL", default_on: false, blurb: "Armour durability next to the hotbar." },
    Preset { slug: "effecttimerplus", group: "HUD & QoL", default_on: false, blurb: "Timers on status-effect icons." },
    Preset { slug: "shulkerboxtooltip", group: "HUD & QoL", default_on: false, blurb: "See inside shulker boxes from the tooltip." },
    Preset { slug: "modmenu", group: "HUD & QoL", default_on: true, blurb: "Lists your mods and opens their settings." },
    Preset { slug: "zoomify", group: "HUD & QoL", default_on: false, blurb: "Smooth zoom with scroll steps." },
    Preset { slug: "low-fire-pack", group: "Resource packs", default_on: true, blurb: "Lower fire overlay so you can see in fights." },
    Preset { slug: "short-pvp-swords", group: "Resource packs", default_on: false, blurb: "Shorter sword models for a clearer view." },
    Preset { slug: "pvp-crosshair", group: "Resource packs", default_on: false, blurb: "A clean, precise crosshair." },
];

#[derive(Debug, Clone, PartialEq)]
pub struct PresetItem {
    pub preset: Preset,
    pub project: Option<Project>,
    pub kind: ContentKind,
    /// A version exists for the target.
    pub available: bool,
    pub version_number: Option<String>,
}

/// Fetches every preset's project (one batch call) and checks availability (4 at a time).
pub fn load(api: &dyn ModrinthApi, target: &Target) -> Result<Vec<PresetItem>> {
    let slugs: Vec<String> = PRESETS.iter().map(|p| p.slug.to_owned()).collect();
    let projects = api.projects(&slugs)?;
    let by_slug: HashMap<String, Project> = projects.into_iter().map(|p| (p.slug.clone(), p)).collect();
    let lookups: Vec<(String, ContentKind)> = by_slug
        .values()
        .map(|p| (p.id.clone(), ContentKind::from_project_type(&p.project_type)))
        .collect();
    let lists = crate::resolve::fetch_versions(api, &lookups, target)?;
    Ok(PRESETS
        .iter()
        .map(|preset| {
            let project = by_slug.get(preset.slug).cloned();
            let kind = project.as_ref().map(|p| ContentKind::from_project_type(&p.project_type)).unwrap_or_default();
            let best = project
                .as_ref()
                .and_then(|p| lists.get(&p.id))
                .and_then(|l| pick_version(l, target, kind))
                .map(|v| v.version_number.clone());
            PresetItem { preset: *preset, kind, available: best.is_some(), version_number: best, project }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve::tests::FixtureApi;

    #[test]
    fn availability_per_item() {
        let mut api = FixtureApi::recorded();
        api.add_project("MF", "modernfix", "ModernFix", "mod");
        let mut v = api.add_version("MF", "mf1", "5.25", "2025-01-01", vec![]);
        v.game_versions = vec!["1.21.1".into()];
        api.versions.insert("MF".into(), vec![v]);
        let items = load(&api, &Target::fabric("1.21.11")).unwrap();
        assert_eq!(items.len(), PRESETS.len());
        let get = |s: &str| items.iter().find(|i| i.preset.slug == s).unwrap();
        assert!(get("sodium").available);
        assert!(get("polydium").available);
        assert!(!get("modernfix").available, "no 1.21.11 version");
        assert!(get("appleskin").project.is_none(), "not in the fixture set");
        assert!(GROUPS.iter().all(|g| PRESETS.iter().any(|p| &p.group == g)));
    }
}
