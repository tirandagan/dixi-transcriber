// Every command in lib.rs's generate_handler! must be listed here and in permissions/app.toml:
// with an app manifest, Tauri rejects any command the ACL does not allow (tests/acl.rs checks).
const COMMANDS: &[&str] = &[
    "get_status", "get_settings", "set_settings", "list_history", "acknowledge", "copy_text",
    "paste_again", "teach", "reload_rules", "get_dictionary", "set_dictionary", "get_corrections",
    "set_corrections", "get_prompt", "set_prompt", "run_eval", "download_models", "check_permissions",
    "open_permission_settings", "capture_hotkey", "test_recording", "set_paused", "open_main",
    "quit", "paste_as_spoken", "reject_change", "remove_correction", "restore_correction",
    "get_kept", "forget_kept", "get_footprint", "open_about", "delete_history", "clear_history"
];

use std::path::{Path, PathBuf};

#[path = "build_support.rs"]
mod build_support;
use build_support::GpuBuild;

/// transcribe-cpp is built `shared` (see Cargo.toml): libtranscribe and its own ggml are shared
/// libraries, so they never collide with llama-cpp-sys-2's static ggml. Copy the ones the loader
/// asks for (each under its install name / SONAME) next to the binary, for `cargo run` and
/// `--selftest`, and into `native/`, which the per-OS tauri.*.conf.json files bundle:
/// macOS Contents/Frameworks, Linux /usr/lib/Dixi (AppImage and deb), Windows next to dixi.exe.
fn stage_transcribe_libs() {
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_RUNTIME_DIR");
    let Some(runtime) = std::env::var_os("DEP_TRANSCRIBE_RUNTIME_DIR").map(PathBuf::from) else {
        panic!("DEP_TRANSCRIBE_RUNTIME_DIR unset: transcribe-cpp must be built with the `shared` feature");
    };
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let is_lib = |name: &str| match os.as_str() {
        "macos" => name.ends_with(".dylib"),
        "windows" => name.ends_with(".dll"),
        _ => name.contains(".so"),
    };
    // The loadable name: a real file is wanted under the name of the symlink pointing straight at it
    // (libggml.1.dylib -> libggml.1.1.0.dylib, libggml.so.1 -> libggml.so.1.1.0); a file nothing
    // points at (every Windows DLL) under its own name. The unversioned dev symlinks are skipped.
    let entries: Vec<PathBuf> = std::fs::read_dir(&runtime)
        .unwrap_or_else(|e| panic!("read {}: {e}", runtime.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_lib))
        .collect();
    let mut wanted: Vec<(PathBuf, String)> = Vec::new();
    for real in entries.iter().filter(|p| !p.is_symlink()) {
        let real_name = real.file_name().unwrap().to_str().unwrap().to_string();
        let alias = entries.iter().find(|l| {
            l.is_symlink() && std::fs::read_link(l).is_ok_and(|t| t.file_name().and_then(|n| n.to_str()) == Some(real_name.as_str()))
        });
        let name = alias.map_or(real_name, |l| l.file_name().unwrap().to_str().unwrap().to_string());
        wanted.push((real.clone(), name));
    }
    assert!(!wanted.is_empty(), "no shared libraries under {}", runtime.display());

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let native = manifest.join("native");
    let _ = std::fs::remove_dir_all(&native);
    std::fs::create_dir_all(&native).expect("create native/");
    // The profile dir (target/<profile>, or target/<triple>/<profile>) is the parent of OUT_DIR's `build`.
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent);
    for (src, name) in &wanted {
        copy(src, &native.join(name));
        if let Some(profile) = profile {
            copy(src, &profile.join(name));
        }
    }
    if gpu_build() == GpuBuild::Cuda {
        stage_cuda_runtime(&os, &native, profile);
    }

    // bundle.macOS.frameworks takes no globs: fail here, not in a broken .app, when a version bump
    // renames a library.
    if os == "macos" {
        let conf = std::fs::read_to_string(manifest.join("tauri.macos.conf.json")).expect("read tauri.macos.conf.json");
        for (_, name) in &wanted {
            assert!(conf.contains(&format!("\"native/{name}\"")), "add native/{name} to bundle.macOS.frameworks in tauri.macos.conf.json");
        }
    }
    println!("cargo:rerun-if-changed=tauri.macos.conf.json");

    match os.as_str() {
        "macos" => {
            println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
            println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path");
        }
        "linux" => {
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib/Dixi");
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
            // ELF interposition: an executable exports any symbol a linked shared library also
            // references, so llama's static ggml_* would override libggml.so's for libtranscribe.
            // Keep every symbol that comes from a static archive out of the dynamic symbol table.
            println!("cargo:rustc-link-arg=-Wl,--exclude-libs,ALL");
        }
        _ => {}
    }
}

/// The GPU variant this build is for (`gpu-cuda`, `gpu-vulkan`, or neither); refuses both at once,
/// and either on macOS, where Metal is always on.
fn gpu_build() -> GpuBuild {
    let on = |f: &str| std::env::var_os(format!("CARGO_FEATURE_{f}")).is_some();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    build_support::gpu_build(on("GPU_CUDA"), on("GPU_VULKAN"), &os).unwrap_or_else(|e| panic!("{e}"))
}

/// A CUDA build's ggml-cuda links cudart, cuBLAS and cuBLASLt dynamically (llama's copy does too on
/// Windows; on Linux llama links them statically). Ship them with the other native libraries so the
/// app needs only the NVIDIA driver, not the CUDA toolkit. Vulkan needs nothing extra: the loader
/// (vulkan-1.dll, libvulkan.so.1) comes with every GPU driver, and ggml-vulkan is already among
/// transcribe's libraries.
fn stage_cuda_runtime(os: &str, native: &Path, profile: Option<&Path>) {
    println!("cargo:rerun-if-env-changed=CUDA_PATH");
    println!("cargo:rerun-if-env-changed=CUDA_HOME");
    let cuda_path = std::env::var("CUDA_PATH").ok();
    let cuda_home = std::env::var("CUDA_HOME").ok();
    let Some(root) = build_support::cuda_root(cuda_path.as_deref(), cuda_home.as_deref(), os) else {
        panic!("gpu-cuda: set CUDA_PATH to the CUDA toolkit so its runtime libraries can be bundled");
    };
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    for dir in build_support::cuda_runtime_dirs(&root, os) {
        for path in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            if build_support::is_cuda_runtime(&name, os) && !found.iter().any(|(_, n)| *n == name) {
                found.push((path, name));
            }
        }
    }
    for stem in ["cudart", "cublas", "cublasLt"] {
        let has = found.iter().any(|(_, n)| {
            let n = n.strip_prefix("lib").unwrap_or(n);
            n.strip_prefix(stem).is_some_and(|rest| rest.starts_with(".so.") || rest.starts_with("64_"))
        });
        assert!(has, "gpu-cuda: no {stem} runtime library under {}", root.display());
    }
    for (src, name) in &found {
        // fs::copy follows the SONAME symlink, so the real library lands under the loadable name.
        copy(src, &native.join(name));
        if let Some(profile) = profile {
            copy(src, &profile.join(name));
        }
    }
}

fn copy(src: &Path, dst: &Path) {
    let _ = std::fs::remove_file(dst);
    std::fs::copy(src, dst).unwrap_or_else(|e| panic!("copy {} -> {}: {e}", src.display(), dst.display()));
}

fn main() {
    stage_transcribe_libs();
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
