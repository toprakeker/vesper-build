//! Generates the `Tokens` Slint global from design/tokens.json, keeps the Kotlin copy for the
//! in-game client in sync, then compiles the .slint UI.

use std::path::PathBuf;

#[path = "build_winres.rs"]
mod build_winres;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let design = manifest.join("../../../design");
    let tokens_path = design.join("tokens.json");
    println!("cargo:rerun-if-changed={}", tokens_path.display());

    let json = std::fs::read_to_string(&tokens_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", tokens_path.display()));
    let tokens = vesper_tokens::Tokens::from_json(&json).unwrap_or_else(|e| panic!("{e}"));

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("generated");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("tokens.slint"), tokens.to_slint()).unwrap();

    // Kotlin object for the client mod. Only rewritten when it changed; failures (read-only
    // checkout) are not fatal because a unit test catches a stale file.
    let kt = design.join("generated/VesperTokens.kt");
    println!("cargo:rerun-if-changed={}", kt.display());
    let kotlin = tokens.to_kotlin(vesper_tokens::KOTLIN_PACKAGE);
    if std::fs::read_to_string(&kt).ok().as_deref() != Some(kotlin.as_str()) {
        let _ = std::fs::create_dir_all(kt.parent().unwrap());
        if let Err(e) = std::fs::write(&kt, kotlin) {
            println!("cargo:warning=could not update {}: {e}", kt.display());
        }
    }

    // App icon + version info into Vesper.exe (Windows/MSVC only).
    build_winres::embed(&manifest.join("../../assets/icon/vesper.ico"), env!("CARGO_PKG_VERSION"));

    // The Vesper client mod jar built by CI (VESPER_CLIENT_JAR=path) is compiled into the launcher.
    println!("cargo::rustc-check-cfg=cfg(vesper_client_jar)");
    println!("cargo:rerun-if-env-changed=VESPER_CLIENT_JAR");
    if let Some(jar) = std::env::var_os("VESPER_CLIENT_JAR").map(PathBuf::from).filter(|p| p.is_file()) {
        let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("vesper-client.jar");
        std::fs::copy(&jar, &dest).expect("copy Vesper client jar");
        let name = jar.file_name().unwrap().to_string_lossy().into_owned();
        println!("cargo:rustc-env=VESPER_CLIENT_JAR_NAME={name}");
        println!("cargo:rustc-cfg=vesper_client_jar");
        println!("cargo:rerun-if-changed={}", jar.display());
    }

    // Turkish (default) + English: ui strings use @tr, translations/tr/LC_MESSAGES/vesper.po.
    println!("cargo:rerun-if-changed=translations");
    let config = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec![out])
        .with_bundled_translations(manifest.join("translations"))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        // Element type names/ids for the UI test report (debug builds, or VESPER_UI_DEBUG_INFO=1).
        .with_debug_info(std::env::var("PROFILE").as_deref() == Ok("debug") || std::env::var_os("VESPER_UI_DEBUG_INFO").is_some());
    println!("cargo:rerun-if-env-changed=VESPER_UI_DEBUG_INFO");
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint compile failed");
}
