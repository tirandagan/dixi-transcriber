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
    fn urls() {
        assert_eq!(
            spec(ModelKind::Llm).url(),
            "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf"
        );
    }
}
