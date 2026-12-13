//! `options.txt`: one `key:value` per line. Settings-only imports copy chosen groups of keys from
//! the source into the target file and keep everything else (and the target's `version:` line).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Keybinds,
    Video,
    Sound,
}

/// Video settings Minecraft 1.14-1.21 and 26.x write (unknown keys are simply never matched).
const VIDEO: &[&str] = &[
    "graphicsMode",
    "fancyGraphics",
    "renderDistance",
    "simulationDistance",
    "maxFps",
    "enableVsync",
    "fov",
    "fovEffectScale",
    "gamma",
    "guiScale",
    "fullscreen",
    "fullscreenResolution",
    "ao",
    "biomeBlendRadius",
    "renderClouds",
    "cloudRange",
    "particles",
    "mipmapLevels",
    "entityShadows",
    "entityDistanceScaling",
    "screenEffectScale",
    "darknessEffectScale",
    "glintSpeed",
    "glintStrength",
    "damageTiltStrength",
    "bobView",
    "prioritizeChunkUpdates",
    "chunkUpdates",
    "attackIndicator",
    "showAutosaveIndicator",
    "menuBackgroundBlurriness",
    "inactivityFpsLimit",
    "textureFiltering",
    "maxAnisotropyBit",
    "chunkSectionFadeInTime",
    "vignette",
    "improvedTransparency",
];

pub fn group_of(key: &str) -> Option<Group> {
    if key.starts_with("key_") {
        Some(Group::Keybinds)
    } else if key.starts_with("soundCategory_") || key == "soundDevice" || key == "directionalAudio" {
        Some(Group::Sound)
    } else if VIDEO.contains(&key) {
        Some(Group::Video)
    } else {
        None
    }
}

/// `(key, value)` pairs in file order; lines without `:` are dropped.
pub fn parse(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.to_owned(), v.trim_end_matches('\r').to_owned()))
        .collect()
}

/// Number of keys per group in a file.
pub fn count(text: &str, group: Group) -> usize {
    parse(text).iter().filter(|(k, _)| group_of(k) == Some(group)).count()
}

/// Target text with the picked groups' keys taken from `source`. Returns the new text and how many
/// keys changed or were added.
pub fn merge(target: &str, source: &str, groups: &[Group]) -> (String, usize) {
    let wanted = |k: &str| group_of(k).is_some_and(|g| groups.contains(&g));
    let src: Vec<(String, String)> = parse(source).into_iter().filter(|(k, _)| wanted(k)).collect();
    let mut lines: Vec<(String, String)> = parse(target);
    let mut changed = 0;
    for (k, v) in src {
        match lines.iter_mut().find(|(tk, _)| *tk == k) {
            Some(slot) if slot.1 != v => {
                slot.1 = v;
                changed += 1;
            }
            Some(_) => {}
            None => {
                lines.push((k, v));
                changed += 1;
            }
        }
    }
    let mut out = String::new();
    for (k, v) in lines {
        out.push_str(&k);
        out.push(':');
        out.push_str(&v);
        out.push('\n');
    }
    (out, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_keeps_other_keys() {
        let target = "version:4671\nfov:0.0\nkey_key.jump:key.keyboard.space\nlang:tr_tr\n";
        let source = "version:3955\nfov:0.5\nrenderDistance:16\nkey_key.jump:key.keyboard.v\nkey_key.zoom:key.keyboard.c\nsoundCategory_music:0.0\nlang:en_us\n";
        let (out, n) = merge(target, source, &[Group::Keybinds, Group::Video]);
        assert_eq!(n, 4, "{out}");
        assert!(out.starts_with("version:4671\n"), "target version kept");
        assert!(out.contains("fov:0.5\n") && out.contains("renderDistance:16\n"));
        assert!(out.contains("key_key.jump:key.keyboard.v\n") && out.contains("key_key.zoom:key.keyboard.c\n"));
        assert!(out.contains("lang:tr_tr\n"), "not in a picked group");
        assert!(!out.contains("soundCategory_music"), "sound not picked");
        assert_eq!(count(source, Group::Keybinds), 2);
        assert_eq!(count(source, Group::Sound), 1);
        let (_, none) = merge(&out, source, &[Group::Keybinds]);
        assert_eq!(none, 0);
    }
}
