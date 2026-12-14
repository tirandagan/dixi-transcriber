//! The engine thread: owns the ASR session and the LLM context (neither is Send) and serves
//! `EngineMsg` requests one at a time. The shell talks to it only through `EngineHandle`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use similar::{capture_diff_slices, Algorithm, DiffOp};

use crate::asr::Asr;
pub use crate::audio::Job;
use std::collections::HashSet;
use crate::cleanup::{apply_corrections, apply_soundalikes, build_system_prompt, dictionary_names, learn_pairs, learn_terms, soundex, undo_overreach, EvalCase, CONTINUATION_CASES, EVAL_CASES};
use crate::llm::{CtxPolicy, Llm};
use crate::models::{model_path, model_status, ModelKind, ModelStatus};
use crate::settings::{Gpu, Memory, Settings, Style, LIGHT_IDLE};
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
pub struct Outcome {
    pub raw: String,
    pub text: String,
    pub fallback: Option<String>,
    pub asr_ms: u32,
    pub clean_ms: u32,
    pub changes: Vec<Change>,
    /// Dictated within the join window of the last pasted dictation: cleaned with its end as
    /// context and pasted joined to it (`paste::paste_dictation`).
    #[serde(default)]
    pub continues: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LearnResult { pub corrections: Vec<String>, pub terms: Vec<String> }

/// What a dictation is known to have said once speech recognition is done, before cleanup.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    pub raw: String,
    /// `raw` with the correction pairs and sound-alike names applied: what is pasted if cleanup
    /// does not answer in time.
    pub text: String,
    pub asr_ms: u32,
    /// How long cleanup is allowed for this dictation (see `clean_budget`).
    pub budget_ms: u32,
    pub changes: Vec<Change>,
    /// See `Outcome::continues`.
    pub continues: bool,
}

/// The two answers to `EngineMsg::Dictate`, in this order: `Heard` (skipped when nothing was
/// heard or recognition failed), then `Done`.
#[derive(Debug)]
pub enum DictationReply {
    Heard(Heard),
    Done(Result<Outcome, String>),
}

/// Where the engine sends a dictation's answers. Dropping it without `done` (the engine thread
/// ended, or was replaced while it held the job) answers `Done(Err("engine stopped"))`, so the
/// caller always hears back.
pub struct Replier {
    send: Box<dyn FnMut(DictationReply) + Send>,
    finished: bool,
}

impl Replier {
    pub fn new(send: impl FnMut(DictationReply) + Send + 'static) -> Replier {
        Replier { send: Box::new(send), finished: false }
    }
    fn heard(&mut self, heard: Heard) {
        (self.send)(DictationReply::Heard(heard));
    }
    fn done(mut self, result: Result<Outcome, String>) {
        self.finished = true;
        (self.send)(DictationReply::Done(result));
    }
}

impl Drop for Replier {
    fn drop(&mut self) {
        if !self.finished {
            (self.send)(DictationReply::Done(Err("engine stopped".into())));
        }
    }
}

/// Time allowed for cleanup: three times the median of recent cleanups, at least 2.5 s and at most
/// 6 s. Past it the corrected raw transcript is pasted (fallback "slow").
pub fn clean_budget(recent_ms: &[u32]) -> Duration {
    let mut v = recent_ms.to_vec();
    v.sort_unstable();
    let median = v.get(v.len() / 2).copied().unwrap_or(0) as u64;
    Duration::from_millis((3 * median).clamp(2500, 6000))
}

const RECENT_CLEANS: usize = 20;

pub enum EngineMsg {
    Transcribe { job: Job, reply: oneshot::Sender<Result<Outcome, String>> },
    /// A dictation from the state loop: like `Transcribe`, but the transcript is reported as soon
    /// as it is heard and cleanup runs against a deadline (`clean_budget`).
    Dictate { job: Job, reply: Replier },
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
    /// Addition to the contract: picks up `cleanup`, `language`, `transcript_style` and `memory`
    /// in one go.
    SetSettings(Settings),
    /// The dictation key went down. In Light mode an unloaded cleanup model starts loading on a
    /// helper thread, so it is ready by the time the user stops speaking; a dictation that arrives
    /// first is pasted without cleanup (fallback "cleanup model warming up"), never held back.
    Prewarm,
    /// The helper thread's result (internal).
    Loaded { llm: Result<(Llm, Placement), String>, rules: u64, gpu: Gpu },
    /// Free both models (and their Metal buffers) and stop the thread. Call before the process
    /// exits: ggml-metal asserts in its exit-time destructor if a model is still alive.
    Shutdown { reply: oneshot::Sender<()> },
}

#[derive(Clone, Debug)]
pub enum EngineEvent {
    Asr(ModelStatus),
    Llm(ModelStatus),
    /// What the models run on, and the device name ("Apple M5 Pro", "NVIDIA GeForce RTX 4070"),
    /// sent whenever a model load changes it. `EngineHandle::backend` has the reason for a CPU
    /// fallback.
    Backend(Backend, String),
}

