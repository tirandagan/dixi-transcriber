//! Decisions `build.rs` makes about GPU builds, kept free of cargo's environment so
//! `tests/build_support.rs` can test them (a build script's own tests never run).

use std::path::{Path, PathBuf};

/// The GPU backend a build is compiled for, besides Metal (always on for macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuBuild {
    None,
    Cuda,
    Vulkan,
}

/// The build's GPU variant from the `gpu-cuda` / `gpu-vulkan` features and the target OS.
/// The two are mutually exclusive. macOS always uses Metal, so a GPU feature there is refused.
pub fn gpu_build(cuda: bool, vulkan: bool, target_os: &str) -> Result<GpuBuild, String> {
    let gpu = match (cuda, vulkan) {
        (true, true) => {
            return Err("the gpu-cuda and gpu-vulkan features are mutually exclusive: build with one of them".into());
        }
        (true, false) => GpuBuild::Cuda,
        (false, true) => GpuBuild::Vulkan,
        (false, false) => GpuBuild::None,
    };
    if gpu != GpuBuild::None && target_os == "macos" {
        return Err("macOS always uses Metal: build without gpu-cuda or gpu-vulkan".into());
    }
    Ok(gpu)
}

/// Where a CUDA toolkit keeps the runtime libraries the CUDA build loads: the Windows DLLs in
/// `bin` (CUDA 13 moved them to `bin\x64`), the Linux shared objects in `lib64` or `targets/*/lib`.
pub fn cuda_runtime_dirs(root: &Path, target_os: &str) -> Vec<PathBuf> {
    match target_os {
        "windows" => vec![root.join("bin"), root.join("bin").join("x64")],
        _ => vec![root.join("lib64"), root.join("targets").join("x86_64-linux").join("lib"), root.join("lib")],
    }
}

/// The CUDA runtime libraries libggml-cuda (and, on Windows, llama's static ggml-cuda) loads:
/// cudart, cuBLAS and cuBLASLt. On Linux only the SONAME (`libcublas.so.12`) is taken, so each
/// library ships once under the name the loader asks for. The driver (libcuda, nvcuda.dll) is
/// never bundled: it comes with the NVIDIA driver.
pub fn is_cuda_runtime(name: &str, target_os: &str) -> bool {
    const STEMS: [&str; 3] = ["cudart", "cublas", "cublasLt"];
    match target_os {
        "windows" => {
            let Some(stem) = name.strip_suffix(".dll") else { return false };
            STEMS.iter().any(|s| {
                stem.strip_prefix(s)
                    .and_then(|rest| rest.strip_prefix("64_"))
                    .is_some_and(|ver| !ver.is_empty() && ver.chars().all(|c| c.is_ascii_digit()))
            })
        }
        "linux" => STEMS.iter().any(|s| {
            name.strip_prefix("lib")
                .and_then(|rest| rest.strip_prefix(s))
                .and_then(|rest| rest.strip_prefix(".so."))
                .is_some_and(|major| !major.is_empty() && major.chars().all(|c| c.is_ascii_digit()))
        }),
        _ => false,
    }
}

/// The CUDA toolkit root from the environment a build runs in: `CUDA_PATH` (set by the toolkit
/// installer on Windows and by the CI setup action), then `CUDA_HOME`, then `/usr/local/cuda`.
pub fn cuda_root(cuda_path: Option<&str>, cuda_home: Option<&str>, target_os: &str) -> Option<PathBuf> {
    [cuda_path, cuda_home]
        .into_iter()
        .flatten()
        .find(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| (target_os == "linux").then(|| PathBuf::from("/usr/local/cuda")))
}
