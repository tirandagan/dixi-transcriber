//! The engine thread: owns the ASR session and the LLM context (neither is Send) and serves
//! `EngineMsg` requests one at a time. The shell talks to it only through `EngineHandle`.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use similar::{capture_diff_slices, Algorithm, DiffOp};

use crate::asr::Asr;
pub use crate::audio::Job;
use std::collections::HashSet;
use crate::cleanup::{apply_corrections, apply_soundalikes, build_system_prompt, dictionary_names, learn_pairs, learn_terms, undo_overreach, EvalCase, EVAL_CASES};
use crate::llm::{Cleaner, LlmModel};
use crate::models::{model_path, model_status, ModelKind, ModelStatus};
use crate::settings::{Settings, Style};
use crate::store::{HistoryEntry, Store};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ChangeSource { Correction, Dictionary, Cleanup }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change { pub from: String, pub to: String, pub source: ChangeSource }

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Outcome { pub raw: String, pub text: String, pub fallback: Option<String>, pub asr_ms: u32, pub clean_ms: u32, pub changes: Vec<Change> }

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LearnResult { pub corrections: Vec<String>, pub terms: Vec<String> }

pub enum EngineMsg {
    Transcribe { job: Job, reply: oneshot::Sender<Result<Outcome, String>> },
    /// The text half of `Transcribe`: corrections, cleanup and corrections again, no audio.
    CleanText { text: String, reply: oneshot::Sender<Result<Outcome, String>> },
    /// Learns pairs and terms, appends them to the files, rebuilds the prompt prefix and records a
    /// `mode: "learn"` history entry (the shell should not append one itself).
    Learn { pasted: String, corrected: String, reply: oneshot::Sender<Result<LearnResult, String>> },
    /// Re-read prompt/dictionary/corrections and rebuild the prefix; also loads any model that was
    /// missing at start and is now on disk (call after `download_models`).
    Reload { reply: oneshot::Sender<Result<(), String>> },
    Eval { reply: oneshot::Sender<Result<Vec<EvalCase>, String>>, progress: Sender<EvalCase> },
    SetLanguage(String),
    SetStyle(Style),
    /// Addition to the contract: picks up `cleanup`, `language` and `transcript_style` in one go.
    SetSettings(Settings),
    /// Free both models (and their Metal buffers) and stop the thread. Call before the process
    /// exits: ggml-metal asserts in its exit-time destructor if a model is still alive.
    Shutdown { reply: oneshot::Sender<()> },
}

#[derive(Clone, Debug)]
pub enum EngineEvent { Asr(ModelStatus), Llm(ModelStatus) }

#[derive(Clone)]
pub struct EngineHandle { pub tx: Sender<EngineMsg> }

impl EngineHandle {
    pub fn send(&self, msg: EngineMsg) {
        let _ = self.tx.send(msg);
    }

    /// Blocking convenience for callers outside async code.
    pub fn transcribe(&self, job: Job) -> Result<Outcome, String> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(EngineMsg::Transcribe { job, reply }).map_err(|_| "engine stopped".to_string())?;
        rx.recv().map_err(|_| "engine stopped".to_string())?
    }

    /// Blocks until the models are freed (or the engine is already gone).
    pub fn clean_text(&self, text: String) -> Result<Outcome, String> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(EngineMsg::CleanText { text, reply }).map_err(|_| "engine stopped".to_string())?;
        rx.recv().map_err(|_| "engine stopped".to_string())?
    }

    pub fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(EngineMsg::Shutdown { reply }).is_ok() {
            let _ = rx.recv();
        }
    }
}

pub fn start_engine(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>) -> EngineHandle {
    let (tx, rx) = channel::<EngineMsg>();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || Engine::new(data_dir, settings, status_tx).serve(rx))
        .expect("spawn engine thread");
    EngineHandle { tx }
}

struct Engine {
    store: Store,
    settings: Settings,
    status_tx: Sender<EngineEvent>,
    asr: Option<Asr>,
    asr_error: Option<String>,
    /// Borrows `llm_model`; always dropped first (see `Drop`).
    cleaner: Option<Cleaner<'static>>,
    llm_model: Option<Box<LlmModel>>,
    llm_error: Option<String>,
    dictionary: Vec<String>,
    corrections: Vec<(String, String)>,
    /// The system word list, lower-cased, for the sound-alike pass; None where there is none.
    common_words: Option<HashSet<String>>,
}