/// Where the models run. macOS builds always have Metal; Windows and Linux builds have CUDA or
/// Vulkan with the `gpu-cuda` or `gpu-vulkan` feature, and the processor otherwise.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend { Metal, Cuda, Vulkan, Cpu }

impl Backend {
    /// The GPU backend compiled into this build, if any.
    pub fn built() -> Option<Backend> {
        if cfg!(target_os = "macos") {
            Some(Backend::Metal)
        } else if cfg!(feature = "gpu-cuda") {
            Some(Backend::Cuda)
        } else if cfg!(feature = "gpu-vulkan") {
            Some(Backend::Vulkan)
        } else {
            None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Backend::Metal => "Metal",
            Backend::Cuda => "CUDA",
            Backend::Vulkan => "Vulkan",
            Backend::Cpu => "CPU",
        }
    }
}

/// A CUDA or Vulkan build: the only builds where Settings offers the GPU switch.
pub fn gpu_build() -> bool {
    cfg!(any(feature = "gpu-cuda", feature = "gpu-vulkan"))
}

/// Where one model was loaded, and why it is on the processor when a GPU was wanted.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Placement {
    pub backend: Backend,
    /// The device's own name ("Apple M5 Pro", "NVIDIA GeForce RTX 4070", the processor's name).
    pub device: String,
    pub fallback: Option<String>,
}

/// The backends to try for one model, best first. A GPU build tries its GPU and then the
/// processor, unless the GPU is turned off or the model already fell back once this session
/// (`stuck`): a GPU that failed once is not retried on every Light-mode reload or engine restart.
pub fn rungs(built: Option<Backend>, gpu: Gpu, stuck: Option<&str>) -> Vec<Backend> {
    match (built, gpu, stuck) {
        (Some(b), Gpu::Auto, None) => vec![b, Backend::Cpu],
        _ => vec![Backend::Cpu],
    }
}

/// Loads with the first rung that works. A rung's error becomes the fallback reason of the one
/// below it, and so does a GPU load that quietly landed on the processor. All failing is the last
/// error with the ones before it.
pub fn load_on_ladder<T>(rungs: &[Backend], mut load: impl FnMut(Backend) -> Result<(T, Placement), String>) -> Result<(T, Placement), String> {
    let mut failed: Vec<String> = Vec::new();
    for &on in rungs {
        match load(on) {
            Ok((t, mut placed)) => {
                if !failed.is_empty() {
                    let mut why = failed.join("; ");
                    if let Some(f) = placed.fallback.take() {
                        why = format!("{why}; {f}");
                    }
                    placed.fallback = Some(why);
                }
                return Ok((t, placed));
            }
            Err(e) => {
                log::warn!("engine: loading on {} failed: {e}", on.label());
                failed.push(format!("{} failed: {e}", on.label()));
            }
        }
    }
    Err(if failed.is_empty() { "no backend to load on".to_string() } else { failed.join("; ") })
}

/// After a load: give a processor placement its reason (GPU off, or the earlier failure) and
/// remember a new fallback for the rest of the session. A CPU build has nothing to explain.
pub fn settle(built: Option<Backend>, gpu: Gpu, stuck: &mut Option<String>, placed: &mut Placement) {
    if placed.backend != Backend::Cpu || built.is_none() {
        return;
    }
    if gpu == Gpu::Off {
        placed.fallback = Some("GPU turned off in Settings".into());
    } else if let Some(why) = stuck.as_ref() {
        placed.fallback = Some(why.clone());
    } else {
        let why = placed.fallback.clone().unwrap_or_else(|| "the GPU did not take the model".into());
        log::warn!("engine: on the CPU for the rest of this session: {why}");
        placed.fallback = Some(why.clone());
        *stuck = Some(why);
    }
}

/// The readout for `get_status`, About and `--selftest`.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BackendReport {
    pub backend: Backend,
    pub device: String,
    /// Why a model runs on the processor in a GPU build; also names the other model's device when
    /// the two differ.
    pub detail: Option<String>,
}

/// One readout for both models. If either is on the processor the readout says CPU, with the
/// reason; None until a model has loaded.
pub fn report(asr: Option<&Placement>, llm: Option<&Placement>) -> Option<BackendReport> {
    let placed: Vec<(&str, &Placement)> = [("speech model", asr), ("cleanup model", llm)].into_iter().filter_map(|(n, p)| p.map(|p| (n, p))).collect();
    let first = placed.first()?.1;
    let backend = if placed.iter().any(|(_, p)| p.backend == Backend::Cpu) { Backend::Cpu } else { first.backend };
    let device = placed.iter().find(|(_, p)| p.backend == backend).map_or_else(|| first.device.clone(), |(_, p)| p.device.clone());
    let reasons: Vec<&str> = placed.iter().filter_map(|(_, p)| p.fallback.as_deref()).collect();
    let all_same = placed.iter().all(|(_, p)| p.backend == backend) && reasons.len() == placed.len() && reasons.windows(2).all(|w| w[0] == w[1]);
    let detail = if reasons.is_empty() {
        None
    } else if all_same {
        Some(reasons[0].to_string())
    } else {
        let parts: Vec<String> = placed
            .iter()
            .filter_map(|(name, p)| match (&p.fallback, p.backend == backend) {
                (Some(why), _) => Some(format!("{name}: {why}")),
                (None, false) => Some(format!("{name} on {} · {}", p.backend.label(), p.device)),
                (None, true) => None,
            })
            .collect();
        Some(parts.join("; "))
    };
    Some(BackendReport { backend, device, detail })
}

