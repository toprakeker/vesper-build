//! Metadata client for Mojang, Fabric and Java runtime manifests.
//!
//! Transport is a trait so tests run on recorded fixtures with no network.

use crate::java::{JAVA_RUNTIME_ALL_URL, JavaRuntimeIndex};
use crate::version::{
    FabricLoaderEntry, ManifestEntry, VERSION_MANIFEST_URL, VersionJson, VersionManifest,
    fabric_loaders_url, fabric_profile_url,
};
use crate::{Error, Result};
use serde::de::DeserializeOwned;

/// Blocking GET returning the body bytes.
pub trait HttpGet {
    fn get(&self, url: &str) -> Result<Vec<u8>>;
}

impl<T: HttpGet + ?Sized> HttpGet for &T {
    fn get(&self, url: &str) -> Result<Vec<u8>> {
        (**self).get(url)
    }
}

pub struct MetaClient<H: HttpGet> {
    http: H,
}

impl MetaClient<crate::http::UreqHttp> {
    pub fn online() -> Self {
        Self { http: crate::http::UreqHttp::default() }
    }
}

impl<H: HttpGet> MetaClient<H> {
    pub fn new(http: H) -> Self {
        Self { http }
    }

    pub fn http(&self) -> &H {
        &self.http
    }

    fn json<T: DeserializeOwned>(&self, url: &str, expect_sha1: Option<&str>) -> Result<T> {
        let body = self.http.get(url)?;
        if let Some(expected) = expect_sha1 {
            let actual = crate::sha1_hex(&body);
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(Error::Sha1Mismatch { what: url.to_owned(), expected: expected.to_owned(), actual });
            }
        }
        serde_json::from_slice(&body).map_err(|source| Error::Json { what: url.to_owned(), source })
    }

    pub fn version_manifest(&self) -> Result<VersionManifest> {
        self.json(VERSION_MANIFEST_URL, None)
    }

    /// Version JSON, verified against the manifest's sha1.
    pub fn version(&self, entry: &ManifestEntry) -> Result<VersionJson> {
        self.json(&entry.url, Some(&entry.sha1))
    }

    pub fn fabric_loaders(&self, game: &str) -> Result<Vec<FabricLoaderEntry>> {
        self.json(&fabric_loaders_url(game), None)
    }

    pub fn fabric_profile(&self, game: &str, loader: &str) -> Result<VersionJson> {
        self.json(&fabric_profile_url(game, loader), None)
    }

    pub fn java_runtimes(&self) -> Result<JavaRuntimeIndex> {
        self.json(JAVA_RUNTIME_ALL_URL, None)
    }

    /// Vanilla `game` version with the latest stable Fabric loader merged on top.
    pub fn fabric_version(&self, game: &str) -> Result<VersionJson> {
        let manifest = self.version_manifest()?;
        let entry = manifest
            .find(game)
            .ok_or_else(|| Error::NotFound(format!("Minecraft {game} in version manifest")))?;
        let vanilla = self.version(entry)?;
        let loaders = self.fabric_loaders(game)?;
        let loader = crate::version::latest_stable_loader(&loaders)
            .ok_or_else(|| Error::NotFound(format!("stable Fabric loader for {game}")))?;
        let profile = self.fabric_profile(game, loader)?;
        vanilla.merge_child(profile)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    /// URL -> recorded body. Unknown URLs fail like a 404.
    pub struct FixtureHttp(pub HashMap<String, Vec<u8>>);

    impl HttpGet for FixtureHttp {
        fn get(&self, url: &str) -> Result<Vec<u8>> {
            self.0.get(url).cloned().ok_or_else(|| Error::Http { url: url.into(), message: "404 (no fixture)".into(), status: Some(404) })
        }
    }

    pub fn fixtures() -> FixtureHttp {
        let manifest = include_bytes!("../tests/fixtures/version_manifest_v2.json").to_vec();
        let m: VersionManifest = serde_json::from_slice(&manifest).unwrap();
        let v_url = m.find("1.21.11").unwrap().url.clone();
        let mut map = HashMap::new();
        map.insert(VERSION_MANIFEST_URL.to_owned(), manifest);
        map.insert(v_url, include_bytes!("../tests/fixtures/1.21.11.json").to_vec());
        map.insert(fabric_loaders_url("1.21.11"), include_bytes!("../tests/fixtures/fabric_loaders_1.21.11.json").to_vec());
        let loaders: Vec<FabricLoaderEntry> =
            serde_json::from_slice(include_bytes!("../tests/fixtures/fabric_loaders_1.21.11.json")).unwrap();
        let loader = crate::version::latest_stable_loader(&loaders).unwrap();
        map.insert(
            fabric_profile_url("1.21.11", loader),
            include_bytes!("../tests/fixtures/fabric_profile_1.21.11.json").to_vec(),
        );
        map.insert(JAVA_RUNTIME_ALL_URL.to_owned(), include_bytes!("../tests/fixtures/java_runtime_all.json").to_vec());
        FixtureHttp(map)
    }

    #[test]
    fn fabric_version_end_to_end_offline() {
        let client = MetaClient::new(fixtures());
        let v = client.fabric_version("1.21.11").unwrap();
        assert_eq!(v.main_class, "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert!(client.java_runtimes().is_ok());
        assert!(matches!(client.fabric_version("9.9.9"), Err(Error::NotFound(_))));
    }

    #[test]
    fn sha1_mismatch_is_rejected() {
        let mut http = fixtures();
        let m: VersionManifest =
            serde_json::from_slice(&http.0[VERSION_MANIFEST_URL]).unwrap();
        let entry = m.find("1.21.11").unwrap().clone();
        http.0.insert(entry.url.clone(), b"{\"tampered\":true}".to_vec());
        let client = MetaClient::new(http);
        assert!(matches!(client.version(&entry), Err(Error::Sha1Mismatch { .. })));
    }
}
