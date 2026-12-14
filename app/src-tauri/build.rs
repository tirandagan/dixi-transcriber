const COMMANDS: &[&str] = &[
    "get_status", "get_settings", "set_settings", "list_history", "acknowledge", "copy_text",
    "paste_again", "teach", "reload_rules", "get_dictionary", "set_dictionary", "get_corrections",
    "set_corrections", "get_prompt", "set_prompt", "run_eval", "download_models", "check_permissions",
    "open_permission_settings", "capture_hotkey", "test_recording", "set_paused", "open_main", "quit",
];

fn main() {
    // ggml-metal uses `@available` checks, which clang compiles to `__isPlatformVersionAtLeast`
    // from its runtime library; rustc links with -nodefaultlibs, so point at Xcode's copy.
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("xcrun").args(["-f", "clang"]).output() {
            let clang = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Some(bin) = std::path::Path::new(&clang).parent() {
                let lib = bin.join("../lib/clang");
                if let Ok(entries) = std::fs::read_dir(&lib) {
                    for e in entries.flatten() {
                        let darwin = e.path().join("lib/darwin");
                        if darwin.join("libclang_rt.osx.a").exists() {
                            println!("cargo:rustc-link-search=native={}", darwin.display());
                            println!("cargo:rustc-link-lib=static=clang_rt.osx");
                            break;
                        }
                    }
                }
            }
        }
    }
    // Declaring the app's commands makes them subject to capabilities (permissions/app.toml).
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
