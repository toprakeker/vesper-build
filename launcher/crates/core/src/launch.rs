//! Builds the `java ... MainClass ...` command line from a (merged) version JSON.
//!
//! The access token is never put into the argument list as text: arguments keep the
//! `${auth_access_token}` placeholder and the token is substituted only in
//! [`LaunchCommand::to_command`]. `Debug`/`Display` of a [`LaunchCommand`] are safe to log.

use crate::paths::{InstanceDirs, VesperDirs};
use crate::platform::Platform;
use crate::rules::Features;
use crate::secret::AccessToken;
use crate::version::VersionJson;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOKEN_PLACEHOLDER: &str = "${auth_access_token}";

/// The account the game runs as. Built by the auth crate from the Modrinth App account.
#[derive(Debug)]
pub struct LaunchAuth {
    pub username: String,
    /// Profile UUID; dashes are removed for the game.
    pub uuid: String,
    pub xuid: Option<String>,
    pub access_token: AccessToken,
}

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub java: PathBuf,
    pub max_memory_mb: u32,
    pub min_memory_mb: Option<u32>,
    pub extra_jvm_args: Vec<String>,
    /// Appended after the version's game arguments.
    pub extra_game_args: Vec<String>,
    pub fullscreen: bool,
    /// Pass the version's log4j config (XML events on stdout, for launchers that parse them).
    /// Off by default: the game's own config prints plain lines Vesper shows as they are.
    pub xml_logging: bool,
    pub resolution: Option<(u32, u32)>,
    /// Join this server right after the game starts (`--quickPlayMultiplayer host[:port]`).
    pub quick_play_server: Option<String>,
    pub launcher_name: String,
    pub launcher_version: String,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            java: PathBuf::from("java"),
            max_memory_mb: 4096,
            min_memory_mb: None,
            extra_jvm_args: Vec::new(),
            extra_game_args: Vec::new(),
            fullscreen: false,
            xml_logging: false,
            resolution: None,
            quick_play_server: None,
            launcher_name: "vesper".into(),
            launcher_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

pub struct LaunchCommand {
    pub program: PathBuf,
    /// JVM args, main class, game args; may contain the token placeholder.
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    token: AccessToken,
}

impl LaunchCommand {
    /// The process to spawn, with the real token substituted.
    pub fn to_command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.current_dir(&self.working_dir);
        for a in &self.args {
            if a.contains(TOKEN_PLACEHOLDER) {
                c.arg(a.replace(TOKEN_PLACEHOLDER, self.token.expose()));
            } else {
                c.arg(a);
            }
        }
        c
    }

    /// Args for logs/UI: token shown as `<redacted>`.
    pub fn display_args(&self) -> Vec<String> {
        self.args.iter().map(|a| a.replace(TOKEN_PLACEHOLDER, "<redacted>")).collect()
    }
}

impl std::fmt::Debug for LaunchCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchCommand")
            .field("program", &self.program)
            .field("args", &self.display_args())
            .field("working_dir", &self.working_dir)
            .field("token", &self.token)
            .finish()
    }
}

