//! The GPU build decisions in build_support.rs (used by build.rs), and the release asset names the
//! workflow publishes and install.sh downloads.

#[path = "../build_support.rs"]
mod build_support;

use std::path::Path;

use build_support::{cuda_root, cuda_runtime_dirs, gpu_build, is_cuda_runtime, GpuBuild};

#[test]
fn one_gpu_variant_at_most_and_never_on_macos() {
    assert_eq!(gpu_build(false, false, "linux"), Ok(GpuBuild::None));
    assert_eq!(gpu_build(false, false, "macos"), Ok(GpuBuild::None));
    assert_eq!(gpu_build(true, false, "windows"), Ok(GpuBuild::Cuda));
    assert_eq!(gpu_build(false, true, "linux"), Ok(GpuBuild::Vulkan));
    assert!(gpu_build(true, true, "linux").unwrap_err().contains("mutually exclusive"));
    assert!(gpu_build(true, false, "macos").unwrap_err().contains("Metal"));
    assert!(gpu_build(false, true, "macos").unwrap_err().contains("Metal"));
}

#[test]
fn cuda_runtime_windows_dlls() {
    for name in ["cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll", "cudart64_110.dll"] {
        assert!(is_cuda_runtime(name, "windows"), "{name}");
    }
    for name in ["nvcuda.dll", "cudart.lib", "cublas64_.dll", "cufft64_11.dll", "cublas64_12.dll.bak", "cudart32_12.dll"] {
        assert!(!is_cuda_runtime(name, "windows"), "{name}");
    }
}

#[test]
fn cuda_runtime_linux_sonames_only() {
    for name in ["libcudart.so.12", "libcublas.so.12", "libcublasLt.so.13"] {
        assert!(is_cuda_runtime(name, "linux"), "{name}");
    }
    // the dev symlink, the fully versioned file, static archives and the driver are not shipped
    for name in [
        "libcudart.so", "libcublas.so.12.9.1.4", "libcublasLt_static.a", "libcudart_static.a",
        "libcuda.so.1", "libcublasLt.so.", "libcufft.so.11",
    ] {
        assert!(!is_cuda_runtime(name, "linux"), "{name}");
    }
    assert!(!is_cuda_runtime("libcudart.so.12", "macos"));
}

#[test]
fn cuda_toolkit_location() {
    assert_eq!(cuda_root(Some("C:/CUDA/v12.9"), Some("/x"), "windows").as_deref(), Some(Path::new("C:/CUDA/v12.9")));
    assert_eq!(cuda_root(Some(""), Some("/opt/cuda"), "linux").as_deref(), Some(Path::new("/opt/cuda")));
    assert_eq!(cuda_root(None, None, "linux").as_deref(), Some(Path::new("/usr/local/cuda")));
    assert_eq!(cuda_root(None, None, "windows"), None);
    let win = cuda_runtime_dirs(Path::new("C:/CUDA"), "windows");
    assert_eq!(win, [Path::new("C:/CUDA").join("bin"), Path::new("C:/CUDA").join("bin").join("x64")]);
    let linux = cuda_runtime_dirs(Path::new("/usr/local/cuda"), "linux");
    assert_eq!(linux[0], Path::new("/usr/local/cuda/lib64"));
    assert!(linux.contains(&Path::new("/usr/local/cuda/targets/x86_64-linux/lib").to_path_buf()));
}

/// The release assets, by name (`<v>` is the version). install.sh picks one of these per machine and
/// the release workflow's publish job refuses to publish a release that lacks one.
const ASSETS: [&str; 8] = [
    "Dixi_<v>_aarch64.dmg",
    "Dixi_<v>_x64-setup.exe",
    "Dixi_<v>_x64-cuda-setup.exe",
    "Dixi_<v>_x64-vulkan-setup.exe",
    "Dixi_<v>_amd64.AppImage",
    "Dixi_<v>_amd64-cuda.AppImage",
    "Dixi_<v>_amd64-vulkan.AppImage",
    "Dixi_<v>_amd64.deb",
];

#[test]
fn release_workflow_checks_every_asset() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
    let yml = std::fs::read_to_string(&path).expect("read release.yml");
    for asset in ASSETS {
        let shell = asset.replace("<v>", "${ver}");
        assert!(yml.contains(&format!("\"{shell}\"")), "release.yml publish job does not check {shell}");
    }
    for feature in ["--features gpu-cuda", "--features gpu-vulkan"] {
        assert!(yml.contains(feature), "release.yml never builds with {feature}");
    }
}
