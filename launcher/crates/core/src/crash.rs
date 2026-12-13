//! Crash assistant: reads the newest crash report (or the log tail) and names the mod that most
//! likely caused it. Heuristics, in order of confidence:
//! 1. Fabric loader's dependency errors ("Incompatible mods found!", "requires ... which is missing").
//! 2. A "Suspected Mod(s)" section (Fabric/NotEnoughCrashes style crash reports).
//! 3. Mixin failures ("Mixin apply for mod X failed", "mixins.json" config names).
//! 4. Mixin-injected frames in the stack trace (`handler$abc000$modid$method`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CrashSummary {
    /// First meaningful line ("Description: ..." or the exception).
    pub headline: String,
    /// Mod id that most likely caused the crash.
    pub culprit: Option<String>,
    /// Why we think so (one short line).
    pub evidence: String,
    pub report: Option<PathBuf>,
}

/// Newest file in `crash-reports/` modified at or after `since` (unix seconds).
pub fn newest_report(dir: &Path, since: i64) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    rd.flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
            (t + 2 >= since && m.is_file()).then_some((t, e.path()))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

const IGNORED_IDS: &[&str] = &["minecraft", "java", "fabricloader", "mixin", "mixinextras", "fabric", "net", "org", "com"];

fn ignored(id: &str) -> bool {
    IGNORED_IDS.contains(&id) || id.starts_with("fabric-") && id != "fabric-api" || id.len() < 2
}

pub fn analyze(text: &str) -> CrashSummary {
    let mut s = CrashSummary::default();
    s.headline = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("Description: ").map(str::to_owned))
        .or_else(|| text.lines().find(|l| l.contains("Exception") || l.contains("Error:")).map(|l| l.trim().to_owned()))
        .unwrap_or_default();

    // 1. Fabric loader dependency resolution.
    if let Some(i) = text.find("Incompatible mods found!").or_else(|| text.find("Incompatible mod set!")) {
        let block: Vec<&str> = text[i..].lines().skip(1).take(12).collect();
        for l in &block {
            if let Some(id) = quoted_mod_id(l) {
                s.culprit = Some(id);
                s.evidence = l.trim().trim_start_matches(['-', ' ']).to_owned();
                s.headline = "Mod dependency problem".into();
                return s;
            }
        }
    }

    // 2. Suspected mods section.
    for (i, l) in text.lines().enumerate() {
        let t = l.trim();
        if t.starts_with("Suspected Mod") {
            let rest = t.split_once(':').map(|(_, r)| r.trim()).unwrap_or("");
            let candidate = if rest.is_empty() || rest.eq_ignore_ascii_case("none") {
                text.lines().nth(i + 1).map(str::trim).unwrap_or("")
            } else {
                rest
            };
            if !candidate.is_empty() && !candidate.eq_ignore_ascii_case("none") && !candidate.starts_with("Unknown") {
                // "Sodium (sodium), Version: 0.8.15" -> sodium
                let id = candidate
                    .split_once('(')
                    .and_then(|(_, r)| r.split_once(')'))
                    .map(|(id, _)| id.trim().to_owned())
                    .unwrap_or_else(|| candidate.split([',', ' ']).next().unwrap_or("").to_lowercase());
                if !id.is_empty() && !ignored(&id) {
                    s.culprit = Some(id);
                    s.evidence = format!("Crash report: suspected mod {candidate}");
                    return s;
                }
            }
        }
    }

    // 3. Mixin failures.
    for l in text.lines() {
        if let Some(rest) = l.split("Mixin apply for mod ").nth(1) {
            let id: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
            if !id.is_empty() && !ignored(&id) {
                s.culprit = Some(id);
                s.evidence = l.trim().to_owned();
                return s;
            }
        }
    }

    // 4. Injected frames: count mod ids, the most frequent wins.
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for l in text.lines().map(str::trim).filter(|l| l.starts_with("at ")) {
        for part in l.split('$').collect::<Vec<_>>().windows(3) {
            // handler$zzc000$sodium$onRender -> ["handler", "zzc000", "sodium"]
            if matches!(part[0].rsplit('.').next(), Some("handler" | "redirect" | "wrapOperation" | "modify" | "localvar" | "constant"))
                || part[0].ends_with("handler")
            {
                let id = part[2].to_lowercase();
                if !ignored(&id) {
                    *counts.entry(id).or_default() += 1;
                }
            }
        }
        if let Some(cfg) = l.split('{').nth(1).and_then(|r| r.split(".mixins.json").next()).filter(|_| l.contains(".mixins.json")) {
            let id = cfg.rsplit([':', ' ']).next().unwrap_or(cfg).to_lowercase();
            if !ignored(&id) {
                *counts.entry(id).or_default() += 1;
            }
        }
    }
    if let Some((id, n)) = counts.into_iter().max_by_key(|(_, n)| *n) {
        s.evidence = format!("{n} stack frame(s) run code injected by {id}");
        s.culprit = Some(id);
    }
    s
}

/// `- Mod 'Sodium' (sodium) 0.8.15 is incompatible...` -> sodium
fn quoted_mod_id(line: &str) -> Option<String> {
    let after = line.split("Mod '").nth(1)?;
    let (_, rest) = after.split_once('\'')?;
    let id = rest.trim().strip_prefix('(')?.split(')').next()?.trim().to_owned();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_incompatibility() {
        let log = "[main/ERROR]: Incompatible mods found!\n - Mod 'Polydium (VulkanMod+)' (polydium) 1.4.42 is incompatible with any version of mod 'VulkanMod' (vulkanmod)\n";
        let s = analyze(log);
        assert_eq!(s.culprit.as_deref(), Some("polydium"));
        assert!(s.evidence.contains("incompatible"));
    }

    #[test]
    fn suspected_mods_section() {
        let report = "---- Minecraft Crash Report ----\nDescription: Rendering overlay\n\njava.lang.NullPointerException\n\nSuspected Mods: Sodium (sodium), Version: 0.8.15\n";
        let s = analyze(report);
        assert_eq!(s.headline, "Rendering overlay");
        assert_eq!(s.culprit.as_deref(), Some("sodium"));
        let none = analyze("Description: x\nSuspected Mods: NONE\n");
        assert_eq!(none.culprit, None);
    }

    #[test]
    fn injected_frames() {
        let report = "Description: Ticking\njava.lang.IllegalStateException: boom\n\tat net.minecraft.class_310.handler$zza000$zoomify$onTick(class_310.java:5000)\n\tat net.minecraft.class_310.handler$zzb000$zoomify$other(class_310.java:5001)\n\tat net.minecraft.class_310.handler$zzc000$sodium$x(class_310.java:1)\n\tat net.minecraft.class_310.method_1(class_310.java:1)\n";
        let s = analyze(report);
        assert_eq!(s.culprit.as_deref(), Some("zoomify"));
    }

    #[test]
    fn mixin_apply_failure() {
        let s = analyze("Caused by: org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: Mixin apply for mod appleskin failed appleskin.mixins.json:HudMixin");
        assert_eq!(s.culprit.as_deref(), Some("appleskin"));
    }

    #[test]
    fn newest_report_by_time() {
        let dir = tempfile::tempdir().unwrap();
        assert!(newest_report(dir.path(), 0).is_none());
        std::fs::write(dir.path().join("crash-a.txt"), "x").unwrap();
        assert!(newest_report(dir.path(), crate::now_unix() - 60).is_some());
        assert!(newest_report(dir.path(), crate::now_unix() + 3600).is_none());
    }
}