/// What a fallback is remembered by, per model, for the whole session (it outlives engine
/// restarts). Cleared when the GPU setting changes, which is the way to try the GPU again.
#[derive(Default, Debug)]
struct Stuck {
    asr: Option<String>,
    llm: Option<String>,
}

/// Shared between the engine threads and the handle.
#[derive(Default)]
struct GpuState {
    stuck: Mutex<Stuck>,
    report: Mutex<Option<BackendReport>>,
}

/// At most this many engine restarts within `RESTART_WINDOW`; after that the engine is reported
/// failed instead of reloading 3 GB of models in a loop.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(600);

/// Restart rate limit: remembers recent restarts.
#[derive(Default)]
struct Restarts(VecDeque<Instant>);

impl Restarts {
    fn allow(&mut self, now: Instant) -> bool {
        while self.0.front().is_some_and(|t| now.saturating_duration_since(*t) >= RESTART_WINDOW) {
            self.0.pop_front();
        }
        if self.0.len() >= MAX_RESTARTS {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

/// Since when the current engine thread has been working on a dictation (None when idle or busy
/// with something else, such as loading models or an eval run).
type Busy = Arc<Mutex<Option<Instant>>>;

struct Current {
    tx: Sender<EngineMsg>,
    busy: Busy,
}

struct Inner {
    current: Mutex<Current>,
    data_dir: PathBuf,
    /// The latest settings the engine was given, for a restart.
    settings: Mutex<Settings>,
    status_tx: Sender<EngineEvent>,
    restarts: Mutex<Restarts>,
    gpu: Arc<GpuState>,
}

#[derive(Clone)]
pub struct EngineHandle {
    inner: Arc<Inner>,
}

impl EngineHandle {
    pub fn send(&self, msg: EngineMsg) {
        if let Ok(mut s) = self.inner.settings.lock() {
            match &msg {
                EngineMsg::SetSettings(new) => *s = new.clone(),
                EngineMsg::SetLanguage(lang) => s.language = lang.clone(),
                EngineMsg::SetStyle(style) => s.transcript_style = *style,
                _ => {}
            }
        }
        let tx = match self.inner.current.lock() {
            Ok(c) => c.tx.clone(),
            Err(_) => return,
        };
        let _ = tx.send(msg);
    }

    /// How long the engine has been on the dictation it is working on now (None when it is not
    /// working on one). A dictation takes well under ten seconds, so a long time means a hang.
    pub fn busy_for(&self) -> Option<Duration> {
        let busy = self.inner.current.lock().ok()?.busy.clone();
        let since = (*busy.lock().ok()?)?;
        Some(since.elapsed())
    }

    /// Replaces the engine thread with a fresh one that loads the models again. The old thread
    /// cannot be stopped; it is sent `Shutdown` (it holds a sender to its own channel for Light
    /// mode's reload, so dropping ours would not end it), so it frees its models and ends as soon
    /// as it returns from whatever it is stuck in. Refused (and the models reported failed) after
    /// `MAX_RESTARTS` within ten minutes.
    pub fn restart(&self) -> Result<(), String> {
        let allowed = self.inner.restarts.lock().map(|mut r| r.allow(Instant::now())).unwrap_or(false);
        if !allowed {
            let msg = "speech engine stopped responding; quit and reopen Dixi".to_string();
            let _ = self.inner.status_tx.send(EngineEvent::Asr(ModelStatus::Failed(msg.clone())));
            return Err(msg);
        }
        let settings = self.inner.settings.lock().map(|s| s.clone()).map_err(|_| "engine settings lock".to_string())?;
        let next = spawn(self.inner.data_dir.clone(), settings, self.inner.status_tx.clone(), self.inner.gpu.clone());
        let mut cur = self.inner.current.lock().map_err(|_| "engine lock".to_string())?;
        let old = std::mem::replace(&mut *cur, next);
        let (reply, _) = oneshot::channel();
        let _ = old.tx.send(EngineMsg::Shutdown { reply });
        log::warn!("engine: restarted (it stopped answering)");
        Ok(())
    }

    /// What the models run on, once one has loaded.
    pub fn backend(&self) -> Option<BackendReport> {
        self.inner.gpu.report.lock().ok()?.clone()
    }

    /// Blocking convenience for callers outside async code.
    pub fn transcribe(&self, job: Job) -> Result<Outcome, String> {
        let (reply, rx) = oneshot::channel();
        self.send(EngineMsg::Transcribe { job, reply });
        rx.recv().map_err(|_| "engine stopped".to_string())?
    }

    pub fn clean_text(&self, text: String) -> Result<Outcome, String> {
        let (reply, rx) = oneshot::channel();
        self.send(EngineMsg::CleanText { text, reply });
        rx.recv().map_err(|_| "engine stopped".to_string())?
    }

    /// Blocks until the models are freed (or the engine is already gone).
    pub fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        self.send(EngineMsg::Shutdown { reply });
        let _ = rx.recv();
    }
}

fn spawn(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>, gpu: Arc<GpuState>) -> Current {
    let (tx, rx) = channel::<EngineMsg>();
    let busy: Busy = Arc::new(Mutex::new(None));
    let b = busy.clone();
    let own = tx.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || Engine::new(data_dir, settings, status_tx, b, own, gpu).serve(rx))
        .expect("spawn engine thread");
    Current { tx, busy }
}

pub fn start_engine(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>) -> EngineHandle {
    let gpu = Arc::new(GpuState::default());
    let current = spawn(data_dir.clone(), settings.clone(), status_tx.clone(), gpu.clone());
    EngineHandle {
        inner: Arc::new(Inner {
            current: Mutex::new(current),
            data_dir,
            settings: Mutex::new(settings),
            status_tx,
            restarts: Mutex::new(Restarts::default()),
            gpu,
        }),
    }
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
    /// Edits the user rejected ("heard", "written"); their heard words are never sound-alike fixed.
    kept: Vec<(String, String)>,
    /// The system word list, lower-cased, for the sound-alike pass; None where there is none.
    common_words: Option<HashSet<String>>,
    /// Recent cleanup times (ms), for `clean_budget`.
    recent_cleans: VecDeque<u32>,
    busy: Busy,
    gpu: Arc<GpuState>,
    /// Where each model last loaded. Kept while Light mode has the cleanup model freed.
    asr_on: Option<Placement>,
    llm_on: Option<Placement>,
    /// The last dictation's text and when it was done, for the next one to continue.
    said: Option<(Instant, String)>,
}

impl Engine {
    fn new(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>, busy: Busy, own_tx: Sender<EngineMsg>, gpu: Arc<GpuState>) -> Engine {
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
            kept: Vec::new(),
            common_words: load_common_words(),
            recent_cleans: VecDeque::new(),
            said: None,
            busy,
            gpu,
            asr_on: None,
            llm_on: None,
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
                let path = model_path(self.store.data_dir(), ModelKind::Asr);
                let (style, language) = (self.settings.transcript_style, self.settings.language.clone());
                let loaded = load_on_ladder(&self.rungs_for(ModelKind::Asr), |on| {
                    let mut asr = Asr::load_on(&path, on)?;
                    // the first GPU run compiles shaders; pay that now, not on the first dictation.
                    // It is also the first real work on the device, so a GPU that cannot run the
                    // model fails here and the processor takes over.
                    let quiet: Vec<f32> = (0..16_000 * 4).map(|i| ((i * 7919 % 2003) as f32 / 2003.0 - 0.5) * 1e-3).collect();
                    let warm = asr.transcribe(&quiet, style, &language);
                    if on != Backend::Cpu {
                        warm.map_err(|e| format!("first run: {e}"))?;
                    }
                    let placed = asr.placement();
                    Ok((asr, placed))
                });
                match loaded {
                    Ok((asr, placed)) => {
                        self.asr = Some(asr);
                        self.asr_error = None;
                        self.placed(ModelKind::Asr, placed);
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
        let path = model_path(self.store.data_dir(), ModelKind::Llm);
        let corrections = self.corrections.clone();
        let (mut llm, placed) = load_on_ladder(&self.rungs_for(ModelKind::Llm), |on| Llm::load_on(&path, &system, corrections.clone(), CtxPolicy::default(), on))?;
        llm.warm_up();
        self.llm = Some(llm);
        self.placed(ModelKind::Llm, placed);
        Ok(())
    }

    /// The backends this model may try now (see `rungs`).
    fn rungs_for(&self, kind: ModelKind) -> Vec<Backend> {
        let stuck = self.gpu.stuck.lock().ok().and_then(|st| match kind {
            ModelKind::Asr => st.asr.clone(),
            ModelKind::Llm => st.llm.clone(),
        });
        rungs(Backend::built(), self.settings.gpu, stuck.as_deref())
    }

    /// Record where a model loaded (remembering a fallback for the session) and publish the
    /// readout. Called before the model's `Loaded` status goes out, so whoever waits for that sees
    /// the backend too.
    fn placed(&mut self, kind: ModelKind, mut placed: Placement) {
        if let Ok(mut st) = self.gpu.stuck.lock() {
            let slot = match kind {
                ModelKind::Asr => &mut st.asr,
                ModelKind::Llm => &mut st.llm,
            };
            settle(Backend::built(), self.settings.gpu, slot, &mut placed);
        }
        let why = placed.fallback.as_deref().map(|f| format!(" ({f})")).unwrap_or_default();
        log::info!("engine: {kind:?} model on {} · {}{why}", placed.backend.label(), placed.device);
        match kind {
            ModelKind::Asr => self.asr_on = Some(placed),
            ModelKind::Llm => self.llm_on = Some(placed),
        }
        let now = report(self.asr_on.as_ref(), self.llm_on.as_ref());
        let changed = match self.gpu.report.lock() {
            Ok(mut cur) if *cur != now => {
                *cur = now.clone();
                true
            }
            _ => false,
        };
        if let (true, Some(r)) = (changed, now) {
            self.emit(EngineEvent::Backend(r.backend, r.device));
        }
    }

    /// The GPU setting changed: forget any fallback (this is how to try the GPU again) and load
    /// both models on the new side. A CPU build has nothing to switch.
    fn switch_gpu(&mut self) {
        if Backend::built().is_none() {
            return;
        }
        if let Ok(mut st) = self.gpu.stuck.lock() {
            *st = Stuck::default();
        }
        log::info!("engine: GPU {:?}; loading the models again", self.settings.gpu);
        self.asr = None;
        self.llm = None;
        self.load_missing();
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
        // decided here, so a model that fell back to the processor reloads there without trying
        // the GPU again
        let (ladder, gpu) = (self.rungs_for(ModelKind::Llm), self.settings.gpu);
        self.loading = Some(Instant::now());
        let spawned = std::thread::Builder::new().name("llm-load".into()).spawn(move || {
            let llm = load_on_ladder(&ladder, |on| Llm::load_on(&path, &system, corrections.clone(), CtxPolicy::default(), on)).map(|(mut l, placed)| {
                l.warm_up();
                (l, placed)
            });
            let _ = tx.send(EngineMsg::Loaded { llm, rules, gpu });
        });
        if let Err(e) = spawned {
            self.loading = None;
            log::warn!("engine: prewarm thread: {e}");
        }
    }

    fn loaded(&mut self, llm: Result<(Llm, Placement), String>, rules: u64, gpu: Gpu) {
        let since = self.loading.take();
        if gpu != self.settings.gpu {
            return; // loaded for the GPU setting before the last change; the switch loads its own
        }
        let (mut llm, placed) = match llm {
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
        self.placed(ModelKind::Llm, placed);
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
        self.kept = self.store.get_kept()?;
        Ok(build_system_prompt(&prompt, &self.dictionary, &self.corrections, &self.settings.language) + &kept_note(&self.kept))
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
            if matches!(msg, EngineMsg::Transcribe { .. } | EngineMsg::Dictate { .. } | EngineMsg::CleanText { .. } | EngineMsg::Eval { .. } | EngineMsg::Prewarm) {
                self.last_used = Instant::now();
            }
            match msg {
                EngineMsg::Prewarm => {
                    if self.settings.memory == Memory::Light {
                        self.prewarm();
                    }
                }
                EngineMsg::Loaded { llm, rules, gpu } => self.loaded(llm, rules, gpu),
                EngineMsg::Transcribe { job, reply } => {
                    self.set_busy(true);
                    let _ = reply.send(self.transcribe(&job));
                    self.set_busy(false);
                }
                EngineMsg::Dictate { job, reply } => {
                    self.set_busy(true);
                    self.dictate(&job, reply);
                    self.set_busy(false);
                }
                EngineMsg::CleanText { text, reply } => {
                    self.set_busy(true);
                    let mut out = Outcome { raw: text.clone(), ..Default::default() };
                    let _ = reply.send(self.finish_text(&text, false, None, None, &mut out).map(|()| out));
                    self.set_busy(false);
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
                    if s.gpu != self.settings.gpu {
                        self.settings.gpu = s.gpu;
                        self.switch_gpu();
                    }
                    self.settings.memory = s.memory;
                    self.settings.paste = s.paste;
                    self.settings.join_seconds = s.join_seconds;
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

    fn set_busy(&self, on: bool) {
        if let Ok(mut b) = self.busy.lock() {
            *b = on.then(Instant::now);
        }
    }

    fn budget(&self) -> Duration {
        clean_budget(&self.recent_cleans.iter().copied().collect::<Vec<_>>())
    }

    /// Speech recognition only: the raw transcript and its time.
    fn hear(&mut self, job: &Job) -> Result<(String, u32), String> {
        let Some(asr) = self.asr.as_mut() else {
            return Err(match &self.asr_error {
                Some(e) => format!("speech model failed to load: {e}"),
                None => "models missing".to_string(),
            });
        };
        let heard = asr.transcribe(&job.pcm16k, self.settings.transcript_style, &self.settings.language)?;
        Ok((heard.text, heard.ms))
    }

    fn transcribe(&mut self, job: &Job) -> Result<Outcome, String> {
        let (raw, asr_ms) = self.hear(job)?;
        let mut out = Outcome { raw: raw.clone(), asr_ms, ..Default::default() };
        if raw.is_empty() {
            return Ok(out);
        }
        let deadline = Instant::now() + self.budget();
        self.finish_text(&raw, job.raw_only, None, Some(deadline), &mut out)?;
        Ok(out)
    }

    fn dictate(&mut self, job: &Job, mut reply: Replier) {
        // when the recording began (no earlier: a queued job waited after it ended)
        let started = Instant::now().checked_sub(Duration::from_secs_f32(job.seconds.max(0.0))).unwrap_or_else(Instant::now);
        // a microphone test is never pasted: nothing to join it to, nor to join to it
        let said = self.said.as_ref().filter(|_| !job.test);
        let previous = continues_from(said, started, self.settings.join_seconds, self.settings.paste).map(str::to_string);
        let (raw, asr_ms) = match self.hear(job) {
            Ok(h) => h,
            Err(e) => return reply.done(Err(e)),
        };
        let continues = previous.is_some();
        let mut out = Outcome { raw: raw.clone(), asr_ms, continues, ..Default::default() };
        if raw.is_empty() {
            return reply.done(Ok(out));
        }
        let budget = self.budget();
        let fixed = self.fix_names(&raw);
        let changes = diff_changes(&raw, &fixed, &self.corrections, &self.dictionary, &|w| self.is_common(w));
        reply.heard(Heard { raw: raw.clone(), text: fixed, asr_ms, budget_ms: budget.as_millis() as u32, changes, continues });
        let result = self.finish_text(&raw, job.raw_only, previous.as_deref(), Some(Instant::now() + budget), &mut out).map(|()| out);
        if let Ok(o) = &result {
            if !o.text.trim().is_empty() && !job.test {
                self.said = Some((Instant::now(), o.text.clone()));
            }
        }
        reply.done(result);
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

    /// `previous`: the dictation this one continues, given to the model as context.
    fn finish_text(&mut self, raw: &str, raw_only: bool, previous: Option<&str>, deadline: Option<Instant>, out: &mut Outcome) -> Result<(), String> {
        let fixed = self.fix_names(raw);
        out.text = fixed.clone();
        if !raw_only && self.settings.cleanup {
            match self.llm.as_mut() {
                Some(c) => match c.clean_after(&fixed, previous, deadline) {
                    Ok(cleaned) => {
                        if cleaned.fallback.is_none() {
                            if self.recent_cleans.len() >= RECENT_CLEANS {
                                self.recent_cleans.pop_front();
                            }
                            self.recent_cleans.push_back(cleaned.ms);
                        }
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
        if self.llm.is_none() && model_status(self.store.data_dir()).1 == ModelStatus::Present {
            self.load_llm()?; // freed in Light mode: an eval is worth the wait
            self.emit(EngineEvent::Llm(ModelStatus::Loaded));
        }
        let Some(c) = self.llm.as_mut() else {
            return Err(self.llm_error.clone().map_or("models missing".into(), |e| format!("cleanup model failed to load: {e}")));
        };
        let mut cases = Vec::with_capacity(EVAL_CASES.len() + CONTINUATION_CASES.len());
        let all = EVAL_CASES.iter().map(|input| (None, *input)).chain(CONTINUATION_CASES.iter().copied());
        for (previous, input) in all {
            let t = Instant::now();
            let cleaned = c.clean_after(input, previous, None)?;
            let case = EvalCase {
                input: input.to_string(),
                output: cleaned.text,
                ms: t.elapsed().as_millis() as u32,
                fallback: cleaned.fallback,
                previous: previous.map(str::to_string),
            };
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

/// The text a dictation that began at `started` continues: the last one, when it was done at most
/// `window_s` seconds before (or after: a dictation queued behind it) and dictations are pasted.
fn continues_from(said: Option<&(Instant, String)>, started: Instant, window_s: u32, paste: bool) -> Option<&str> {
    let (at, text) = said?;
    let gap = started.saturating_duration_since(*at);
    (paste && window_s > 0 && gap <= Duration::from_secs(window_s as u64)).then_some(text.as_str())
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
    fn a_dictation_continues_the_last_one_inside_the_window() {
        let done = Instant::now();
        let said = (done, "Write it for Mac.".to_string());
        let after = |s: u64| done + Duration::from_secs(s);
        assert_eq!(continues_from(Some(&said), after(5), 20, true), Some("Write it for Mac."));
        assert_eq!(continues_from(Some(&said), after(20), 20, true), Some("Write it for Mac."));
        // a fresh thought after the window
        assert_eq!(continues_from(Some(&said), after(21), 20, true), None);
        // queued behind the last one: began before it was done
        assert_eq!(continues_from(Some(&said), done - Duration::from_secs(3), 20, true), Some("Write it for Mac."));
        // nothing before it, joining off, or clipboard only (nothing was pasted to join to)
        assert_eq!(continues_from(None, after(1), 20, true), None);
        assert_eq!(continues_from(Some(&said), after(1), 0, true), None);
        assert_eq!(continues_from(Some(&said), after(1), 20, false), None);
    }

    #[test]
    fn budget_is_three_medians_within_bounds() {
        assert_eq!(clean_budget(&[]), Duration::from_millis(2500));
        assert_eq!(clean_budget(&[150, 169, 200]), Duration::from_millis(2500));
        assert_eq!(clean_budget(&[900, 1000, 1100]), Duration::from_millis(3000));
        assert_eq!(clean_budget(&[5000, 5000, 5000]), Duration::from_millis(6000));
    }

    #[test]
    fn restarts_are_rate_limited() {
        let mut r = Restarts::default();
        let t0 = Instant::now();
        assert!(r.allow(t0));
        assert!(r.allow(t0 + Duration::from_secs(60)));
        assert!(r.allow(t0 + Duration::from_secs(120)));
        assert!(!r.allow(t0 + Duration::from_secs(180)));
        // Ten minutes after the first, one slot is free again.
        assert!(r.allow(t0 + Duration::from_secs(600)));
        assert!(!r.allow(t0 + Duration::from_secs(601)));
    }

    #[test]
    fn replier_always_answers() {
        let (tx, rx) = channel();
        let r = Replier::new(move |m| {
            let _ = tx.send(format!("{m:?}"));
        });
        drop(r); // the engine went away holding the job
        assert!(rx.recv().unwrap().contains("engine stopped"));

        let (tx, rx) = channel();
        let mut r = Replier::new(move |m| {
            let _ = tx.send(m);
        });
        r.heard(Heard { raw: "hi".into(), text: "hi".into(), ..Default::default() });
        r.done(Ok(Outcome::default()));
        assert!(matches!(rx.recv().unwrap(), DictationReply::Heard(_)));
        assert!(matches!(rx.recv().unwrap(), DictationReply::Done(Ok(_))));
        assert!(rx.try_recv().is_err(), "no second Done from the drop");
    }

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
        let mut e = Engine::new(Store::default_dir(), settings, status_tx, Busy::default(), own_tx, Arc::default());
        assert!(e.llm.is_some(), "models missing: {:?}", e.llm_error);
        e.unload_idle();
        assert!(e.llm.is_none() && e.wake_at().is_none());
        e.prewarm();
        assert!(e.loading.is_some());
        // a dictation that beats the reload: corrected raw text at once, with the reason
        let t = Instant::now();
        let mut out = Outcome::default();
        e.finish_text("um so this is a test", false, None, None, &mut out).unwrap();
        assert!(t.elapsed().as_millis() < 100, "waited {} ms", t.elapsed().as_millis());
        assert_eq!(out.fallback.as_deref(), Some("cleanup model warming up"));
        assert_eq!(out.text, "um so this is a test");
        // the reload lands and the next dictation is cleaned
        match own_rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(EngineMsg::Loaded { llm, rules, gpu }) => e.loaded(llm, rules, gpu),
            _ => panic!("no Loaded message"),
        }
        assert!(e.llm.is_some() && e.wake_at().is_some());
        let mut out = Outcome::default();
        e.finish_text("um so this is a test", false, None, None, &mut out).unwrap();
        assert_eq!(out.fallback, None);
    }

    /// A loader standing in for llama/transcribe: `gpu_ok` decides whether a GPU rung loads; it
    /// counts the GPU attempts.
    struct FakeLoader {
        gpu_ok: Result<(), String>,
        gpu_tries: usize,
    }

    impl FakeLoader {
        fn load(&mut self, on: Backend) -> Result<((), Placement), String> {
            if on == Backend::Cpu {
                return Ok(((), Placement { backend: Backend::Cpu, device: "Test CPU".into(), fallback: None }));
            }
            self.gpu_tries += 1;
            self.gpu_ok.clone().map(|()| ((), Placement { backend: on, device: "Test GPU".into(), fallback: None }))
        }
    }

    /// One model load the way the engine does it: rungs, ladder, settle.
    fn load_once(built: Option<Backend>, gpu: Gpu, stuck: &mut Option<String>, fake: &mut FakeLoader) -> Result<Placement, String> {
        let (_, mut placed) = load_on_ladder(&rungs(built, gpu, stuck.as_deref()), |on| fake.load(on))?;
        settle(built, gpu, stuck, &mut placed);
        Ok(placed)
    }

    #[test]
    fn a_working_gpu_is_used() {
        let mut fake = FakeLoader { gpu_ok: Ok(()), gpu_tries: 0 };
        let mut stuck = None;
        let p = load_once(Some(Backend::Cuda), Gpu::Auto, &mut stuck, &mut fake).unwrap();
        assert_eq!(p, Placement { backend: Backend::Cuda, device: "Test GPU".into(), fallback: None });
        assert_eq!(stuck, None);
    }

    #[test]
    fn a_failed_gpu_falls_back_to_the_cpu_and_stays_there() {
        let mut fake = FakeLoader { gpu_ok: Err("out of memory".into()), gpu_tries: 0 };
        let mut stuck = None;
        let p = load_once(Some(Backend::Vulkan), Gpu::Auto, &mut stuck, &mut fake).unwrap();
        assert_eq!(p.backend, Backend::Cpu);
        assert_eq!(p.fallback.as_deref(), Some("Vulkan failed: out of memory"));
        assert_eq!(fake.gpu_tries, 1);
        // Light mode's reloads, a prewarm, an engine restart: the GPU is not tried again
        fake.gpu_ok = Ok(());
        for _ in 0..3 {
            let p = load_once(Some(Backend::Vulkan), Gpu::Auto, &mut stuck, &mut fake).unwrap();
            assert_eq!(p.backend, Backend::Cpu);
            assert_eq!(p.fallback.as_deref(), Some("Vulkan failed: out of memory"), "the reason stays on the readout");
        }
        assert_eq!(fake.gpu_tries, 1);
    }

    #[test]
    fn a_gpu_load_that_quietly_lands_on_the_cpu_counts_as_a_fallback() {
        let mut stuck = None;
        let (_, mut p) = load_on_ladder(&rungs(Some(Backend::Cuda), Gpu::Auto, None), |_| {
            Ok(((), Placement { backend: Backend::Cpu, device: "Test CPU".into(), fallback: Some("no CUDA device found".into()) }))
        })
        .unwrap();
        settle(Some(Backend::Cuda), Gpu::Auto, &mut stuck, &mut p);
        assert_eq!(p.fallback.as_deref(), Some("no CUDA device found"));
        assert_eq!(stuck.as_deref(), Some("no CUDA device found"));
    }

    #[test]
    fn gpu_off_and_cpu_builds_never_try_the_gpu() {
        let mut fake = FakeLoader { gpu_ok: Ok(()), gpu_tries: 0 };
        let mut stuck = None;
        let p = load_once(Some(Backend::Cuda), Gpu::Off, &mut stuck, &mut fake).unwrap();
        assert_eq!(p.backend, Backend::Cpu);
        assert_eq!(p.fallback.as_deref(), Some("GPU turned off in Settings"));
        assert_eq!(stuck, None, "turning it off is not a failure to remember");
        // a CPU build: nothing to explain
        let p = load_once(None, Gpu::Auto, &mut stuck, &mut fake).unwrap();
        assert_eq!((p.backend, p.fallback), (Backend::Cpu, None));
        assert_eq!(fake.gpu_tries, 0);
    }

    #[test]
    fn both_rungs_failing_reports_both_errors() {
        let err = load_on_ladder::<()>(&[Backend::Metal, Backend::Cpu], |on| Err(format!("{} broke", on.label()))).unwrap_err();
        assert_eq!(err, "Metal failed: Metal broke; CPU failed: CPU broke");
    }

    #[test]
    fn the_readout_says_cpu_when_either_model_fell_back() {
        let gpu = |b| Placement { backend: b, device: "NVIDIA GeForce RTX 4070".into(), fallback: None };
        let cpu = |why: Option<&str>| Placement { backend: Backend::Cpu, device: "AMD Ryzen 7".into(), fallback: why.map(String::from) };
        assert_eq!(report(None, None), None);
        // both on the GPU; Light mode's freed cleanup model keeps its last placement
        let r = report(Some(&gpu(Backend::Cuda)), Some(&gpu(Backend::Cuda))).unwrap();
        assert_eq!((r.backend, r.device.as_str(), r.detail), (Backend::Cuda, "NVIDIA GeForce RTX 4070", None));
        // only the speech model so far
        assert_eq!(report(Some(&gpu(Backend::Cuda)), None).unwrap().backend, Backend::Cuda);
        // the cleanup model fell back
        let r = report(Some(&gpu(Backend::Cuda)), Some(&cpu(Some("CUDA failed: out of memory")))).unwrap();
        assert_eq!((r.backend, r.device.as_str()), (Backend::Cpu, "AMD Ryzen 7"));
        assert_eq!(r.detail.as_deref(), Some("speech model on CUDA · NVIDIA GeForce RTX 4070; cleanup model: CUDA failed: out of memory"));
        // the same reason for both is said once
        let r = report(Some(&cpu(Some("GPU turned off in Settings"))), Some(&cpu(Some("GPU turned off in Settings")))).unwrap();
        assert_eq!(r.detail.as_deref(), Some("GPU turned off in Settings"));
        // a CPU build
        let r = report(Some(&cpu(None)), Some(&cpu(None))).unwrap();
        assert_eq!((r.backend, r.detail), (Backend::Cpu, None));
    }

    #[test]
    fn this_build_reports_its_gpu() {
        if cfg!(target_os = "macos") {
            assert_eq!(Backend::built(), Some(Backend::Metal));
            assert!(!gpu_build(), "no GPU switch on a Mac");
        }
        assert_eq!(serde_json::to_string(&Backend::Cuda).unwrap(), "\"Cuda\"");
    }

    #[test]
    fn a_dictation_during_the_reload_says_why_it_was_not_cleaned() {
        assert_eq!(no_model_reason(true), "cleanup model warming up");
        assert_eq!(no_model_reason(false), "cleanup model not loaded");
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
