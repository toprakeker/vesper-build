//! Mojang's Java runtime manifest (the one the official launcher uses).
//!
//! `all.json` maps platform key -> component (`java-runtime-delta` = Java 21, ...) -> list of
//! builds. Each build points to a per-file manifest (`manifest.json`) listing every file of the
//! runtime with its download URL and sha1.

use crate::platform::Platform;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const JAVA_RUNTIME_ALL_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// platform key -> component -> builds
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct JavaRuntimeIndex(pub BTreeMap<String, BTreeMap<String, Vec<RuntimeBuild>>>);

#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeBuild {
    pub manifest: RuntimeManifestRef,
    pub version: RuntimeVersion,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeManifestRef {
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeVersion {
    pub name: String,
    pub released: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaLookup<'a> {
    /// Mojang ships this runtime for this platform.
    Mojang(&'a RuntimeBuild),
    /// Platform has no Mojang runtime (Linux arm64): use Adoptium for this major version.
    Adoptium { major: u32 },
}

impl PartialEq for RuntimeBuild {
    fn eq(&self, other: &Self) -> bool {
        self.manifest.sha1 == other.manifest.sha1
    }
}
impl Eq for RuntimeBuild {}

impl JavaRuntimeIndex {
    /// Runtime for a version's `javaVersion` (component + major) on a platform.
    pub fn lookup(&self, platform: &Platform, component: &str, major: u32) -> JavaLookup<'_> {
        platform
            .java_runtime_key()
            .and_then(|key| self.0.get(key))
            .and_then(|components| components.get(component))
            .and_then(|builds| builds.first())
            .map(JavaLookup::Mojang)
            .unwrap_or(JavaLookup::Adoptium { major })
    }
}

/// Adoptium API URL for a JRE build when Mojang has none (e.g. Linux arm64).
pub fn adoptium_url(platform: &Platform, major: u32) -> String {
    use crate::platform::{Arch, Os};
    let os = match platform.os {
        Os::Windows => "windows",
        Os::MacOs => "mac",
        Os::Linux => "linux",
    };
    let arch = match platform.arch {
        Arch::X86_64 => "x64",
        Arch::X86 => "x86",
        Arch::Aarch64 => "aarch64",
    };
    format!(
        "https://api.adoptium.net/v3/binary/latest/{major}/ga/{os}/{arch}/jre/hotspot/normal/eclipse"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Arch, Os};

    const ALL: &str = include_str!("../tests/fixtures/java_runtime_all.json");

    fn index() -> JavaRuntimeIndex {
        serde_json::from_str(ALL).unwrap()
    }

    #[test]
    fn java21_on_each_desktop() {
        let idx = index();
        for p in [
            Platform { os: Os::Windows, arch: Arch::X86_64 },
            Platform { os: Os::MacOs, arch: Arch::Aarch64 },
            Platform { os: Os::MacOs, arch: Arch::X86_64 },
            Platform { os: Os::Linux, arch: Arch::X86_64 },
        ] {
            match idx.lookup(&p, "java-runtime-delta", 21) {
                JavaLookup::Mojang(b) => {
                    assert!(b.version.name.starts_with("21."), "{p:?}: {}", b.version.name);
                    assert!(b.manifest.url.starts_with("https://piston-meta.mojang.com/"));
                }
                other => panic!("{p:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn linux_arm64_falls_back_to_adoptium() {
        let p = Platform { os: Os::Linux, arch: Arch::Aarch64 };
        assert_eq!(index().lookup(&p, "java-runtime-delta", 21), JavaLookup::Adoptium { major: 21 });
        assert!(adoptium_url(&p, 21).contains("/21/ga/linux/aarch64/jre/"));
    }

    #[test]
    fn unknown_component_falls_back() {
        let p = Platform { os: Os::Windows, arch: Arch::X86_64 };
        assert_eq!(index().lookup(&p, "java-runtime-zeta", 25), JavaLookup::Adoptium { major: 25 });
    }
}
