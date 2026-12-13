# vesper-build

Build mirror for Vesper (a Minecraft launcher + Fabric client mod). This repository only exists so
CI can build and test release snapshots; development happens elsewhere and no pull requests or issues
are taken here.

Every commit is one snapshot of the source, titled `sync <source commit>`. GitHub Actions builds it:

- `client` job: the Fabric client mod jar (Java 25, unit tests), published as the rolling
  `client-latest` release
- `launcher` jobs: Windows x64, macOS arm64 and Linux x64 builds of the launcher with that jar
  embedded, tests, packaging, and on Linux headless screenshots + an integration test

All rights reserved, see [LICENSE](LICENSE). The source is visible for build transparency only.
