//! Speech to text with transcribe-cpp (Cohere Transcribe 2 nano, GGUF). Not Send: lives on the engine thread.

use std::path::Path;

use transcribe_cpp::{Model, ModelOptions, RunOptions, Session, TranscriptStyle};

use crate::engine::{Backend, Placement};
use crate::settings::Style;

pub struct Asr {
    _model: Model,
    session: Session,
    /// The backend the model was loaded for.
    asked: Backend,
}

pub struct AsrResult {
    pub text: String,
    pub ms: u32,
}

/// transcribe-cpp's name for a backend request. A GPU request is strict (an error when the build or
/// the machine has no such device), so a failure carries its reason instead of landing on the
/// processor silently.
fn request(on: Backend) -> transcribe_cpp::Backend {
    match on {
        Backend::Metal => transcribe_cpp::Backend::Metal,
        Backend::Cuda => transcribe_cpp::Backend::Cuda,
        Backend::Vulkan => transcribe_cpp::Backend::Vulkan,
        Backend::Cpu => transcribe_cpp::Backend::Cpu,
    }
}

/// The backend behind a device kind ("metal", "cuda", "vulkan", "cpu") or a ggml device name
/// ("MTL0", "CUDA0", "Vulkan1", which is what `Model::backend()` returns on this version); anything
/// else counts as the processor.
pub fn landed(kind: &str) -> Backend {
    let k = kind.to_ascii_lowercase();
    if k.starts_with("metal") || k.starts_with("mtl") {
        Backend::Metal
    } else if k.starts_with("cuda") {
        Backend::Cuda
    } else if k.starts_with("vulkan") {
        Backend::Vulkan
    } else {
        Backend::Cpu
    }
}

impl Asr {
    /// The model on this build's GPU (or the processor in a CPU build).
    pub fn load(path: &Path) -> Result<Asr, String> {
        Asr::load_on(path, Backend::built().unwrap_or(Backend::Cpu))
    }

    /// The model on `on`. Where it really runs is known only after its first run (see `placement`).
    pub fn load_on(path: &Path, on: Backend) -> Result<Asr, String> {
        transcribe_cpp::disable_logging();
        let opts = ModelOptions { backend: request(on), ..Default::default() };
        let model = Model::load_with(path, &opts).map_err(|e| format!("ASR model: {e}"))?;
        let session = model.session().map_err(|e| format!("ASR session: {e}"))?;
        Ok(Asr { _model: model, session, asked: on })
    }

    /// The backend and device the model is bound to. transcribe-cpp binds a backend when the first
    /// run builds the compute graph, so call this after one; until then the request is assumed.
    pub fn placement(&self) -> Placement {
        let device = self._model.device().ok();
        let kind = device.as_ref().map(|d| d.kind.clone()).filter(|k| !k.is_empty() && k != "unknown").unwrap_or_else(|| self._model.backend());
        let backend = if kind.is_empty() { self.asked } else { landed(&kind) };
        let device = device.map(|d| d.description).filter(|d| !d.is_empty()).unwrap_or_else(|| backend.label().to_string());
        let fallback = (backend != self.asked).then(|| format!("asked for {}, bound to \"{kind}\"", self.asked.label()));
        Placement { backend, device, fallback }
    }

    /// `language`: ISO code, or "auto" to let the model detect it.
    pub fn transcribe(&mut self, pcm16k: &[f32], style: Style, language: &str) -> Result<AsrResult, String> {
        let t = std::time::Instant::now();
        if pcm16k.is_empty() {
            return Ok(AsrResult { text: String::new(), ms: 0 });
        }
        let opts = RunOptions {
            transcript_style: match style {
                Style::Clean => TranscriptStyle::Clean,
                Style::Verbatim => TranscriptStyle::Verbatim,
            },
            language: if language == "auto" || language.is_empty() { None } else { Some(language.to_string()) },
            ..Default::default()
        };
        let result = self.session.run(pcm16k, &opts).map_err(|e| format!("transcription failed: {e}"))?;
        Ok(AsrResult { text: result.text.trim().to_string(), ms: t.elapsed().as_millis() as u32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_map_to_the_enum() {
        assert_eq!(landed("metal"), Backend::Metal);
        assert_eq!(landed("MTL0"), Backend::Metal);
        assert_eq!(landed("CUDA0"), Backend::Cuda);
        assert_eq!(landed("Vulkan1"), Backend::Vulkan);
        assert_eq!(landed("CPU"), Backend::Cpu);
        assert_eq!(landed("CUDA"), Backend::Cuda);
        assert_eq!(landed("vulkan"), Backend::Vulkan);
        assert_eq!(landed("cpu"), Backend::Cpu);
        assert_eq!(landed("accel"), Backend::Cpu);
        assert_eq!(landed(""), Backend::Cpu);
    }
}
