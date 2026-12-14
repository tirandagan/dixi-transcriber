//! Speech to text with transcribe-cpp (Cohere Transcribe 2 nano, GGUF). Not Send: lives on the engine thread.

use std::path::Path;

use transcribe_cpp::{Model, RunOptions, Session, TranscriptStyle};

use crate::settings::Style;

pub struct Asr {
    _model: Model,
    session: Session,
}

pub struct AsrResult {
    pub text: String,
    pub ms: u32,
}

impl Asr {
    pub fn load(path: &Path) -> Result<Asr, String> {
        transcribe_cpp::disable_logging();
        let model = Model::load(path).map_err(|e| format!("ASR model: {e}"))?;
        let session = model.session().map_err(|e| format!("ASR session: {e}"))?;
        Ok(Asr { _model: model, session })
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
