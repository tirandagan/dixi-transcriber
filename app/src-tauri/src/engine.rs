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
use crate::cleanup::{apply_corrections, apply_soundalikes, build_system_prompt, dictionary_names, learn_pairs, learn_terms, soundex, undo_overreach, EvalCase, EVAL_CASES};
use crate::llm::{Cleaner, LlmModel};
use crate::models::{model_path, model_status, ModelKind, ModelStatus};
use crate::settings::{Settings, Style};
use crate::store::{kept_line, HistoryEntry, Store};

/// Who made an edit: a correction pair, a dictionary spelling, the sound-alike pass (a name that
/// sounds like one dictionary name), or the cleanup model.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ChangeSource { Correction, Dictionary, SoundAlike, Cleanup }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub from: String,
    pub to: String,
    pub source: ChangeSource,
    /// The rule behind it: "wrong -> right" for a correction pair, the term for a dictionary or
    /// sound-alike edit; absent for the model and on entries written before rules were traced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// "That edit was wrong", and its undo. Every variant writes through `Store`, rebuilds the
/// prompt prefix and records a `mode: "learn"` history entry.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleEdit {
    /// Take back the rule behind a change: its correction pair when it has one, otherwise keep
    /// the words as spoken next time (a counter-example in the prompt).
    Reject(Change),
    RemovePair { wrong: String, right: String },
    /// Undo of a removal.
    RestorePair { wrong: String, right: String },
    /// Undo of a rejected edit: stop keeping it.
    ForgetKept { from: String, to: String },
}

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
    /// Unlearns (or re-learns) one rule; replies with the `mode: "learn"` entry it recorded.
    Unlearn { edit: RuleEdit, reply: oneshot::Sender<Result<HistoryEntry, String>> },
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
    /// Edits the user rejected ("heard", "written"); their heard words are never sound-alike fixed.
    kept: Vec<(String, String)>,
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
            kept: Vec::new(),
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
        self.kept = self.store.get_kept()?;
        Ok(build_system_prompt(&prompt, &self.dictionary, &self.corrections, &self.settings.language) + &kept_note(&self.kept))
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
                EngineMsg::Unlearn { edit, reply } => {
                    let _ = reply.send(self.unlearn(edit));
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
            Some(_) => apply_soundalikes(&text, &dictionary_names(&self.dictionary), &|w| self.is_common(w)),
            None => text,
        }
    }

    /// A word the sound-alike pass leaves alone: in the system word list, or heard in an edit the
    /// user rejected. Without a word list every word counts (the pass is off).
    fn is_common(&self, w: &str) -> bool {
        self.common_words.as_ref().is_none_or(|words| words.contains(w))
            || self.kept.iter().any(|(from, _)| from.split_whitespace().any(|k| norm_word(k) == w))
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
        out.changes = diff_changes(raw, &out.text, &self.corrections, &self.dictionary, &|w| self.is_common(w));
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

    fn unlearn(&mut self, edit: RuleEdit) -> Result<HistoryEntry, String> {
        self.system_prompt()?; // the files may have been edited by hand since the last rebuild
        let mut entry = HistoryEntry { mode: "learn".into(), ..Default::default() };
        match plan_unlearn(edit, &self.corrections, &self.dictionary) {
            Unlearned::RemovePair(wrong, right) => {
                if !self.store.remove_correction(&wrong, &right)? {
                    return Err(format!("\"{wrong} -> {right}\" is no longer in your corrections"));
                }
                entry.removed = Some(vec![format!("{wrong} -> {right}")]);
            }
            Unlearned::RestorePair(wrong, right) => {
                entry.corrections = Some(self.store.add_corrections(&[(wrong, right)])?);
            }
            Unlearned::Keep(from, to) => {
                self.store.add_kept(&from, &to)?;
                entry.kept = Some(vec![kept_line(&from, &to)]);
            }
            Unlearned::ForgetKept(from, to) => {
                if !self.store.remove_kept(&from, &to)? {
                    return Err(format!("\"{}\" is no longer kept", kept_line(&from, &to)));
                }
                entry.unkept = Some(vec![kept_line(&from, &to)]);
            }
        }
        self.rebuild()?;
        entry.id = crate::store::new_id();
        entry.ts = crate::store::now_rfc3339();
        entry.acknowledged = true;
        self.store.append_history(&entry)?;
        Ok(entry)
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

/// `/usr/share/dict/words` (macOS, most Linux), lower-cased. Without it the sound-alike pass is off.
fn load_common_words() -> Option<HashSet<String>> {
    let text = std::fs::read_to_string("/usr/share/dict/words").ok()?;
    Some(text.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect())
}

/// What a `RuleEdit` comes down to against the current rules.
#[derive(Debug, PartialEq)]
enum Unlearned {
    RemovePair(String, String),
    RestorePair(String, String),
    Keep(String, String),
    ForgetKept(String, String),
}

fn plan_unlearn(edit: RuleEdit, corrections: &[(String, String)], dictionary: &[String]) -> Unlearned {
    match edit {
        RuleEdit::RemovePair { wrong, right } => Unlearned::RemovePair(wrong, right),
        RuleEdit::RestorePair { wrong, right } => Unlearned::RestorePair(wrong, right),
        RuleEdit::ForgetKept { from, to } => Unlearned::ForgetKept(from, to),
        RuleEdit::Reject(change) => {
            // The pair the change names, if it is still listed; a correction whose pair is gone, or
            // an entry from before rules were traced, is traced again. A dictionary or sound-alike
            // edit that names its term, and a model edit, are kept as spoken instead.
            let retrace = || match attribute(&change.from, &change.to, &change.from, corrections, dictionary, &|_| true) {
                (ChangeSource::Correction, Some(rule)) => split_rule(&rule),
                _ => None,
            };
            let pair = match (&change.source, &change.rule) {
                (ChangeSource::Cleanup, _) => None,
                (ChangeSource::Correction, Some(rule)) => split_rule(rule).filter(|p| corrections.contains(p)).or_else(retrace),
                (_, Some(_)) => None,
                (_, None) => retrace(),
            };
            match pair {
                Some((w, r)) => Unlearned::RemovePair(w, r),
                None => Unlearned::Keep(change.from, change.to),
            }
        }
    }
}

fn split_rule(rule: &str) -> Option<(String, String)> {
    rule.split_once("->").map(|(w, r)| (w.trim().to_string(), r.trim().to_string())).filter(|(w, r)| !w.is_empty() && !r.is_empty())
}

/// The note the prompt builder appends for edits the user rejected (bounded by `store::MAX_KEPT`).
pub fn kept_note(kept: &[(String, String)]) -> String {
    if kept.is_empty() {
        return String::new();
    }
    let items: Vec<String> = kept
        .iter()
        .map(|(from, to)| match (from.is_empty(), to.is_empty()) {
            (false, true) => format!("keep \"{from}\" (do not drop it)"),
            (true, _) => format!("do not add \"{to}\""),
            (false, false) => format!("keep \"{from}\" (do not change it to \"{to}\")"),
        })
        .collect();
    format!("\n\nEdits this speaker rejected; do not make them again, write these words as spoken: {}.", items.join("; "))
}

/// Whole-word, case-insensitive, any spacing (the matching `apply_corrections` uses).
fn has_phrase(text: &str, phrase: &str) -> bool {
    !phrase.trim().is_empty() && apply_corrections(text, &[(phrase.to_string(), "\u{1}".into())]).contains('\u{1}')
}

/// The word without surrounding punctuation, case kept.
fn bare(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Which rule made `from` (heard) into `to` (pasted), in order of how directly it applies:
/// 1. a correction pair whose sides are in the edit (or heard in the sentence and written here);
/// 2. the sound-alike pass: one proper word rewritten to the one dictionary name it sounds like;
/// 3. a correction pair the model stretched: its right side (or that side's first word) is
///    written here although neither was heard, for a word that sounds like part of its left side
///    ("Tyrone" -> "Tiran Dagan" from "Tyrone the Gun -> Tiran Dagan");
/// 4. a dictionary term written here and not heard;
/// 5. otherwise the cleanup model.
fn attribute(from: &str, to: &str, raw: &str, corrections: &[(String, String)], dictionary: &[String], is_common: &dyn Fn(&str) -> bool) -> (ChangeSource, Option<String>) {
    let pair_rule = |(w, r): &(String, String)| Some(format!("{w} -> {r}"));
    if let Some(p) = corrections.iter().find(|(w, r)| has_phrase(from, w) && has_phrase(to, r)) {
        return (ChangeSource::Correction, pair_rule(p));
    }
    if let Some(p) = corrections.iter().find(|(w, r)| has_phrase(raw, w) && has_phrase(to, r)) {
        return (ChangeSource::Correction, pair_rule(p));
    }
    let (f, t) = (bare(from), bare(to));
    let single = !f.is_empty() && !t.is_empty() && !f.contains(char::is_whitespace) && !t.contains(char::is_whitespace);
    if single {
        let mut cs = f.chars();
        let proper = cs.next().is_some_and(char::is_uppercase) && cs.all(char::is_lowercase) && f.chars().count() >= 3;
        let names = dictionary_names(dictionary);
        if proper && !is_common(&f.to_lowercase()) && !names.iter().any(|n| n.eq_ignore_ascii_case(f)) {
            let code = soundex(f);
            let alike: Vec<&String> = names.iter().filter(|n| soundex(n) == code).collect();
            if alike.len() == 1 && alike[0].as_str() == t {
                return (ChangeSource::SoundAlike, Some(t.to_string()));
            }
        }
    }
    let codes = |s: &str| -> Vec<String> { s.split_whitespace().map(soundex).filter(|c| !c.is_empty()).collect() };
    let heard_codes = codes(from);
    let stretched = corrections.iter().find(|(w, r)| {
        let first = r.split_whitespace().next().unwrap_or("");
        let written = has_phrase(to, r) || (has_phrase(to, first) && first != r.trim());
        written && !has_phrase(raw, r) && !has_phrase(raw, first) && codes(w).iter().any(|c| heard_codes.contains(c))
    });
    if let Some(p) = stretched {
        return (ChangeSource::Correction, pair_rule(p));
    }
    let mut terms: Vec<&String> = dictionary.iter().filter(|t| to.contains(t.as_str()) && !raw.contains(t.as_str())).collect();
    terms.sort_by_key(|t| std::cmp::Reverse(t.len()));
    if let Some(t) = terms.first() {
        return (ChangeSource::Dictionary, Some((*t).clone()));
    }
    (ChangeSource::Cleanup, None)
}

/// Word-level differences between what was heard and what is pasted, ignoring case and
/// punctuation-only edits, each traced to the rule that made it (see `attribute`). Cheap: one
/// diff over whitespace tokens. `is_common`: words the sound-alike pass leaves alone.
pub fn diff_changes(raw: &str, text: &str, corrections: &[(String, String)], dictionary: &[String], is_common: &dyn Fn(&str) -> bool) -> Vec<Change> {
    let a: Vec<&str> = raw.split_whitespace().collect();
    let b: Vec<&str> = text.split_whitespace().collect();
    let na: Vec<String> = a.iter().map(|w| norm_word(w)).collect();
    let nb: Vec<String> = b.iter().map(|w| norm_word(w)).collect();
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
        let (source, rule) = attribute(&from, &to, raw, corrections, dictionary, is_common);
        changes.push(Change { from, to, source, rule });
        if changes.len() >= 64 {
            break;
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(from: &str, to: &str, source: ChangeSource, rule: Option<&str>) -> Change {
        Change { from: from.into(), to: to.into(), source, rule: rule.map(str::to_string) }
    }

    fn pairs() -> Vec<(String, String)> {
        vec![("Tyrone the Gun".to_string(), "Tiran Dagan".to_string()), ("Okay".to_string(), "Ok".to_string())]
    }

    /// The system word list stand-in: "tyrone" is a real word, "turan" and "tehran" are not.
    fn common(w: &str) -> bool {
        ["tyrone", "the", "to", "give", "a", "hand", "lets", "let's", "ask", "about"].contains(&w)
    }

    #[test]
    fn changes_are_classified() {
        let dict = vec!["Hammerspoon".to_string(), "Tiran".to_string(), "Tiran Dagan".to_string()];
        let changes = diff_changes(
            "um ask tyrone the gun about the hammer spoon config",
            "Ask Tiran Dagan about the Hammerspoon config.",
            &pairs(),
            &dict,
            &common,
        );
        assert_eq!(
            changes,
            vec![
                ch("um", "", ChangeSource::Cleanup, None),
                ch("tyrone the gun", "Tiran Dagan", ChangeSource::Correction, Some("Tyrone the Gun -> Tiran Dagan")),
                ch("hammer spoon", "Hammerspoon", ChangeSource::Dictionary, Some("Hammerspoon")),
            ]
        );
        assert!(diff_changes("hello world", "Hello, world.", &[], &[], &common).is_empty());
    }

    #[test]
    fn a_stretched_pair_is_traced_to_the_pair() {
        // history #94: a lone "Tyrone" came out as the full name; the pair is to blame, not the
        // dictionary, so "That edit was wrong" can take the pair back.
        let dict = vec!["Tiran".to_string(), "Tiran Dagan".to_string()];
        let c = diff_changes("Let's give a hand to Tyrone.", "Let's give a hand to Tiran Dagan.", &pairs(), &dict, &common);
        assert_eq!(c, vec![ch("Tyrone.", "Tiran Dagan.", ChangeSource::Correction, Some("Tyrone the Gun -> Tiran Dagan"))]);
        // After undo_overreach cut it back to the first word, the pair is still the cause.
        let c = diff_changes("Let's give a hand to Tyrone.", "Let's give a hand to Tiran.", &pairs(), &dict, &common);
        assert_eq!(c[0].source, ChangeSource::Correction);
        // A word that sounds nothing like the left side is not blamed on the pair.
        let c = diff_changes("ask Bob", "ask Tiran", &pairs(), &dict, &common);
        assert_eq!(c, vec![ch("Bob", "Tiran", ChangeSource::Dictionary, Some("Tiran"))]);
    }

    #[test]
    fn sound_alikes_are_traced_to_the_name() {
        let dict = vec!["Tiran".to_string(), "Jacqui".to_string()];
        let c = diff_changes("All roads lead to Tehran.", "All roads lead to Tiran.", &[], &dict, &common);
        assert_eq!(c, vec![ch("Tehran.", "Tiran.", ChangeSource::SoundAlike, Some("Tiran"))]);
        // A common word is never rewritten by the sound-alike pass, so the model gets the blame.
        let c = diff_changes("hand to Tyrone", "hand to Tiran", &[], &dict, &common);
        assert_eq!(c, vec![ch("Tyrone", "Tiran", ChangeSource::Dictionary, Some("Tiran"))]);
        // Lowercase heard words are not names.
        let c = diff_changes("ask turan", "ask Tiran", &[], &dict, &common);
        assert_eq!(c[0].source, ChangeSource::Dictionary);
    }

    #[test]
    fn model_edits_carry_no_rule() {
        let c = diff_changes("fix it once and for all", "Fix it once and all.", &pairs(), &[], &common);
        assert_eq!(c, vec![ch("for", "", ChangeSource::Cleanup, None)]);
    }

    #[test]
    fn rejecting_a_change_picks_the_right_undo() {
        let dict = vec!["Tiran".to_string()];
        let pair = Unlearned::RemovePair("Tyrone the Gun".into(), "Tiran Dagan".into());
        // A traced correction: its pair goes.
        let c = ch("Tyrone.", "Tiran Dagan.", ChangeSource::Correction, Some("Tyrone the Gun -> Tiran Dagan"));
        assert_eq!(plan_unlearn(RuleEdit::Reject(c), &pairs(), &dict), pair);
        // history #94 as written before rules were traced: tagged Dictionary, no rule. Traced again.
        let old = ch("Tyrone", "Tiran Dagan", ChangeSource::Dictionary, None);
        assert_eq!(plan_unlearn(RuleEdit::Reject(old), &pairs(), &dict), pair);
        // A model edit is kept as spoken.
        let m = ch("for", "", ChangeSource::Cleanup, None);
        assert_eq!(plan_unlearn(RuleEdit::Reject(m), &pairs(), &dict), Unlearned::Keep("for".into(), "".into()));
        // A sound-alike names its term: keep the heard word, never blame a pair that also sounds alike.
        let s = ch("Turan", "Tiran", ChangeSource::SoundAlike, Some("Tiran"));
        assert_eq!(plan_unlearn(RuleEdit::Reject(s), &pairs(), &dict), Unlearned::Keep("Turan".into(), "Tiran".into()));
        // The named pair was edited away since: nothing left to trace, keep as spoken.
        let gone = ch("herder", "Herdr", ChangeSource::Correction, Some("herder -> Herdr"));
        assert_eq!(plan_unlearn(RuleEdit::Reject(gone), &pairs(), &dict), Unlearned::Keep("herder".into(), "Herdr".into()));
        assert_eq!(
            plan_unlearn(RuleEdit::RestorePair { wrong: "a".into(), right: "b".into() }, &[], &[]),
            Unlearned::RestorePair("a".into(), "b".into())
        );
    }

    #[test]
    fn kept_edits_become_a_prompt_note() {
        assert_eq!(kept_note(&[]), "");
        let note = kept_note(&[("for".into(), "".into()), ("Tyrone".into(), "Tiran".into()), ("".into(), "please".into())]);
        assert_eq!(
            note,
            "\n\nEdits this speaker rejected; do not make them again, write these words as spoken: \
             keep \"for\" (do not drop it); keep \"Tyrone\" (do not change it to \"Tiran\"); do not add \"please\"."
        );
    }

    #[test]
    fn change_json_is_compatible() {
        // Lines written before `rule` existed still load; a change without a rule writes no key.
        let old: Change = serde_json::from_str(r#"{"from":"a","to":"b","source":"Dictionary"}"#).unwrap();
        assert_eq!(old, ch("a", "b", ChangeSource::Dictionary, None));
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"from":"a","to":"b","source":"Dictionary"}"#);
        let s: Change = serde_json::from_str(r#"{"from":"a","to":"b","source":"SoundAlike","rule":"B"}"#).unwrap();
        assert_eq!(s.rule.as_deref(), Some("B"));
    }
}
