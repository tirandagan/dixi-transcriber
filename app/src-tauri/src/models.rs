//! Model catalog, status and resumable download into `~/voice-dictate/models/`.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ModelStatus { Missing, Downloading { bytes: u64, total: u64 }, Present, Loading, Loaded, Failed(String) }

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum ModelKind { Asr, Llm }

pub struct ModelSpec {
    pub kind: ModelKind,
    pub repo: &'static str,
    pub file: &'static str,
    pub bytes: u64,
}

pub const CATALOG: [ModelSpec; 2] = [
    ModelSpec { kind: ModelKind::Asr, repo: "handy-computer/cohere-transcribe-2.0-nano-gguf", file: "cohere-transcribe-2.0-nano-Q8_0.gguf", bytes: 527_797_280 },
    ModelSpec { kind: ModelKind::Llm, repo: "unsloth/Qwen3-4B-Instruct-2507-GGUF", file: "Qwen3-4B-Instruct-2507-Q4_K_M.gguf", bytes: 2_497_281_120 },
];

impl ModelSpec {
    pub fn url(&self) -> String {
        format!("https://huggingface.co/{}/resolve/main/{}", self.repo, self.file)
    }
    pub fn path(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("models").join(self.file)
    }
}

pub fn spec(kind: ModelKind) -> &'static ModelSpec {
    CATALOG.iter().find(|s| s.kind == kind).expect("every kind is in the catalog")
}

pub fn model_path(data_dir: &Path, kind: ModelKind) -> PathBuf {
    spec(kind).path(data_dir)
}

fn status_of(data_dir: &Path, s: &ModelSpec) -> ModelStatus {
    // fs::metadata follows symlinks, so a model linked from the HF cache counts.
    match fs::metadata(s.path(data_dir)) {
        Ok(m) if m.len() == s.bytes => ModelStatus::Present,
        Ok(m) => ModelStatus::Failed(format!("{} is {} bytes, expected {}", s.file, m.len(), s.bytes)),
        Err(_) => match fs::metadata(part_path(&s.path(data_dir))) {
            Ok(m) => ModelStatus::Downloading { bytes: m.len(), total: s.bytes },
            Err(_) => ModelStatus::Missing,
        },
    }
}

/// (asr, llm), from the files on disk: Present, Missing, a partial download, or a wrong size.
pub fn model_status(data_dir: &Path) -> (ModelStatus, ModelStatus) {
    (status_of(data_dir, spec(ModelKind::Asr)), status_of(data_dir, spec(ModelKind::Llm)))
}

/// This process's memory footprint in bytes: what Activity Monitor shows in its Memory column
/// (macOS `phys_footprint`, which counts Metal buffers too); resident set size on Linux. None where
/// it cannot be read.
pub fn process_footprint() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        let ptr = &mut info as *mut libc::rusage_info_v2 as *mut libc::rusage_info_t;
        // SAFETY: RUSAGE_INFO_V2 writes exactly one rusage_info_v2 into the buffer.
        let rc = unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, ptr) };
        if rc == 0 { Some(info.ri_phys_footprint) } else { None }
    }
    #[cfg(target_os = "linux")]
    {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        kib_field(&status, "VmRSS:")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Installed RAM in bytes, None where it cannot be read.
pub fn total_ram() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let mut bytes: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: hw.memsize is a u64; `len` tells the kernel the buffer size.
        let rc = unsafe {
            libc::sysctlbyname(c"hw.memsize".as_ptr(), &mut bytes as *mut u64 as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0)
        };
        if rc == 0 && bytes > 0 { Some(bytes) } else { None }
    }
    #[cfg(target_os = "linux")]
    {
        let info = fs::read_to_string("/proc/meminfo").ok()?;
        kib_field(&info, "MemTotal:")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// `Name:   1234 kB` in a /proc file, in bytes.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn kib_field(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with(name))?;
    let kib: u64 = line[name.len()..].trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kib * 1024)
}

