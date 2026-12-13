//! The OS/arch the launcher runs on, in Mojang's vocabulary.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    X86,
    Aarch64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Platform {
    pub fn current() -> Self {
        let os = if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        };
        let arch = if cfg!(target_arch = "aarch64") {
            Arch::Aarch64
        } else if cfg!(target_arch = "x86") {
            Arch::X86
        } else {
            Arch::X86_64
        };
        Platform { os, arch }
    }

    /// `os.name` in version JSON rules.
    pub fn mojang_os_name(&self) -> &'static str {
        match self.os {
            Os::Windows => "windows",
            Os::MacOs => "osx",
            Os::Linux => "linux",
        }
    }

    /// `os.arch` in version JSON rules ("x86" means 32-bit x86 there).
    pub fn mojang_arch(&self) -> &'static str {
        match self.arch {
            Arch::X86_64 => "x86_64",
            Arch::X86 => "x86",
            Arch::Aarch64 => "arm64",
        }
    }

    /// Key in Mojang's Java runtime manifest (`all.json`). Linux arm64 has none.
    pub fn java_runtime_key(&self) -> Option<&'static str> {
        Some(match (self.os, self.arch) {
            (Os::Windows, Arch::X86_64) => "windows-x64",
            (Os::Windows, Arch::X86) => "windows-x86",
            (Os::Windows, Arch::Aarch64) => "windows-arm64",
            (Os::MacOs, Arch::Aarch64) => "mac-os-arm64",
            (Os::MacOs, _) => "mac-os",
            (Os::Linux, Arch::X86_64) => "linux",
            (Os::Linux, Arch::X86) => "linux-i386",
            (Os::Linux, Arch::Aarch64) => return None,
        })
    }

    pub fn classpath_separator(&self) -> &'static str {
        if self.os == Os::Windows { ";" } else { ":" }
    }

    /// Name of the java binary inside a runtime's `bin/` (javaw on Windows: no console window).
    pub fn java_binary(&self) -> &'static str {
        if self.os == Os::Windows { "javaw.exe" } else { "java" }
    }
}
