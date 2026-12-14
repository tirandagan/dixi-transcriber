//! The engine thread: owns the ASR session and the LLM context (neither is Send) and serves
//! `EngineMsg` requests one at a time. The shell talks to it only through `EngineHandle`.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use similar::{capture_diff_slices, Algorithm, DiffOp};

use crate::asr::Asr;
pub use crate::audio::Job;
use std::collections::HashSet;
use crate::cleanup::{apply_corrections, apply_soundalikes, build_system_prompt, dictionary_names, learn_pairs, learn_terms, undo_overreach, EvalCase, EVAL_CASES};
use crate::llm::Llm;
use crate::models::{model_path, model_status, ModelKind, ModelStatus};
use crate::settings::{Memory, Settings, Style, LIGHT_IDLE};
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
    /// Addition to the contract: picks up `cleanup`, `language`, `transcript_style` and `memory`
    /// in one go.
    SetSettings(Settings),
    /// The dictation key went down. In Light mode an unloaded cleanup model starts loading on a
    /// helper thread, so it is ready by the time the user stops speaking; a dictation that arrives
    /// first is pasted without cleanup (fallback "cleanup model warming up"), never held back.
    Prewarm,
    /// The helper thread's result (internal).
    Loaded { llm: Result<Llm, String>, rules: u64 },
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
    let own = tx.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || Engine::new(data_dir, settings, status_tx, own).serve(rx))
        .expect("spawn engine thread");
    EngineHandle { tx }
}

struct Engine {
    store: Store,
    settings: Settings,
    status_tx: Sender<EngineEvent>,
    asr: Option<Asr>,
    asr_error: Option<String>,
    llm: Option<Llm>,
    llm_error: Option<String>,
    /// A Light-mode reload in flight on the helper thread, and when it started.
    loading: Option<Instant>,
    /// The last dictation, key-down or cleanup; Light mode frees the model `LIGHT_IDLE` after it.
    last_used: Instant,
    /// Bumped whenever the prompt prefix is rebuilt, so a model loaded meanwhile catches up.
    rules: u64,
    /// For the helper thread's `Loaded` reply.
    own_tx: Sender<EngineMsg>,
    dictionary: Vec<String>,
    corrections: Vec<(String, String)>,
    /// The system word list, lower-cased, for the sound-alike pass; None where there is none.
    common_words: Option<HashSet<String>>,
}