impl Engine {
    fn new(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>) -> Engine {
        let mut e = Engine {
            store: Store::new(data_dir),
            settings,
            status_tx,
            asr: None,
            asr_error: None,
            cleaner: None,
            llm_model: None,
            llm_error: None,
            dictionary: Vec::new(),
            corrections: Vec::new(),
            common_words: load_common_words(),
        };
        e.load_missing();
        e
    }

    fn emit(&self, ev: EngineEvent) {
        let _ = self.status_tx.send(ev);
    }

    /// Load whichever model is not loaded yet and is on disk; report Missing otherwise.
    fn load_missing(&mut self) {
        let (asr_st, llm_st) = model_status(self.store.data_dir());
        if self.asr.is_none() {
            if asr_st == ModelStatus::Present {
                self.emit(EngineEvent::Asr(ModelStatus::Loading));
                match Asr::load(&model_path(self.store.data_dir(), ModelKind::Asr)) {
                    Ok(mut asr) => {
                        // first Metal run compiles shaders; pay that now, not on the first dictation
                        let quiet: Vec<f32> = (0..16_000 * 4).map(|i| ((i * 7919 % 2003) as f32 / 2003.0 - 0.5) * 1e-3).collect();
                        let _ = asr.transcribe(&quiet, self.settings.transcript_style, &self.settings.language);
                        self.asr = Some(asr);
                        self.asr_error = None;
                        self.emit(EngineEvent::Asr(ModelStatus::Loaded));
                    }
                    Err(err) => {
                        self.asr_error = Some(err.clone());
                        self.emit(EngineEvent::Asr(ModelStatus::Failed(err)));
                    }
                }
            } else {
                self.emit(EngineEvent::Asr(asr_st));
            }
        }
        if self.cleaner.is_none() {
            if llm_st == ModelStatus::Present {
                self.emit(EngineEvent::Llm(ModelStatus::Loading));
                match self.load_cleaner() {
                    Ok(()) => {
                        if let Some(c) = self.cleaner.as_mut() {
                            let _ = c.clean("Okay, warm up.");
                        }
                        self.llm_error = None;
                        self.emit(EngineEvent::Llm(ModelStatus::Loaded));
                    }
                    Err(err) => {
                        self.llm_error = Some(err.clone());
                        self.emit(EngineEvent::Llm(ModelStatus::Failed(err)));
                    }
                }
            } else {
                self.emit(EngineEvent::Llm(llm_st));
            }
        }
    }

    fn load_cleaner(&mut self) -> Result<(), String> {
        let system = self.system_prompt()?;
        let model = Box::new(LlmModel::load(&model_path(self.store.data_dir(), ModelKind::Llm))?);
        // SAFETY: the box gives the weights a stable address, `llm_model` is only replaced or
        // dropped after `cleaner` (the sole borrower) is dropped, see `Drop for Engine`.
        let weights: &'static LlmModel = unsafe { &*(model.as_ref() as *const LlmModel) };
        let cleaner = Cleaner::new(weights, &system, self.corrections.clone())?;
        self.llm_model = Some(model);
        self.cleaner = Some(cleaner);
        Ok(())
    }

    /// Re-read the rule files and assemble the system prompt.
    fn system_prompt(&mut self) -> Result<String, String> {
        let prompt = self.store.get_prompt()?;
        self.dictionary = self.store.get_dictionary()?;
        self.corrections = self.store.get_corrections()?;
        Ok(build_system_prompt(&prompt, &self.dictionary, &self.corrections, &self.settings.language))
    }

    fn rebuild(&mut self) -> Result<(), String> {
        let system = self.system_prompt()?;
        if let Some(c) = self.cleaner.as_mut() {
            c.rebuild(&system, Some(self.corrections.clone()))?;
        }
        Ok(())
    }

