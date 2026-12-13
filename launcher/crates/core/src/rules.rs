//! Mojang `rules` on libraries and arguments.
//!
//! Semantics (same as the vanilla launcher): with no rules the item is allowed. With rules it
//! starts disallowed and every rule that matches sets the result to its action.

use crate::platform::Platform;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Rule {
    pub action: Action,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<BTreeMap<String, bool>>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    /// Regex on the OS version. Only used by very old versions; treated as matching.
    pub version: Option<String>,
}

/// Launcher features referenced by argument rules (`has_custom_resolution`, `is_quick_play_*`...).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Features(pub BTreeMap<String, bool>);

impl Features {
    pub fn with(mut self, name: &str, on: bool) -> Self {
        self.0.insert(name.to_owned(), on);
        self
    }
    fn get(&self, name: &str) -> bool {
        self.0.get(name).copied().unwrap_or(false)
    }
}

impl Rule {
    fn matches(&self, platform: &Platform, features: &Features) -> bool {
        if let Some(os) = &self.os {
            if let Some(name) = &os.name {
                if name != platform.mojang_os_name() {
                    return false;
                }
            }
            if let Some(arch) = &os.arch {
                if arch != platform.mojang_arch() {
                    return false;
                }
            }
        }
        if let Some(fs) = &self.features {
            if fs.iter().any(|(k, want)| features.get(k) != *want) {
                return false;
            }
        }
        true
    }
}

pub fn allowed(rules: Option<&[Rule]>, platform: &Platform, features: &Features) -> bool {
    let Some(rules) = rules else { return true };
    if rules.is_empty() {
        return true;
    }
    let mut ok = false;
    for r in rules {
        if r.matches(platform, features) {
            ok = r.action == Action::Allow;
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Arch, Os};

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    const WIN: Platform = Platform { os: Os::Windows, arch: Arch::X86_64 };
    const MAC: Platform = Platform { os: Os::MacOs, arch: Arch::Aarch64 };
    const LINUX32: Platform = Platform { os: Os::Linux, arch: Arch::X86 };

    #[test]
    fn os_allow() {
        let r = rules(r#"[{"action":"allow","os":{"name":"osx"}}]"#);
        assert!(allowed(Some(&r), &MAC, &Features::default()));
        assert!(!allowed(Some(&r), &WIN, &Features::default()));
    }

    #[test]
    fn allow_all_but_disallow_os() {
        let r = rules(r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#);
        assert!(allowed(Some(&r), &WIN, &Features::default()));
        assert!(!allowed(Some(&r), &MAC, &Features::default()));
    }

    #[test]
    fn arch_and_features() {
        let r = rules(r#"[{"action":"allow","os":{"arch":"x86"}}]"#);
        assert!(allowed(Some(&r), &LINUX32, &Features::default()));
        assert!(!allowed(Some(&r), &WIN, &Features::default()));
        let r = rules(r#"[{"action":"allow","features":{"has_custom_resolution":true}}]"#);
        assert!(!allowed(Some(&r), &WIN, &Features::default()));
        let f = Features::default().with("has_custom_resolution", true);
        assert!(allowed(Some(&r), &WIN, &f));
    }

    #[test]
    fn no_rules_means_allowed() {
        assert!(allowed(None, &WIN, &Features::default()));
        assert!(allowed(Some(&[]), &WIN, &Features::default()));
    }
}