impl std::fmt::Display for LaunchCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.program.display())?;
        for a in self.display_args() {
            if a.contains(' ') { write!(f, " \"{a}\"")? } else { write!(f, " {a}")? }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LaunchError {
    #[error("version {0} has no client jar download")]
    NoClientJar(String),
    #[error("version {0} has no asset index")]
    NoAssetIndex(String),
    #[error("unknown placeholder {0} in launch arguments")]
    UnknownPlaceholder(String),
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Build the launch command. Pure: touches no files and no network.
pub fn build(
    version: &VersionJson,
    platform: &Platform,
    dirs: &VesperDirs,
    instance: &InstanceDirs,
    auth: LaunchAuth,
    opts: &LaunchOptions,
) -> Result<LaunchCommand, LaunchError> {
    if version.downloads.is_none() {
        return Err(LaunchError::NoClientJar(version.id.clone()));
    }
    let asset_index = version
        .asset_index
        .as_ref()
        .ok_or_else(|| LaunchError::NoAssetIndex(version.id.clone()))?;

    // Classpath: libraries in order, then the client jar (stored under the vanilla id).
    let client_id = version_jar_id(version);
    let mut cp: Vec<String> = version
        .library_files(platform)
        .iter()
        .map(|f| path_str(&f.local_path(&dirs.libraries())))
        .collect();
    cp.push(path_str(&dirs.versions().join(&client_id).join(format!("{client_id}.jar"))));
    let classpath = cp.join(platform.classpath_separator());

    let mut features = Features::default()
        .with("is_demo_user", false)
        .with("has_custom_resolution", opts.resolution.is_some())
        .with("has_quick_plays_support", false)
        .with("is_quick_play_multiplayer", opts.quick_play_server.is_some());
    features = features.with("is_quick_play_singleplayer", false).with("is_quick_play_realms", false);

    let uuid = auth.uuid.replace('-', "");
    let (w, h) = opts.resolution.unwrap_or((854, 480));
    let lookup = |key: &str| -> Option<Option<String>> {
        // Some(Some(v)) = substitute, Some(None) = known but absent (drop flag+value), None = unknown.
        Some(match key {
            "auth_player_name" => Some(auth.username.clone()),
            "version_name" => Some(version.id.clone()),
            "game_directory" => Some(path_str(&instance.game())),
            "assets_root" => Some(path_str(&dirs.assets())),
            "assets_index_name" => Some(asset_index.id.clone()),
            "auth_uuid" => Some(uuid.clone()),
            "auth_access_token" => Some(TOKEN_PLACEHOLDER.to_owned()),
            "user_type" => Some("msa".to_owned()),
            "version_type" => Some(if version.kind.is_empty() { "release".into() } else { version.kind.clone() }),
            "resolution_width" => Some(w.to_string()),
            "resolution_height" => Some(h.to_string()),
            "natives_directory" => Some(path_str(&instance.natives())),
            "launcher_name" => Some(opts.launcher_name.clone()),
            "launcher_version" => Some(opts.launcher_version.clone()),
            "classpath" => Some(classpath.clone()),
            "classpath_separator" => Some(platform.classpath_separator().to_owned()),
            "library_directory" => Some(path_str(&dirs.libraries())),
            "quickPlayMultiplayer" => opts.quick_play_server.clone(),
            "auth_xuid" => auth.xuid.clone(),
            "clientid" | "quickPlayPath" | "quickPlaySingleplayer" | "quickPlayRealms" => None,
            _ => return None,
        })
    };

    let mut jvm = Vec::new();
    jvm.push(format!("-Xmx{}M", opts.max_memory_mb));
    if let Some(min) = opts.min_memory_mb {
        jvm.push(format!("-Xms{min}M"));
    }
    let raw_jvm: Vec<String> = version.arguments.jvm.iter().flat_map(|a| a.resolve(platform, &features)).collect();
    jvm.extend(substitute_all(&raw_jvm, &lookup)?);
    if let Some(log) = version.logging.as_ref().and_then(|l| l.client.as_ref()).filter(|_| opts.xml_logging) {
        let cfg = dirs.assets().join("log_configs").join(&log.file.id);
        jvm.push(log.argument.replace("${path}", &path_str(&cfg)));
    }
    jvm.extend(opts.extra_jvm_args.iter().cloned());

    let raw_game: Vec<String> = version.arguments.game.iter().flat_map(|a| a.resolve(platform, &features)).collect();
    let mut game = substitute_all(&raw_game, &lookup)?;
    if opts.fullscreen && !game.iter().any(|a| a == "--fullscreen") {
        game.push("--fullscreen".into());
    }
    game.extend(opts.extra_game_args.iter().cloned());

    let mut args = jvm;
    args.push(version.main_class.clone());
    args.extend(game);

    Ok(LaunchCommand {
        program: opts.java.clone(),
        args,
        working_dir: instance.game(),
        token: auth.access_token,
    })
}

/// The id whose jar is the client: the vanilla parent for loader profiles.
fn version_jar_id(v: &VersionJson) -> String {
    // After merge the id is the loader's (`fabric-loader-x-1.21.11`); the jar belongs to the
    // vanilla version named by the asset index's owner. Fabric ids end with `-<game>`.
    if v.id.starts_with("fabric-loader-") {
        if let Some(game) = v.id.rsplit_once('-').map(|(_, g)| g) {
            return game.to_owned();
        }
    }
    v.id.clone()
}

/// Substitute `${...}` placeholders. A `--flag` followed by a value whose placeholder is known
/// but absent is dropped together with the flag.
fn substitute_all(
    raw: &[String],
    lookup: &dyn Fn(&str) -> Option<Option<String>>,
) -> Result<Vec<String>, LaunchError> {
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    for arg in raw {
        match substitute(arg, lookup)? {
            Some(v) => out.push(v),
            None => {
                if out.last().is_some_and(|prev| prev.starts_with("--")) {
                    out.pop();
                }
            }
        }
    }
    Ok(out)
}

fn substitute(arg: &str, lookup: &dyn Fn(&str) -> Option<Option<String>>) -> Result<Option<String>, LaunchError> {
    let mut out = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return Ok(Some(out));
        };
        let key = &after[..end];
        match lookup(key) {
            Some(Some(v)) => out.push_str(&v),
            Some(None) => return Ok(None),
            None => return Err(LaunchError::UnknownPlaceholder(key.to_owned())),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::VesperDirs;
    use crate::platform::{Arch, Os};

    const V: &str = include_str!("../tests/fixtures/1.21.11.json");
    const FABRIC: &str = include_str!("../tests/fixtures/fabric_profile_1.21.11.json");
    const FAKE_TOKEN: &str = "fake.test-token.value";

    fn auth() -> LaunchAuth {
        LaunchAuth {
            username: "Steve".into(),
            uuid: "069a79f4-44e9-4726-a5be-fca90e38aaf5".into(),
            xuid: None,
            access_token: AccessToken::new(FAKE_TOKEN.into()),
        }
    }

    fn merged() -> VersionJson {
        let v: VersionJson = serde_json::from_str(V).unwrap();
        v.merge_child(serde_json::from_str(FABRIC).unwrap()).unwrap()
    }

    fn cmd(platform: Platform, opts: &LaunchOptions) -> LaunchCommand {
        let dirs = VesperDirs::under(Path::new("/data"), platform.os);
        let inst = dirs.instance("vesper");
        build(&merged(), &platform, &dirs, &inst, auth(), opts).unwrap()
    }

    const LINUX: Platform = Platform { os: Os::Linux, arch: Arch::X86_64 };
    const MAC: Platform = Platform { os: Os::MacOs, arch: Arch::Aarch64 };

    fn value_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str())
    }

    #[test]
    fn fabric_linux_command() {
        let c = cmd(LINUX, &LaunchOptions { max_memory_mb: 6144, xml_logging: true, ..Default::default() });
        // The test host may be Windows, where PathBuf joins with `\`; compare with `/`.
        let normalized: Vec<String> = c.args.iter().map(|s| s.replace('\\', "/")).collect();
        let a = &normalized;
        assert_eq!(a[0], "-Xmx6144M");
        let main = a.iter().position(|x| x == "net.fabricmc.loader.impl.launch.knot.KnotClient").unwrap();
        let cp = value_after(a, "-cp").unwrap();
        assert!(cp.contains("/data/vesper/meta/libraries/net/fabricmc/fabric-loader/"));
        assert!(cp.ends_with("/data/vesper/meta/versions/1.21.11/1.21.11.jar"));
        assert!(cp.contains("natives-linux") && !cp.contains("natives-windows"));
        assert!(!cp.contains(';'));
        assert_eq!(value_after(a, "--username"), Some("Steve"));
        assert_eq!(value_after(a, "--uuid"), Some("069a79f444e94726a5befca90e38aaf5"));
        assert_eq!(value_after(a, "--accessToken"), Some(TOKEN_PLACEHOLDER));
        assert_eq!(value_after(a, "--assetIndex"), Some("29"));
        assert_eq!(value_after(a, "--gameDir"), Some("/data/vesper/instances/vesper/minecraft"));
        assert_eq!(value_after(a, "--versionType"), Some("release"));
        assert!(a.iter().any(|x| x == "-Djava.library.path=/data/vesper/instances/vesper/natives"));
        assert!(a.iter().any(|x| x.starts_with("-Dlog4j.configurationFile=") && x.ends_with("client-1.21.2.xml")));
        assert!(a.iter().any(|x| x == "-Dminecraft.launcher.brand=vesper"));
        // Absent values drop their flag; nothing unresolved remains.
        assert!(!a.iter().any(|x| x == "--clientId" || x == "--xuid" || x == "--demo" || x == "--width"));
        assert!(a[..main].iter().all(|x| !x.contains("${")));
        assert!(a.iter().all(|x| !x.contains("${") || x == TOKEN_PLACEHOLDER));
    }

    #[test]
    fn plain_logging_by_default() {
        let c = cmd(LINUX, &LaunchOptions::default());
        assert!(!c.args.iter().any(|x| x.starts_with("-Dlog4j.configurationFile=")));
    }

    #[test]
    fn mac_gets_start_on_first_thread() {
        let c = cmd(MAC, &LaunchOptions::default());
        assert!(c.args.iter().any(|x| x == "-XstartOnFirstThread"));
        let cp = value_after(&c.args, "-cp").unwrap();
        assert!(cp.contains("natives-macos-arm64"));
    }

    #[test]
    fn windows_classpath_separator() {
        let c = cmd(Platform { os: Os::Windows, arch: Arch::X86_64 }, &LaunchOptions::default());
        let cp = value_after(&c.args, "-cp").unwrap();
        assert!(cp.contains(';'));
        assert!(c.args.iter().any(|x| x.starts_with("-XX:HeapDumpPath=")));
    }

    #[test]
    fn optional_features() {
        let c = cmd(LINUX, &LaunchOptions {
            resolution: Some((1920, 1080)),
            quick_play_server: Some("play.example.net".into()),
            ..Default::default()
        });
        assert_eq!(value_after(&c.args, "--width"), Some("1920"));
        assert_eq!(value_after(&c.args, "--quickPlayMultiplayer"), Some("play.example.net"));
        let mut with_xuid = auth();
        with_xuid.xuid = Some("2535400000000000".into());
        let dirs = VesperDirs::under(Path::new("/d"), Os::Linux);
        let c = build(&merged(), &LINUX, &dirs, &dirs.instance("x"), with_xuid, &LaunchOptions::default()).unwrap();
        assert_eq!(value_after(&c.args, "--xuid"), Some("2535400000000000"));
    }

    #[test]
    fn extra_game_args_and_fullscreen() {
        let c = cmd(LINUX, &LaunchOptions { fullscreen: true, extra_game_args: vec!["--demoX".into()], ..Default::default() });
        let n = c.args.len();
        assert_eq!(&c.args[n - 2..], ["--fullscreen", "--demoX"]);
    }

    #[test]
    fn token_only_in_spawned_command() {
        let c = cmd(LINUX, &LaunchOptions::default());
        assert!(!format!("{c:?}").contains(FAKE_TOKEN));
        assert!(!format!("{c}").contains(FAKE_TOKEN));
        assert!(format!("{c}").contains("--accessToken <redacted>"));
        let spawned: Vec<String> = c.to_command().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(value_after(&spawned, "--accessToken"), Some(FAKE_TOKEN));
    }

    #[test]
    fn unknown_placeholder_is_an_error() {
        let mut v = merged();
        v.arguments.game.push(crate::version::Argument::Plain("${surprise}".into()));
        let dirs = VesperDirs::under(Path::new("/d"), Os::Linux);
        let e = build(&v, &LINUX, &dirs, &dirs.instance("x"), auth(), &LaunchOptions::default()).unwrap_err();
        assert_eq!(e, LaunchError::UnknownPlaceholder("surprise".into()));
    }
}