    fn serve(mut self, rx: Receiver<EngineMsg>) {
        let mut stopped = None;
        for msg in rx {
            match msg {
                EngineMsg::Transcribe { job, reply } => {
                    let _ = reply.send(self.transcribe(&job));
                }
                EngineMsg::CleanText { text, reply } => {
                    let mut out = Outcome { raw: text.clone(), ..Default::default() };
                    let _ = reply.send(self.finish_text(&text, false, &mut out).map(|()| out));
                }
                EngineMsg::Learn { pasted, corrected, reply } => {
                    let _ = reply.send(self.learn(&pasted, &corrected));
                }
                EngineMsg::Reload { reply } => {
                    self.load_missing();
                    let _ = reply.send(self.rebuild());
                }
                EngineMsg::Eval { reply, progress } => {
                    let _ = reply.send(self.eval(&progress));
                }
                EngineMsg::SetLanguage(lang) => self.set_language(lang),
                EngineMsg::SetStyle(style) => self.settings.transcript_style = style,
                EngineMsg::SetSettings(s) => {
                    self.settings.cleanup = s.cleanup;
                    self.settings.transcript_style = s.transcript_style;
                    self.set_language(s.language);
                }
                EngineMsg::Shutdown { reply } => {
                    stopped = Some(reply);
                    break;
                }
            }
        }
        drop(self);
        if let Some(reply) = stopped {
            let _ = reply.send(());
        }
    }

    fn set_language(&mut self, lang: String) {
        let changed = (lang == "auto") != (self.settings.language == "auto");
        self.settings.language = lang;
        if changed {
            if let Err(e) = self.rebuild() {
                log::warn!("engine: prompt rebuild failed: {e}");
            }
        }
    }

    fn transcribe(&mut self, job: &Job) -> Result<Outcome, String> {
        let Some(asr) = self.asr.as_mut() else {
            return Err(match &self.asr_error {
                Some(e) => format!("speech model failed to load: {e}"),
                None => "models missing".to_string(),
            });
        };
        let heard = asr.transcribe(&job.pcm16k, self.settings.transcript_style, &self.settings.language)?;
        let raw = heard.text;
        let mut out = Outcome { raw: raw.clone(), asr_ms: heard.ms, ..Default::default() };
        if raw.is_empty() {
            return Ok(out);
        }
        self.finish_text(&raw, job.raw_only, &mut out)?;
        Ok(out)
    }

    /// Correction pairs and sound-alike names, applied to what was heard before the cleanup model
    /// sees it and again to what the model wrote (the model is only told about the pairs).
    fn fix_names(&self, text: &str) -> String {
        let text = apply_corrections(text, &self.corrections);
        match &self.common_words {
            Some(words) => apply_soundalikes(&text, &dictionary_names(&self.dictionary), &|w| words.contains(w)),
            None => text,
        }
    }

    fn finish_text(&mut self, raw: &str, raw_only: bool, out: &mut Outcome) -> Result<(), String> {
        let fixed = self.fix_names(raw);
        out.text = fixed.clone();
        if !raw_only && self.settings.cleanup {
            match self.cleaner.as_mut() {
                Some(c) => match c.clean(&fixed) {
                    Ok(cleaned) => {
                        out.fallback = cleaned.fallback;
                        out.clean_ms = cleaned.ms;
                        out.text = cleaned.text;
                    }
                    // keep the dictation: paste the (corrected) raw transcript instead
                    Err(e) => out.fallback = Some(format!("error: {e}")),
                },
                None => out.fallback = Some("cleanup model not loaded".into()),
            }
            out.text = self.fix_names(&undo_overreach(&fixed, &out.text, &self.corrections));
        }
        out.changes = diff_changes(raw, &out.text, &self.corrections, &self.dictionary);
        Ok(())
    }

    fn learn(&mut self, pasted: &str, corrected: &str) -> Result<LearnResult, String> {
        let pairs = learn_pairs(pasted, corrected);
        let terms = learn_terms(pasted, corrected);
        let added_pairs = self.store.add_corrections(&pairs)?;
        let added_terms = self.store.add_dictionary(&terms)?;
        if !added_pairs.is_empty() || !added_terms.is_empty() {
            self.rebuild()?;
        }
        let result = LearnResult { corrections: added_pairs, terms: added_terms };
        let entry = HistoryEntry {
            mode: "learn".into(),
            pasted: Some(pasted.to_string()),
            corrected: Some(corrected.to_string()),
            corrections: Some(result.corrections.clone()),
            terms: Some(result.terms.clone()),
            ..Default::default()
        };
        if let Err(e) = self.store.append_history(&entry) {
            log::warn!("engine: history write failed: {e}");
        }
        Ok(result)
    }