fn part_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

/// Download whichever models are missing, resuming any `<file>.part`, verifying the byte size and
/// renaming into place. Progress is sent at most every 256 KB.
pub fn download_models(data_dir: PathBuf, progress: Sender<(ModelKind, u64, u64)>) -> Result<(), String> {
    fs::create_dir_all(data_dir.join("models")).map_err(|e| e.to_string())?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        .user_agent(concat!("dixi/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    for s in &CATALOG {
        if status_of(&data_dir, s) == ModelStatus::Present {
            let _ = progress.send((s.kind, s.bytes, s.bytes));
            continue;
        }
        download_one(&client, s, &data_dir, &progress)?;
    }
    Ok(())
}

fn download_one(client: &reqwest::blocking::Client, s: &ModelSpec, data_dir: &Path, progress: &Sender<(ModelKind, u64, u64)>) -> Result<(), String> {
    let dest = s.path(data_dir);
    let part = part_path(&dest);
    if fs::symlink_metadata(&dest).is_ok() {
        fs::remove_file(&dest).map_err(|e| format!("{}: {e}", dest.display()))?; // wrong size
    }
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > s.bytes {
        fs::remove_file(&part).map_err(|e| e.to_string())?;
        have = 0;
    }
    if have < s.bytes {
        let mut req = client.get(s.url());
        if have > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let mut resp = req.send().map_err(|e| format!("{}: {e}", s.file))?;
        let status = resp.status();
        if have > 0 && status == reqwest::StatusCode::OK {
            have = 0; // server ignored the range: start over
        } else if !status.is_success() {
            return Err(format!("{}: HTTP {status}", s.file));
        }
        let mut f = OpenOptions::new().create(true).write(true).append(have > 0).truncate(have == 0).open(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 1 << 16];
        let mut last_report = 0u64;
        let _ = progress.send((s.kind, have, s.bytes));
        loop {
            let n = resp.read(&mut buf).map_err(|e| format!("{}: {e}", s.file))?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            have += n as u64;
            if have - last_report >= 256 * 1024 {
                last_report = have;
                let _ = progress.send((s.kind, have, s.bytes));
            }
        }
        f.flush().map_err(|e| e.to_string())?;
    }
    if have != s.bytes {
        return Err(format!("{}: got {have} of {} bytes; run the download again to resume", s.file, s.bytes));
    }
    fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let _ = progress.send((s.kind, s.bytes, s.bytes));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_from_files() {
        let dir = std::env::temp_dir().join(format!("vd-models-{}", std::process::id()));
        fs::create_dir_all(dir.join("models")).unwrap();
        assert_eq!(model_status(&dir), (ModelStatus::Missing, ModelStatus::Missing));
        fs::write(part_path(&model_path(&dir, ModelKind::Asr)), b"abc").unwrap();
        assert_eq!(model_status(&dir).0, ModelStatus::Downloading { bytes: 3, total: 527_797_280 });
        fs::write(model_path(&dir, ModelKind::Llm), b"abc").unwrap();
        assert!(matches!(model_status(&dir).1, ModelStatus::Failed(_)));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn proc_fields() {
        let text = "Name:\tdixi\nVmRSS:\t  204800 kB\nMemTotal:       8000000 kB\n";
        assert_eq!(kib_field(text, "VmRSS:"), Some(204_800 * 1024));
        assert_eq!(kib_field(text, "MemTotal:"), Some(8_000_000 * 1024));
        assert_eq!(kib_field(text, "VmSwap:"), None);
    }

    #[test]
    fn footprint_and_ram_are_readable() {
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            let ram = total_ram().unwrap();
            assert!(ram > 1 << 30);
            let fp = process_footprint().unwrap();
            assert!(fp > 0 && fp < ram);
        }
    }

    #[test]
    fn urls() {
        assert_eq!(
            spec(ModelKind::Llm).url(),
            "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf"
        );
    }
}