impl Engine {
    fn new(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>, own_tx: Sender<EngineMsg>) -> Engine {
        let mut e = Engine {
            store: Store::new(data_dir),
            settings,
            status_tx,
            asr: None,
            asr_error: None,
            llm: None,
            llm_error: None,
            loading: None,
            last_used: Instant::now(),
            rules: 0,
            own_tx,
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
        if self.llm.is_none() {
            if llm_st == ModelStatus::Present {
                self.emit(EngineEvent::Llm(ModelStatus::Loading));
                match self.load_llm() {
                    Ok(()) => {
                        self.llm_error = None;
                        self.last_used = Instant::now();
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

    /// Load the cleanup model on this thread, warmed up.
    fn load_llm(&mut self) -> Result<(), String> {
        let system = self.system_prompt()?;
        let mut llm = Llm::load(&model_path(self.store.data_dir(), ModelKind::Llm), &system, self.corrections.clone())?;
        llm.warm_up();
        self.llm = Some(llm);
        Ok(())
    }

    /// Start loading the cleanup model on a helper thread (Light mode's prewarm). The engine keeps
    /// serving meanwhile; `Loaded` brings the model back.
    fn prewarm(&mut self) {
        if self.llm.is_some() || self.loading.is_some() || !self.settings.cleanup {
            return;
        }
        if model_status(self.store.data_dir()).1 != ModelStatus::Present {
            return;
        }
        let system = match self.system_prompt() {
            Ok(s) => s,
            Err(e) => return log::warn!("engine: prewarm skipped: {e}"),
        };
        let (path, corrections, rules, tx) = (model_path(self.store.data_dir(), ModelKind::Llm), self.corrections.clone(), self.rules, self.own_tx.clone());
        self.loading = Some(Instant::now());
        let spawned = std::thread::Builder::new().name("llm-load".into()).spawn(move || {
            let llm = Llm::load(&path, &system, corrections).map(|mut l| {
                l.warm_up();
                l
            });
            let _ = tx.send(EngineMsg::Loaded { llm, rules });
        });
        if let Err(e) = spawned {
            self.loading = None;
            log::warn!("engine: prewarm thread: {e}");
        }
    }

    fn loaded(&mut self, llm: Result<Llm, String>, rules: u64) {
        let since = self.loading.take();
        let mut llm = match llm {
            Ok(l) => l,
            Err(err) => {
                self.llm_error = Some(err.clone());
                return self.emit(EngineEvent::Llm(ModelStatus::Failed(err)));
            }
        };
        if self.llm.is_some() {
            return; // loaded on this thread meanwhile (an eval); drop the spare
        }
        if rules != self.rules {
            // the rules changed while it loaded
            if let Err(e) = self.system_prompt().and_then(|system| llm.rebuild(&system, Some(self.corrections.clone()))) {
                log::warn!("engine: prompt rebuild after load failed: {e}");
            }
        }
        if let Some(t) = since {
            log::info!("engine: cleanup model ready {} ms after the key went down", t.elapsed().as_millis());
        }
        self.llm = Some(llm);
        self.llm_error = None;
        self.last_used = Instant::now();
        self.emit(EngineEvent::Llm(ModelStatus::Loaded));
    }

    /// Light mode: free the cleanup model (weights, KV cache, Metal buffers). The speech model
    /// stays, so raw text is always available.
    fn unload_idle(&mut self) {
        if self.llm.take().is_some() {
            log::info!("engine: cleanup model freed after {} min idle", LIGHT_IDLE.as_secs() / 60);
            self.emit(EngineEvent::Llm(ModelStatus::Present));
        }
    }

    /// When the serve loop must wake to free the model; None blocks until the next message.
    fn wake_at(&self) -> Option<Instant> {
        unload_at(self.settings.memory, self.llm.is_some(), self.last_used)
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
        self.rules += 1;
        if let Some(c) = self.llm.as_mut() {
            c.rebuild(&system, Some(self.corrections.clone()))?;
        }
        Ok(())
    }

    fn serve(mut self, rx: Receiver<EngineMsg>) {
        let mut stopped = None;
        loop {
            // No timer at all unless Light mode has a model to free.
            let msg = match self.wake_at() {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(msg) => msg,
                    Err(RecvTimeoutError::Timeout) => {
                        self.unload_idle();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(msg) => msg,
                    Err(_) => break,
                },
            };
            if matches!(msg, EngineMsg::Transcribe { .. } | EngineMsg::CleanText { .. } | EngineMsg::Eval { .. } | EngineMsg::Prewarm) {
                self.last_used = Instant::now();
            }
            match msg {
                EngineMsg::Prewarm => {
                    if self.settings.memory == Memory::Light {
                        self.prewarm();
                    }
                }
                EngineMsg::Loaded { llm, rules } => self.loaded(llm, rules),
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
                    self.settings.memory = s.memory;
                    if s.memory == Memory::Ready {
                        self.prewarm(); // Ready means loaded: bring it back now
                    }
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
            match self.llm.as_mut() {
                Some(c) => match c.clean(&fixed) {
                    Ok(cleaned) => {
                        out.fallback = cleaned.fallback;
                        out.clean_ms = cleaned.ms;
                        out.text = cleaned.text;
                    }
                    // keep the dictation: paste the (corrected) raw transcript instead
                    Err(e) => out.fallback = Some(format!("error: {e}")),
                },
                None => out.fallback = Some(no_model_reason(self.loading.is_some()).into()),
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
        if self.llm.is_none() && model_status(self.store.data_dir()).1 == ModelStatus::Present {
            self.load_llm()?; // freed in Light mode: an eval is worth the wait
            self.emit(EngineEvent::Llm(ModelStatus::Loaded));
        }
        let Some(c) = self.llm.as_mut() else {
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
        self.llm = None;
        self.asr = None;
    }
}

/// When Light mode frees a loaded model: `LIGHT_IDLE` after the last use. Ready never does.
fn unload_at(memory: Memory, loaded: bool, last_used: Instant) -> Option<Instant> {
    (memory == Memory::Light && loaded).then(|| last_used + LIGHT_IDLE)
}

/// The fallback recorded when a dictation is pasted without cleanup because the model is not in
/// memory: still loading after a key-down (Light mode), or not loaded at all.
fn no_model_reason(loading: bool) -> &'static str {
    if loading { "cleanup model warming up" } else { "cleanup model not loaded" }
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
    fn only_light_mode_frees_the_model_and_only_after_the_idle_time() {
        let used = Instant::now();
        assert_eq!(unload_at(Memory::Ready, true, used), None);
        assert_eq!(unload_at(Memory::Light, false, used), None); // nothing to free: no timer
        assert_eq!(unload_at(Memory::Light, true, used), Some(used + LIGHT_IDLE));
    }

    /// Light mode end to end with the real models in ~/voice-dictate/models (read only):
    /// `cargo test --release -- --ignored light_mode`.
    #[test]
    #[ignore]
    fn light_mode_reload_never_holds_a_dictation_back() {
        let (status_tx, _status_rx) = channel();
        let (own_tx, own_rx) = channel();
        let mut settings = Settings::default();
        settings.memory = Memory::Light;
        let mut e = Engine::new(Store::default_dir(), settings, status_tx, own_tx);
        assert!(e.llm.is_some(), "models missing: {:?}", e.llm_error);
        e.unload_idle();
        assert!(e.llm.is_none() && e.wake_at().is_none());
        e.prewarm();
        assert!(e.loading.is_some());
        // a dictation that beats the reload: corrected raw text at once, with the reason
        let t = Instant::now();
        let mut out = Outcome::default();
        e.finish_text("um so this is a test", false, &mut out).unwrap();
        assert!(t.elapsed().as_millis() < 100, "waited {} ms", t.elapsed().as_millis());
        assert_eq!(out.fallback.as_deref(), Some("cleanup model warming up"));
        assert_eq!(out.text, "um so this is a test");
        // the reload lands and the next dictation is cleaned
        match own_rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(EngineMsg::Loaded { llm, rules }) => e.loaded(llm, rules),
            _ => panic!("no Loaded message"),
        }
        assert!(e.llm.is_some() && e.wake_at().is_some());
        let mut out = Outcome::default();
        e.finish_text("um so this is a test", false, &mut out).unwrap();
        assert_eq!(out.fallback, None);
    }

    #[test]
    fn a_dictation_during_the_reload_says_why_it_was_not_cleaned() {
        assert_eq!(no_model_reason(true), "cleanup model warming up");
        assert_eq!(no_model_reason(false), "cleanup model not loaded");
    }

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