    fn eval(&mut self, progress: &Sender<EvalCase>) -> Result<Vec<EvalCase>, String> {
        self.rebuild()?; // pick up prompt edits made since the last reload
        let Some(c) = self.cleaner.as_mut() else {
            return Err(self.llm_error.clone().map_or("models missing".into(), |e| format!("cleanup model failed to load: {e}")));
        };
        let mut cases = Vec::with_capacity(EVAL_CASES.len());
        for input in EVAL_CASES {
            let t = Instant::now();
            let cleaned = c.clean(input)?;
            let case = EvalCase { input: input.to_string(), output: cleaned.text, ms: t.elapsed().as_millis() as u32, fallback: cleaned.fallback };
            let _ = progress.send(case.clone());
            cases.push(case);
        }
        Ok(cases)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.cleaner = None; // the context borrows the weights
        self.llm_model = None;
        self.asr = None;
    }
}

fn norm_word(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric() || *c == '@' || *c == '\'').flat_map(char::to_lowercase).collect()
}

/// Word-level differences between what was heard and what is pasted, ignoring case and
/// punctuation-only edits. Cheap: one diff over whitespace tokens.
/// `/usr/share/dict/words` (macOS, most Linux), lower-cased. Without it the sound-alike pass is off.
fn load_common_words() -> Option<HashSet<String>> {
    let text = std::fs::read_to_string("/usr/share/dict/words").ok()?;
    Some(text.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect())
}

pub fn diff_changes(raw: &str, text: &str, corrections: &[(String, String)], dictionary: &[String]) -> Vec<Change> {
    let a: Vec<&str> = raw.split_whitespace().collect();
    let b: Vec<&str> = text.split_whitespace().collect();
    let na: Vec<String> = a.iter().map(|w| norm_word(w)).collect();
    let nb: Vec<String> = b.iter().map(|w| norm_word(w)).collect();
    let raw_lower = raw.to_lowercase();
    let mut changes = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &na, &nb) {
        let (ar, br) = match op {
            DiffOp::Equal { .. } => continue,
            DiffOp::Delete { old_index, old_len, new_index } => (old_index..old_index + old_len, new_index..new_index),
            DiffOp::Insert { old_index, new_index, new_len } => (old_index..old_index, new_index..new_index + new_len),
            DiffOp::Replace { old_index, old_len, new_index, new_len } => (old_index..old_index + old_len, new_index..new_index + new_len),
        };
        if na[ar.clone()].join(" ") == nb[br.clone()].join(" ") {
            continue; // case or punctuation only
        }
        let from = a[ar].join(" ");
        let to = b[br].join(" ");
        let to_lower = to.to_lowercase();
        let source = if corrections.iter().any(|(w, r)| raw_lower.contains(&w.to_lowercase()) && to_lower.contains(&r.to_lowercase())) {
            ChangeSource::Correction
        } else if dictionary.iter().any(|t| to.contains(t.as_str()) && !raw.contains(t.as_str())) {
            ChangeSource::Dictionary
        } else {
            ChangeSource::Cleanup
        };
        changes.push(Change { from, to, source });
        if changes.len() >= 64 {
            break;
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_classified() {
        let corr = vec![("Tyrone the Gun".to_string(), "Tiran Dagan".to_string())];
        let dict = vec!["Hammerspoon".to_string()];
        let ch = diff_changes(
            "um ask tyrone the gun about the hammer spoon config",
            "Ask Tiran Dagan about the Hammerspoon config.",
            &corr,
            &dict,
        );
        assert_eq!(
            ch,
            vec![
                Change { from: "um".into(), to: "".into(), source: ChangeSource::Cleanup },
                Change { from: "tyrone the gun".into(), to: "Tiran Dagan".into(), source: ChangeSource::Correction },
                Change { from: "hammer spoon".into(), to: "Hammerspoon".into(), source: ChangeSource::Dictionary },
            ]
        );
        assert!(diff_changes("hello world", "Hello, world.", &[], &[]).is_empty());
    }
}
