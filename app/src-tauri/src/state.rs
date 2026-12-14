//! The dictation state machine. One thread owns the Recorder and Cues and turns hotkey events into
//! recordings, engine jobs, pastes and history lines. Everything the UI and tray need to read lives
//! in `Shared`, which Tauri manages.
//!
//! The loop never waits on the engine. A finished recording is handed to the engine and joins a
//! queue; the engine's answers come back as messages, so a press while earlier dictations are
//! still being transcribed starts the next recording at once. Dictations are pasted in the order
//! they were spoken, each as soon as it and every one before it are ready. Cleanup has a deadline:
//! past it the corrected raw transcript is pasted (fallback "slow"); an engine that stops answering
//! altogether is restarted and the recordings it held are sent again.
//!
//! The decisions live in `Core`, which talks to the world only through the `World` trait, so the
//! tests drive it with a fake recorder and engine and explicit times.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio::{Job, Recorder};
use crate::cues::Cues;
use crate::engine::{DictationReply, EngineHandle, EngineMsg, Heard, Outcome, Replier};
use crate::hotkey::{HotkeyHandle, KeyEvent};
use crate::models::ModelStatus;
use crate::quiet::Quiet;
use crate::settings::{Mode, Settings};
use crate::store::{HistoryEntry, Store};

const MIN_HOLD: Duration = Duration::from_millis(350);
const PASTED_FOR: Duration = Duration::from_millis(1200);
const ERROR_FOR: Duration = Duration::from_secs(2);
/// How long a reason (too short, nothing heard, cancelled, pasted as heard…) stays on the pill.
const REASON_FOR: Duration = Duration::from_millis(1500);
const LEVEL_EVERY: Duration = Duration::from_millis(50);
const TEST_SECONDS: Duration = Duration::from_secs(4);
/// How often the loop looks at deadlines while dictations are in flight.
const PENDING_EVERY: Duration = Duration::from_millis(50);
/// Extra time on top of the engine's own cleanup deadline before the loop pastes the raw text
/// itself (the engine normally gives up first and answers with fallback "slow").
const CLEAN_GRACE: Duration = Duration::from_millis(1000);
/// An engine busy this long on one dictation is hung: restart it. Longer recordings get their own
/// length on top (`hang_after`): recognition runs faster than real time even on a slow processor,
/// so a long dictation is not mistaken for a hang and lost.
const HANG_AFTER: Duration = Duration::from_secs(20);

fn hang_after(seconds: f32) -> Duration {
    HANG_AFTER + Duration::from_secs_f32(seconds.max(0.0))
}
/// Our own paste (Cmd/Ctrl+V) comes back through the key tap as `Other`; keys seen this long
/// after the paste returned still count as ours and do not cancel a recording in progress.
const OWN_KEYS_SLACK: Duration = Duration::from_millis(250);

pub const LOADING_DETAIL: &str = "Loading models… your words are saved";

#[derive(Clone, Debug, PartialEq)]
pub enum DictationState {
    /// `reason`: why the last dictation pasted nothing, shown for `REASON_FOR`.
    Idle { reason: Option<Reason> },
    Recording { since: Instant },
    Transcribing,
    /// `reason`: pasted, but not as usual (without cleanup, or only copied).
    Pasted { text: String, reason: Option<Reason> },
    /// `msg` is the technical message (logged, and shown when there is no reason).
    Error { msg: String, reason: Option<Reason> },
    Paused,
}

impl DictationState {
    pub const IDLE: DictationState = DictationState::Idle { reason: None };

    pub fn name(&self) -> &'static str {
        match self {
            DictationState::Idle { .. } => "idle",
            DictationState::Recording { .. } => "recording",
            DictationState::Transcribing => "transcribing",
            DictationState::Pasted { .. } => "pasted",
            DictationState::Error { .. } => "error",
            DictationState::Paused => "paused",
        }
    }

    pub fn reason(&self) -> Option<&Reason> {
        match self {
            DictationState::Idle { reason } | DictationState::Pasted { reason, .. } | DictationState::Error { reason, .. } => {
                reason.as_ref()
            }
            _ => None,
        }
    }
}

/// Why a dictation ended the way it did, when that was not a plain paste. Carried by `Idle`
/// (nothing pasted), `Pasted` (pasted, but not as usual) and `Error`; the pill shows it for
/// `REASON_FOR`, and the tray's status line says the same sentence meanwhile.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// Hold mode: released under `MIN_HOLD`.
    TooShort,
    /// The recording had sound but no words came out of it.
    Silence,
    /// The recording was (almost) digital silence: a muted or dead microphone.
    Muted,
    /// Words were heard, but only filler ("um", "uh"), which cleanup removes.
    FillerOnly,
    /// Hold mode: another key went down while the hotkey was held.
    Cancelled,
    /// Escape stopped the recording.
    Escaped,
    /// The hotkey was pressed during a microphone test (Settings, onboarding).
    Busy,
    /// The hotkey was pressed while dictation is paused.
    Paused,
    /// The text could not be pasted, so it is only on the clipboard.
    PasteBlocked,
    /// Settings say clipboard only: the text was copied, not pasted.
    ClipboardOnly,
    /// The transcript was pasted without cleanup; the engine's fallback string says why.
    Fallback(String),
    /// The microphone would not open.
    Mic,
}

/// How a reason looks: `off` is grey (nothing went wrong, nothing to do), `hot` is orange (the
/// user should do something), `ok` is teal (the words arrived, with a note).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Off,
    Hot,
    Ok,
}

/// A reason in words, as sent with `dictation-state`.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ReasonView {
    pub kind: &'static str,
    /// What happened, short enough for the pill's line.
    pub text: String,
    /// What to do or why, after a "·"; may be empty.
    pub hint: String,
    /// The pill's mono tag.
    pub tag: &'static str,
    pub tone: Tone,
}

impl ReasonView {
    /// The one sentence: the tray's status line and the onboarding step say this.
    pub fn sentence(&self) -> String {
        if self.hint.is_empty() { self.text.clone() } else { format!("{} · {}", self.text, self.hint) }
    }
}

/// "⌘V" on macOS, "Ctrl+V" elsewhere.
fn paste_chord() -> &'static str {
    if cfg!(target_os = "macos") { "⌘V" } else { "Ctrl+V" }
}

impl Reason {
    pub fn kind(&self) -> &'static str {
        match self {
            Reason::TooShort => "too_short",
            Reason::Silence => "silence",
            Reason::Muted => "muted",
            Reason::FillerOnly => "filler_only",
            Reason::Cancelled => "cancelled",
            Reason::Escaped => "escaped",
            Reason::Busy => "busy",
            Reason::Paused => "paused",
            Reason::PasteBlocked => "paste_blocked",
            Reason::ClipboardOnly => "clipboard_only",
            Reason::Fallback(_) => "fallback",
            Reason::Mic => "mic",
        }
    }

    /// The words for this reason; `key` is the hotkey's label ("fn", "Right Ctrl", "⇧⌘B").
    pub fn view(&self, key: &str) -> ReasonView {
        let (text, hint, tag, tone): (&str, String, &'static str, Tone) = match self {
            Reason::TooShort => ("Too quick to catch", format!("hold {key} a little longer"), "TOO SHORT", Tone::Off),
            Reason::Silence => ("Didn't hear any words", "try again a little closer to the mic".into(), "NOTHING HEARD", Tone::Off),
            Reason::Muted => ("The microphone sent only silence", "check it isn't muted".into(), "MIC SILENT", Tone::Hot),
            Reason::FillerOnly => ("Nothing to paste", "only filler words were heard".into(), "NOTHING HEARD", Tone::Off),
            Reason::Cancelled => ("Cancelled", format!("another key was pressed while holding {key}"), "CANCELLED", Tone::Off),
            Reason::Escaped => ("Cancelled", "Escape stops without pasting".into(), "CANCELLED", Tone::Off),
            Reason::Busy => ("Testing the microphone", format!("use {key} again when the test ends"), "BUSY", Tone::Off),
            Reason::Paused => ("Dictation is paused", "resume it from the menu bar".into(), "PAUSED", Tone::Off),
            Reason::PasteBlocked => ("Couldn't paste here", format!("it's on the clipboard, press {}", paste_chord()), "COPIED", Tone::Hot),
            Reason::ClipboardOnly => ("Copied", format!("press {} to paste", paste_chord()), "COPIED", Tone::Ok),
            Reason::Fallback(why) => ("Pasted as heard", fallback_hint(why).into(), "AS HEARD", Tone::Ok),
            Reason::Mic => ("Microphone unavailable", "check it's connected and Dixi may use it".into(), "NO MIC", Tone::Hot),
        };
        ReasonView { kind: self.kind(), text: text.into(), hint, tag, tone }
    }
}

/// Why cleanup was skipped, for the engine's fallback strings (`llm.rs`, `engine.rs`, `state.rs`).
fn fallback_hint(why: &str) -> &'static str {
    match why {
        "slow" => "cleanup took too long",
        "cleanup model warming up" => "cleanup was still starting up",
        "cleanup model not loaded" => "the cleanup model isn't loaded",
        "engine restarted" => "the speech engine restarted",
        "truncated" => "too long to tidy in one go",
        "empty" | "runaway" | "duplicated" | "repeated-context" => "the tidied version didn't match what you said",
        w if w.starts_with("error") => "cleanup ran into an error",
        _ => "without cleanup",
    }
}

/// Below this peak (about -54 dBFS) a recording is silence from the device, not a quiet room.
const MUTED_PEAK: f32 = 0.002;

/// Why a dictation gave nothing to paste: no words from a silent device, no words, or only filler.
pub fn empty_reason(raw: &str, peak: f32) -> Reason {
    if !raw.trim().is_empty() {
        Reason::FillerOnly
    } else if peak < MUTED_PEAK {
        Reason::Muted
    } else {
        Reason::Silence
    }
}

/// The reason for a paste that went wrong: a clipboard failure has none (the text is not even
/// copied, so the error is shown as it is).
pub fn paste_error_reason(err: &str) -> Option<Reason> {
    (!err.starts_with("clipboard")).then_some(Reason::PasteBlocked)
}

/// The note on a successful paste: cleanup skipped, else clipboard only, else none.
pub fn pasted_reason(fallback: Option<&str>, paste: bool) -> Option<Reason> {
    match fallback {
        Some(f) => Some(Reason::Fallback(f.to_string())),
        None if !paste => Some(Reason::ClipboardOnly),
        None => None,
    }
}

/// Largest absolute sample: how loud the recording got.
fn peak(pcm: &[f32]) -> f32 {
    pcm.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// Payload of the `dictation-state` event.
#[derive(Serialize, Clone)]
pub struct StatePayload {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ReasonView>,
}

impl StatePayload {
    /// `key` is the hotkey's label, for reasons that name it.
    pub fn new(s: &DictationState, key: &str) -> Self {
        let (text, detail) = match s {
            DictationState::Pasted { text, .. } => (Some(text.clone()), None),
            DictationState::Error { msg, reason: None } => (None, Some(msg.clone())),
            _ => (None, None),
        };
        StatePayload { state: s.name(), text, detail, reason: s.reason().map(|r| r.view(key)) }
    }
}

/// Messages into the state loop.
pub enum Msg {
    /// A hotkey event and when the tap saw it, so a press read late is judged by its own time.
    Key(KeyEvent, Instant),
    SetPaused(bool),
    /// Record 4 s, transcribe, do not paste.
    TestRecording(oneshot::Sender<Result<Outcome, String>>),
    /// An engine answer for the dictation with this sequence number.
    Engine(u64, DictationReply),
}

/// Everything shared between the state loop, commands and tray.
pub struct Shared {
    pub data_dir: PathBuf,
    pub store: Store,
    pub settings: Mutex<Settings>,
    pub state: Mutex<DictationState>,
    pub engine: EngineHandle,
    pub hotkey: Mutex<Option<HotkeyHandle>>,
    pub models: Mutex<(ModelStatus, ModelStatus)>,
    pub last: Mutex<Option<HistoryEntry>>,
    pub tx: Sender<Msg>,
}

impl Shared {
    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    pub fn state(&self) -> DictationState {
        self.state.lock().unwrap().clone()
    }
    /// Either model is being loaded (at launch, after a download, or after an engine restart).
    pub fn models_loading(&self) -> bool {
        let m = self.models.lock().unwrap();
        matches!(m.0, ModelStatus::Loading) || matches!(m.1, ModelStatus::Loading)
    }
}

pub type SharedState = Arc<Shared>;

/// Sets the state, emits `dictation-state`, and refreshes tray and pill.
pub fn set_state(app: &AppHandle, new: DictationState) {
    set_state_detail(app, new, None);
}

/// `set_state` with a line for the pill ("Loading models… your words are saved").
pub fn set_state_detail(app: &AppHandle, new: DictationState, detail: Option<&str>) {
    let shared = app.state::<SharedState>();
    *shared.state.lock().unwrap() = new.clone();
    let key = crate::hotkey::key_label(&shared.settings().hotkey);
    let mut payload = StatePayload::new(&new, &key);
    if let Some(d) = detail {
        payload.detail = Some(d.to_string());
    }
    let _ = app.emit("dictation-state", payload);
    crate::tray::refresh(app);
    crate::pill::sync(app, &new);
}

/// Appends a history line, remembers it as the last entry, emits `history-added`.
pub fn record_history(app: &AppHandle, entry: HistoryEntry) {
    let shared = app.state::<SharedState>();
    if let Err(e) = shared.store.append_history(&entry) {
        log::error!("history append failed: {e}");
    }
    if entry.mode != "learn" {
        *shared.last.lock().unwrap() = Some(entry.clone());
    }
    let _ = app.emit("history-added", json!({ "entry": entry }));
}

pub fn entry_from_outcome(o: &Outcome, cleanup: bool) -> HistoryEntry {
    let mode = if cleanup && o.fallback.is_none() { "clean" } else { "raw" };
    HistoryEntry {
        id: crate::store::new_id(),
        ts: crate::store::now_rfc3339(),
        raw: o.raw.clone(),
        text: o.text.clone(),
        mode: mode.into(),
        fallback: o.fallback.clone(),
        asr_ms: o.asr_ms,
        clean_ms: o.clean_ms,
        acknowledged: o.changes.is_empty(),
        changes: o.changes.clone(),
        continued: o.continues,
        ..Default::default()
    }
}

/// Spawns the state loop thread. `rx` carries hotkey events (forwarded as `Msg::Key`), commands
/// and engine answers.
pub fn spawn_loop(app: AppHandle, rx: Receiver<Msg>) {
    std::thread::Builder::new()
        .name("dictation-state".into())
        .spawn(move || {
            let mut world = AppWorld { app, recorder: Recorder::new(), cues: Cues::new(), quiet: Quiet::default() };
            let mut core = Core::default();
            loop {
                let received = match core.wait(Instant::now()) {
                    Some(wait) => rx.recv_timeout(wait),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match received {
                    Ok(msg) => core.handle(&mut world, msg, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                core.tick(&mut world, Instant::now());
            }
        })
        .expect("spawn state loop");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sound {
    Start,
    Stop,
    Error,
}

/// Everything the state machine does to the outside world.
trait World {
    fn settings(&self) -> Settings;
    fn show(&mut self, state: &DictationState, detail: Option<&str>);
    /// Called every `LEVEL_EVERY` while recording (the pill's meter).
    fn level(&mut self);
    fn mic_start(&mut self) -> Result<(), String>;
    fn mic_stop(&mut self) -> Job;
    fn mic_warm(&mut self, on: bool);
    fn sound(&mut self, s: Sound);
    fn hush(&mut self);
    fn restore(&mut self);
    /// Hands a recording to the engine; its answers come back as `Msg::Engine(seq, ..)`.
    fn submit(&mut self, seq: u64, job: Job);
    /// Key down: in Light mode the engine reloads a freed cleanup model meanwhile.
    fn prewarm(&mut self);
    fn models_loading(&self) -> bool;
    fn engine_busy_for(&self) -> Option<Duration>;
    fn restart_engine(&mut self) -> Result<(), String>;
    /// `continues`: joined to the previous paste (`paste::paste_dictation`).
    fn paste(&mut self, text: &str, paste: bool, continues: bool) -> Result<(), String>;
    fn record(&mut self, entry: HistoryEntry);
}

struct AppWorld {
    app: AppHandle,
    recorder: Recorder,
    cues: Cues,
    quiet: Quiet,
}

impl AppWorld {
    fn shared(&self) -> SharedState {
        self.app.state::<SharedState>().inner().clone()
    }
}

impl World for AppWorld {
    fn settings(&self) -> Settings {
        self.shared().settings()
    }
    fn show(&mut self, state: &DictationState, detail: Option<&str>) {
        set_state_detail(&self.app, state.clone(), detail);
    }
    fn level(&mut self) {
        let _ = self.app.emit("audio-level", json!({ "rms": self.recorder.level() }));
    }
    fn mic_start(&mut self) -> Result<(), String> {
        self.recorder.start()
    }
    fn mic_stop(&mut self) -> Job {
        self.recorder.stop()
    }
    fn mic_warm(&mut self, on: bool) {
        self.recorder.set_warm(on);
    }
    fn sound(&mut self, s: Sound) {
        match s {
            Sound::Start => self.cues.start(),
            Sound::Stop => self.cues.stop(),
            Sound::Error => self.cues.error(),
        }
    }
    fn hush(&mut self) {
        self.quiet.hush();
    }
    fn restore(&mut self) {
        self.quiet.restore();
    }
    fn submit(&mut self, seq: u64, job: Job) {
        let shared = self.shared();
        let tx = shared.tx.clone();
        let reply = Replier::new(move |r| {
            let _ = tx.send(Msg::Engine(seq, r));
        });
        shared.engine.send(EngineMsg::Dictate { job, reply });
    }
    fn prewarm(&mut self) {
        self.shared().engine.send(EngineMsg::Prewarm);
    }
    fn models_loading(&self) -> bool {
        self.shared().models_loading()
    }
    fn engine_busy_for(&self) -> Option<Duration> {
        self.shared().engine.busy_for()
    }
    fn restart_engine(&mut self) -> Result<(), String> {
        self.shared().engine.restart()
    }
    fn paste(&mut self, text: &str, paste: bool, continues: bool) -> Result<(), String> {
        crate::paste::paste_dictation(text, paste, continues).map(|_| ())
    }
    fn record(&mut self, entry: HistoryEntry) {
        record_history(&self.app, entry);
    }
}

/// The recording in progress.
struct Rec {
    since: Instant,
    /// A test recording: stop at the deadline and answer here instead of pasting.
    test: Option<(Instant, oneshot::Sender<Result<Outcome, String>>)>,
    /// The hotkey was pressed during a test recording: say why nothing happens.
    busy: bool,
}

/// A recording handed to the engine and not pasted yet.
struct Pending {
    seq: u64,
    /// Kept until the engine has heard it, to send again if the engine is restarted.
    job: Job,
    heard: Option<(Heard, Instant)>,
    done: Option<Result<Outcome, String>>,
    cleanup: bool,
    paste: bool,
    test: Option<oneshot::Sender<Result<Outcome, String>>>,
    resent: bool,
    /// The recording's loudest sample: tells a muted microphone from a quiet speaker.
    peak: f32,
    /// The recording's length (`job` is emptied once heard).
    seconds: f32,
}

impl Pending {
    /// The corrected raw transcript, as pasted when cleanup does not answer.
    fn raw_outcome(&self, reason: &str, now: Instant) -> Option<Outcome> {
        let (h, at) = self.heard.as_ref()?;
        Some(Outcome {
            raw: h.raw.clone(),
            text: h.text.clone(),
            fallback: Some(reason.to_string()),
            asr_ms: h.asr_ms,
            clean_ms: now.saturating_duration_since(*at).as_millis() as u32,
            changes: h.changes.clone(),
            continues: h.continues,
        })
    }
}

#[derive(Default)]
struct Core {
    rec: Option<Rec>,
    queue: VecDeque<Pending>,
    next_seq: u64,
    paused: bool,
    /// Pasted or Error, shown until the instant.
    banner: Option<(DictationState, Instant)>,
    shown: Option<(DictationState, Option<String>)>,
    /// When our last paste ran (start, end + slack): `Other` keys in this span are our own.
    own_keys: Option<(Instant, Instant)>,
}

impl Core {
    /// How long the loop may sleep before the next `tick`: the level-meter period while
    /// recording, the deadline check while dictations are in progress, until a Pasted/Error
    /// banner expires, or (None) until the next message, so an idle app does not wake.
    fn wait(&self, now: Instant) -> Option<Duration> {
        if self.rec.is_some() {
            Some(LEVEL_EVERY)
        } else if !self.queue.is_empty() {
            Some(PENDING_EVERY)
        } else {
            self.banner.as_ref().map(|(_, until)| until.saturating_duration_since(now))
        }
    }

    fn handle(&mut self, w: &mut impl World, msg: Msg, now: Instant) {
        match msg {
            Msg::Key(ev, at) => self.key(w, ev, at),
            Msg::SetPaused(true) => {
                if self.rec.is_some() {
                    self.cancel(w, None);
                }
                self.paused = true;
                w.mic_warm(false);
            }
            Msg::SetPaused(false) => {
                self.paused = false;
                w.mic_warm(true);
            }
            Msg::TestRecording(reply) => {
                if self.rec.is_some() {
                    let _ = reply.send(Err("busy: a dictation is in progress".into()));
                } else if self.start(w, now) {
                    if let Some(r) = self.rec.as_mut() {
                        r.test = Some((now + TEST_SECONDS, reply));
                    }
                } else {
                    let _ = reply.send(Err("could not open the microphone".into()));
                }
            }
            Msg::Engine(seq, reply) => self.engine(w, seq, reply, now),
        }
        self.drain(w);
        self.render(w);
    }

    fn tick(&mut self, w: &mut impl World, now: Instant) {
        if self.rec.is_some() {
            w.level();
            if self.rec.as_ref().is_some_and(|r| r.test.as_ref().is_some_and(|(deadline, _)| now >= *deadline)) {
                self.finish(w);
            }
        }
        // Cleanup that has not answered well past its deadline: paste what was heard.
        for p in self.queue.iter_mut().filter(|p| p.done.is_none()) {
            let late = p.heard.as_ref().is_some_and(|(h, at)| now >= *at + Duration::from_millis(h.budget_ms as u64) + CLEAN_GRACE);
            if late {
                log::warn!("deliver: #{} cleanup did not answer in time, pasting the transcript", p.seq);
                p.done = p.raw_outcome("slow", now).map(Ok);
            }
        }
        let longest = self.queue.iter().filter(|p| p.done.is_none()).map(|p| p.seconds).reduce(f32::max);
        if longest.is_some_and(|s| w.engine_busy_for().is_some_and(|d| d >= hang_after(s))) {
            self.recover(w, now, "the speech engine stopped answering");
        }
        self.drain(w);
        if self.banner.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.banner = None;
        }
        self.render(w);
    }

    fn key(&mut self, w: &mut impl World, ev: KeyEvent, at: Instant) {
        if let Some(r) = self.rec.as_mut().filter(|r| r.test.is_some()) {
            r.busy |= ev == KeyEvent::Down;
            return;
        }
        let mode = w.settings().mode;
        let name = match &self.rec {
            Some(_) => "recording",
            None if self.paused => "paused",
            None if !self.queue.is_empty() => "transcribing",
            None => "idle",
        };
        log::info!("key: {ev:?} in {name} ({} ms old, {} in progress)", at.elapsed().as_millis(), self.queue.len());
        if self.paused && self.rec.is_none() {
            if ev == KeyEvent::Down {
                self.note(Reason::Paused);
            }
            return;
        }
        let Some(since) = self.rec.as_ref().map(|r| r.since) else {
            // Idle, showing a result, or earlier dictations still in progress: a press records.
            if ev == KeyEvent::Down {
                self.start(w, at);
            }
            return;
        };
        let held = at.saturating_duration_since(since);
        match (ev, mode) {
            (KeyEvent::Escape, _) => self.cancel(w, Some(Reason::Escaped)),
            (KeyEvent::Up, Mode::Hold) if held < MIN_HOLD => self.cancel(w, Some(Reason::TooShort)),
            (KeyEvent::Up, Mode::Hold) => self.finish(w),
            (KeyEvent::Other, Mode::Hold) => {
                if self.own_keys.is_some_and(|(from, to)| at >= from && at <= to) {
                    log::info!("key: Other from our own paste, ignored");
                } else {
                    self.cancel(w, Some(Reason::Cancelled));
                }
            }
            (KeyEvent::Down, Mode::Toggle) if held >= MIN_HOLD => self.finish(w),
            _ => {}
        }
    }

    fn start(&mut self, w: &mut impl World, at: Instant) -> bool {
        let settings = w.settings();
        // Light mode: reload the cleanup model while the user speaks (a no-op when it is loaded).
        w.prewarm();
        match w.mic_start() {
            Ok(()) => {
                if settings.cues {
                    w.sound(Sound::Start);
                }
                if settings.quiet_others {
                    w.hush();
                }
                self.banner = None;
                self.rec = Some(Rec { since: at, test: None, busy: false });
                true
            }
            Err(e) => {
                self.fail_with(w, format!("Microphone: {e}"), Some(Reason::Mic));
                false
            }
        }
    }

    /// Drops the recording; `reason` (none when pausing) says why on the pill.
    fn cancel(&mut self, w: &mut impl World, reason: Option<Reason>) {
        let Some(rec) = self.rec.take() else { return };
        let _ = w.mic_stop();
        w.restore();
        if let Some((_, reply)) = rec.test {
            let _ = reply.send(Err("cancelled".into()));
        }
        if let Some(r) = reason {
            log::info!("key: recording dropped ({})", r.kind());
            self.note(r);
        }
    }

    /// Shows why nothing was pasted, for `REASON_FOR`.
    fn note(&mut self, reason: Reason) {
        self.banner = Some((DictationState::Idle { reason: Some(reason) }, Instant::now() + REASON_FOR));
    }

    /// Ends the recording and hands it to the engine.
    fn finish(&mut self, w: &mut impl World) {
        let Some(rec) = self.rec.take() else { return };
        let mut job = w.mic_stop();
        w.restore();
        let settings = w.settings();
        if settings.cues {
            w.sound(Sound::Stop);
        }
        job.raw_only = !settings.cleanup;
        job.test = rec.test.is_some();
        let peak = peak(&job.pcm16k);
        let seconds = job.seconds;
        let seq = self.next_seq;
        self.next_seq += 1;
        log::info!("queue: #{seq} submitted ({:.1} s, {} ahead)", job.seconds, self.queue.len());
        w.submit(seq, job.clone());
        self.queue.push_back(Pending {
            seq,
            job,
            heard: None,
            done: None,
            cleanup: settings.cleanup,
            paste: settings.paste,
            test: rec.test.map(|(_, reply)| reply),
            resent: false,
            peak,
            seconds,
        });
    }

    fn engine(&mut self, w: &mut impl World, seq: u64, reply: DictationReply, now: Instant) {
        let Some(p) = self.queue.iter_mut().find(|p| p.seq == seq) else {
            log::info!("queue: late answer for #{seq} ignored");
            return;
        };
        match reply {
            DictationReply::Heard(h) => {
                p.heard = Some((h, now));
                p.job = Job::default();
            }
            DictationReply::Done(result) => {
                if p.done.is_some() {
                    return;
                }
                if matches!(&result, Err(e) if e == "engine stopped") {
                    return self.recover(w, now, "the speech engine stopped");
                }
                p.done = Some(result);
            }
        }
    }

    /// The engine is gone or hung: start a fresh one and send it every recording it has not
    /// heard yet (once); what was already heard is pasted as heard.
    fn recover(&mut self, w: &mut impl World, now: Instant, why: &str) {
        log::warn!("engine: {why}; restarting it");
        let restarted = w.restart_engine();
        for i in 0..self.queue.len() {
            if self.queue[i].done.is_some() {
                continue;
            }
            if let Some(o) = self.queue[i].raw_outcome("engine restarted", now) {
                self.queue[i].done = Some(Ok(o));
                continue;
            }
            match &restarted {
                Ok(()) if !self.queue[i].resent => {
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    let p = &mut self.queue[i];
                    log::info!("queue: #{} sent again as #{seq}", p.seq);
                    p.seq = seq;
                    p.resent = true;
                    w.submit(seq, p.job.clone());
                }
                Ok(()) => self.queue[i].done = Some(Err("the speech engine stopped answering".into())),
                Err(e) => self.queue[i].done = Some(Err(e.clone())),
            }
        }
    }

    /// Pastes every finished dictation at the head of the queue, oldest first.
    fn drain(&mut self, w: &mut impl World) {
        while self.queue.front().is_some_and(|p| p.done.is_some()) {
            let Some(p) = self.queue.pop_front() else { break };
            self.deliver(w, p);
        }
    }

    fn deliver(&mut self, w: &mut impl World, p: Pending) {
        let Some(result) = p.done else { return };
        if let Some(reply) = p.test {
            let _ = reply.send(result.clone());
            match result {
                Ok(o) => self.banner = Some((DictationState::Pasted { text: o.text, reason: None }, Instant::now() + PASTED_FOR)),
                Err(e) => self.fail(w, e),
            }
            return;
        }
        let outcome = match result {
            Ok(o) => o,
            Err(e) => {
                log::info!("deliver: #{} failed: {e}", p.seq);
                return self.fail(w, e);
            }
        };
        if outcome.text.trim().is_empty() {
            let reason = empty_reason(&outcome.raw, p.peak);
            log::info!("deliver: #{} nothing to paste ({}, peak {:.4})", p.seq, reason.kind(), p.peak);
            return self.note(reason);
        }
        let from = Instant::now();
        let pasted = w.paste(&outcome.text, p.paste, outcome.continues);
        self.own_keys = Some((from, Instant::now() + OWN_KEYS_SLACK));
        w.record(entry_from_outcome(&outcome, p.cleanup));
        match pasted {
            Ok(()) => {
                log::info!("deliver: #{} pasted{}", p.seq, outcome.fallback.as_deref().map(|f| format!(" (fallback: {f})")).unwrap_or_default());
                let reason = pasted_reason(outcome.fallback.as_deref(), p.paste);
                let until = Instant::now() + if reason.is_some() { REASON_FOR } else { PASTED_FOR };
                self.banner = Some((DictationState::Pasted { text: outcome.text, reason }, until));
            }
            Err(e) => {
                let reason = paste_error_reason(&e);
                let msg = match reason {
                    Some(_) => format!("Paste failed: {e} (text is on the clipboard)"),
                    None => format!("Paste failed: {e}"),
                };
                self.fail_with(w, msg, reason);
            }
        }
    }

    fn fail(&mut self, w: &mut impl World, msg: String) {
        self.fail_with(w, msg, None);
    }

    fn fail_with(&mut self, w: &mut impl World, msg: String, reason: Option<Reason>) {
        log::error!("{msg}");
        if w.settings().cues {
            w.sound(Sound::Error);
        }
        self.banner = Some((DictationState::Error { msg, reason }, Instant::now() + ERROR_FOR));
    }

    /// What the pill, tray and board should show now; pushed only when it changed.
    fn render(&mut self, w: &mut impl World) {
        let waiting = self.queue.len();
        let (state, detail) = if let Some(r) = &self.rec {
            let detail = if r.busy {
                Some(Reason::Busy.view(&crate::hotkey::key_label(&w.settings().hotkey)).sentence())
            } else {
                (waiting > 0).then(|| format!("Listening · {waiting} in progress"))
            };
            (DictationState::Recording { since: r.since }, detail)
        } else if let Some((s, _)) = self.banner.as_ref().filter(|_| self.paused) {
            // A key pressed while paused: say so, then back to Paused.
            (s.clone(), None)
        } else if self.paused {
            (DictationState::Paused, None)
        } else if waiting > 0 {
            let detail = if w.models_loading() {
                Some(LOADING_DETAIL.to_string())
            } else {
                (waiting > 1).then(|| format!("Transcribing… {} more waiting", waiting - 1))
            };
            (DictationState::Transcribing, detail)
        } else if let Some((s, _)) = &self.banner {
            (s.clone(), None)
        } else {
            (DictationState::IDLE, None)
        };
        let changed_state = self.shown.as_ref().is_none_or(|(s, _)| *s != state);
        if !changed_state && self.shown.as_ref().is_some_and(|(_, d)| *d == detail) {
            return;
        }
        if changed_state {
            log::info!("state: {}", state.name());
        }
        w.show(&state, detail.as_deref());
        self.shown = Some((state, detail));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyEvent::*;

    #[derive(Default)]
    struct Fake {
        settings: Settings,
        mic_fails: bool,
        loading: bool,
        busy: Option<Duration>,
        restart_refused: bool,
        restarts: usize,
        recording: bool,
        submitted: Vec<(u64, Job)>,
        pasted: Vec<String>,
        joins: Vec<bool>,
        history: Vec<HistoryEntry>,
        shown: Vec<(String, Option<String>)>,
        reasons: Vec<Option<&'static str>>,
        sounds: Vec<Sound>,
        /// The microphone records digital silence.
        silent: bool,
        paste_err: Option<String>,
        warm: Vec<bool>,
        prewarms: usize,
        next_pcm: f32,
    }

    impl World for Fake {
        fn settings(&self) -> Settings {
            self.settings.clone()
        }
        fn show(&mut self, state: &DictationState, detail: Option<&str>) {
            self.shown.push((state.name().to_string(), detail.map(str::to_string)));
            self.reasons.push(state.reason().map(Reason::kind));
        }
        fn level(&mut self) {}
        fn mic_start(&mut self) -> Result<(), String> {
            if self.mic_fails {
                return Err("no microphone found".into());
            }
            self.recording = true;
            Ok(())
        }
        fn mic_stop(&mut self) -> Job {
            self.recording = false;
            // Each recording is told apart by its one sample.
            self.next_pcm += 1.0;
            let sample = if self.silent { 0.0 } else { self.next_pcm };
            Job { pcm16k: vec![sample], raw_only: false, seconds: 1.0, test: false }
        }
        fn mic_warm(&mut self, on: bool) {
            self.warm.push(on);
        }
        fn sound(&mut self, s: Sound) {
            self.sounds.push(s);
        }
        fn hush(&mut self) {}
        fn restore(&mut self) {}
        fn submit(&mut self, seq: u64, job: Job) {
            self.submitted.push((seq, job));
        }
        fn prewarm(&mut self) {
            self.prewarms += 1;
        }
        fn models_loading(&self) -> bool {
            self.loading
        }
        fn engine_busy_for(&self) -> Option<Duration> {
            self.busy
        }
        fn restart_engine(&mut self) -> Result<(), String> {
            if self.restart_refused {
                return Err("speech engine stopped responding; quit and reopen Dixi".into());
            }
            self.restarts += 1;
            self.busy = None;
            Ok(())
        }
        fn paste(&mut self, text: &str, _paste: bool, continues: bool) -> Result<(), String> {
            self.pasted.push(text.to_string());
            self.joins.push(continues);
            self.paste_err.clone().map_or(Ok(()), Err)
        }
        fn record(&mut self, entry: HistoryEntry) {
            self.history.push(entry);
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn key(c: &mut Core, w: &mut Fake, ev: KeyEvent, at: Instant) {
        c.handle(w, Msg::Key(ev, at), at);
    }

    /// A hold from `at` for `held`.
    fn hold(c: &mut Core, w: &mut Fake, at: Instant, held: Duration) {
        key(c, w, Down, at);
        key(c, w, Up, at + held);
    }

    fn done(c: &mut Core, w: &mut Fake, seq: u64, text: &str, now: Instant) {
        let o = Outcome { raw: text.into(), text: text.into(), ..Default::default() };
        c.handle(w, Msg::Engine(seq, DictationReply::Done(Ok(o))), now);
    }

    fn heard(c: &mut Core, w: &mut Fake, seq: u64, text: &str, now: Instant) {
        let h = Heard { raw: text.into(), text: text.into(), asr_ms: 70, budget_ms: 2500, changes: vec![], continues: false };
        c.handle(w, Msg::Engine(seq, DictationReply::Heard(h)), now);
    }

    fn last_shown(w: &Fake) -> (String, Option<String>) {
        w.shown.last().cloned().unwrap_or_default()
    }

    /// The state shown last and the kind of its reason.
    fn last_reason(w: &Fake) -> (String, Option<&'static str>) {
        (last_shown(w).0, w.reasons.last().copied().flatten())
    }

    fn outcome(c: &mut Core, w: &mut Fake, seq: u64, o: Outcome, now: Instant) {
        c.handle(w, Msg::Engine(seq, DictationReply::Done(Ok(o))), now);
    }

    #[test]
    fn a_press_while_transcribing_records_and_both_paste_in_order() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        assert_eq!(w.submitted.len(), 1);
        assert_eq!(last_shown(&w).0, "transcribing");

        // The next press lands while #0 is still with the engine: it records at once.
        key(&mut c, &mut w, Down, t0 + ms(1100));
        assert!(w.recording);
        assert_eq!(last_shown(&w), ("recording".into(), Some("Listening · 1 in progress".into())));
        // Hold mode: its own Up ends it as usual.
        key(&mut c, &mut w, Up, t0 + ms(2500));
        assert!(!w.recording);
        assert_eq!(w.submitted.iter().map(|(s, _)| *s).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(last_shown(&w), ("transcribing".into(), Some("Transcribing… 1 more waiting".into())));

        // Even if the second answer came first, the first dictation pastes first.
        done(&mut c, &mut w, 1, "second", t0 + ms(2600));
        assert!(w.pasted.is_empty());
        done(&mut c, &mut w, 0, "first", t0 + ms(2700));
        assert_eq!(w.pasted, vec!["first", "second"]);
        assert_eq!(w.history.len(), 2);
        assert_eq!(last_shown(&w).0, "pasted");
    }

    #[test]
    fn a_continuation_is_pasted_joined_and_marked_in_history() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "First part.", t0 + ms(1200));
        hold(&mut c, &mut w, t0 + ms(3000), ms(1000));
        let o = Outcome { raw: "and more".into(), text: "and more".into(), continues: true, ..Default::default() };
        c.handle(&mut w, Msg::Engine(1, DictationReply::Done(Ok(o))), t0 + ms(4200));
        assert_eq!(w.joins, vec![false, true]);
        assert!(!w.history[0].continued && w.history[1].continued);
        // cleanup too slow: the heard text still continues
        hold(&mut c, &mut w, t0 + ms(6000), ms(1000));
        let h = Heard { raw: "then x".into(), text: "then x".into(), asr_ms: 70, budget_ms: 2500, changes: vec![], continues: true };
        c.handle(&mut w, Msg::Engine(2, DictationReply::Heard(h)), t0 + ms(7100));
        c.tick(&mut w, t0 + ms(7100) + ms(2500) + CLEAN_GRACE);
        assert_eq!(w.joins, vec![false, true, true]);
        assert!(w.history[2].continued);
    }

    #[test]
    fn a_short_tap_is_judged_by_its_tap_time() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        key(&mut c, &mut w, Down, t0);
        // The Up was tapped 100 ms after the Down but read much later: still a short tap.
        c.handle(&mut w, Msg::Key(Up, t0 + ms(100)), t0 + ms(2000));
        assert!(w.submitted.is_empty());
        assert_eq!(last_shown(&w).0, "idle");
    }

    #[test]
    fn our_own_paste_keys_do_not_cancel_the_next_recording() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(800));
        key(&mut c, &mut w, Down, t0 + ms(900));
        assert!(w.recording);
        // #0 is ready and pastes while the user is speaking #1; the tap sees our Cmd+V.
        done(&mut c, &mut w, 0, "first", Instant::now());
        assert_eq!(w.pasted, vec!["first"]);
        key(&mut c, &mut w, Other, Instant::now());
        assert!(w.recording, "a key from our own paste cancelled the recording");
        // A real key later still cancels, as Hold mode always did.
        key(&mut c, &mut w, Other, Instant::now() + ms(2000));
        assert!(!w.recording);
        assert_eq!(w.submitted.len(), 1);
    }

    #[test]
    fn slow_cleanup_pastes_what_was_heard() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        heard(&mut c, &mut w, 0, "ask Tiran about it", t0 + ms(1100));
        c.tick(&mut w, t0 + ms(1100) + ms(2500));
        assert!(w.pasted.is_empty(), "pasted before the deadline");
        c.tick(&mut w, t0 + ms(1100) + ms(2500) + CLEAN_GRACE);
        assert_eq!(w.pasted, vec!["ask Tiran about it"]);
        assert_eq!(w.history[0].fallback.as_deref(), Some("slow"));
        assert_eq!(w.history[0].mode, "raw");
        // The cleaned text arriving afterwards is not pasted a second time.
        done(&mut c, &mut w, 0, "Ask Tiran about it.", t0 + ms(5000));
        assert_eq!(w.pasted.len(), 1);
    }

    #[test]
    fn a_hung_engine_is_restarted_and_gets_the_recording_again() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        hold(&mut c, &mut w, t0 + ms(1200), ms(1000));
        let first_pcm = w.submitted[0].1.pcm16k.clone();
        w.busy = Some(ms(5000));
        c.tick(&mut w, t0 + ms(6000));
        assert_eq!(w.restarts, 0, "five seconds is not a hang");
        w.busy = Some(hang_after(1.0));
        c.tick(&mut w, t0 + ms(25_000));
        assert_eq!(w.restarts, 1);
        // Both recordings went to the new engine, in order, under new numbers.
        let resent: Vec<u64> = w.submitted[2..].iter().map(|(s, _)| *s).collect();
        assert_eq!(resent, vec![2, 3]);
        assert_eq!(w.submitted[2].1.pcm16k, first_pcm);
        // The old engine's dying answers are ignored.
        c.handle(&mut w, Msg::Engine(0, DictationReply::Done(Err("engine stopped".into()))), t0 + ms(25_100));
        assert_eq!(w.restarts, 1);
        done(&mut c, &mut w, 2, "first", t0 + ms(26_000));
        done(&mut c, &mut w, 3, "second", t0 + ms(26_100));
        assert_eq!(w.pasted, vec!["first", "second"]);
    }

    #[test]
    fn a_long_recording_gets_longer_before_it_counts_as_a_hang() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        c.queue[0].seconds = 120.0; // a two-minute toggle dictation on a slow processor
        w.busy = Some(HANG_AFTER + Duration::from_secs(30));
        c.tick(&mut w, t0 + ms(60_000));
        assert_eq!(w.restarts, 0, "still recognising a long recording");
        w.busy = Some(hang_after(120.0));
        c.tick(&mut w, t0 + ms(150_000));
        assert_eq!(w.restarts, 1);
    }

    #[test]
    fn an_engine_that_cannot_be_restarted_fails_visibly() {
        let (mut c, mut w) = (Core::default(), Fake { restart_refused: true, ..Default::default() });
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        c.handle(&mut w, Msg::Engine(0, DictationReply::Done(Err("engine stopped".into()))), t0 + ms(1100));
        assert!(w.pasted.is_empty());
        assert_eq!(last_shown(&w).0, "error");
        assert_eq!(w.sounds.last(), Some(&Sound::Error));
    }

    #[test]
    fn a_dictation_waiting_on_model_load_says_so() {
        let (mut c, mut w) = (Core::default(), Fake { loading: true, ..Default::default() });
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        assert_eq!(last_shown(&w), ("transcribing".into(), Some(LOADING_DETAIL.into())));
        // Loading takes long but is not a hang: nothing is busy, nothing restarts.
        c.tick(&mut w, t0 + ms(30_000));
        assert_eq!(w.restarts, 0);
        w.loading = false;
        c.tick(&mut w, t0 + ms(30_050));
        assert_eq!(last_shown(&w), ("transcribing".into(), None));
        done(&mut c, &mut w, 0, "kept", t0 + ms(31_000));
        assert_eq!(w.pasted, vec!["kept"]);
    }

    #[test]
    fn paused_ignores_keys_and_releases_the_microphone() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        c.handle(&mut w, Msg::SetPaused(true), t0);
        assert_eq!(w.warm, vec![false]);
        assert_eq!(last_shown(&w).0, "paused");
        key(&mut c, &mut w, Down, t0 + ms(100));
        assert!(!w.recording);
        c.handle(&mut w, Msg::SetPaused(false), t0 + ms(200));
        assert_eq!(w.warm, vec![false, true]);
        key(&mut c, &mut w, Down, t0 + ms(300));
        assert!(w.recording);
    }

    #[test]
    fn escape_and_stray_keys_cancel() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        key(&mut c, &mut w, Down, t0);
        key(&mut c, &mut w, Escape, t0 + ms(500));
        assert!(!w.recording);
        key(&mut c, &mut w, Down, t0 + ms(1000));
        key(&mut c, &mut w, Other, t0 + ms(1500));
        assert!(!w.recording);
        assert!(w.submitted.is_empty());
    }

    #[test]
    fn toggle_mode_flips_on_down() {
        let mut w = Fake::default();
        w.settings.mode = Mode::Toggle;
        let mut c = Core::default();
        let t0 = Instant::now();
        key(&mut c, &mut w, Down, t0);
        key(&mut c, &mut w, Up, t0 + ms(100));
        assert!(w.recording, "Up does nothing in toggle mode");
        key(&mut c, &mut w, Down, t0 + ms(200));
        assert!(w.recording, "a second tap under the minimum is ignored");
        key(&mut c, &mut w, Down, t0 + ms(2000));
        assert!(!w.recording);
        assert_eq!(w.submitted.len(), 1);
    }

    #[test]
    fn nothing_heard_pastes_nothing() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "  ", t0 + ms(1100));
        assert!(w.pasted.is_empty());
        assert!(w.history.is_empty());
        assert_eq!(last_shown(&w).0, "idle");
    }

    #[test]
    fn a_microphone_that_will_not_open_is_an_error() {
        let (mut c, mut w) = (Core::default(), Fake { mic_fails: true, ..Default::default() });
        key(&mut c, &mut w, Down, Instant::now());
        assert_eq!(last_shown(&w).0, "error");
        assert!(w.submitted.is_empty());
    }

    #[test]
    fn test_recording_answers_without_pasting() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        let (reply, answer) = oneshot::channel();
        c.handle(&mut w, Msg::TestRecording(reply), t0);
        assert!(w.recording);
        key(&mut c, &mut w, Up, t0 + ms(500)); // keys are ignored during a test
        assert!(w.recording);
        c.tick(&mut w, t0 + TEST_SECONDS);
        assert_eq!(w.submitted.len(), 1);
        assert!(w.submitted[0].1.test, "the engine is told it is a test, so it is never joined");
        done(&mut c, &mut w, 0, "testing", t0 + TEST_SECONDS + ms(100));
        assert!(w.pasted.is_empty());
        hold(&mut c, &mut w, t0 + ms(5000), ms(1000));
        assert!(!w.submitted[1].1.test);
        assert_eq!(answer.recv().ok().and_then(|r| r.ok()).map(|o| o.text), Some("testing".into()));
    }

    #[test]
    fn idle_loop_sleeps_until_a_message_and_a_press_prewarms() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        assert_eq!(c.wait(t0), None, "an idle app wakes only for a message");
        key(&mut c, &mut w, Down, t0);
        assert_eq!(w.prewarms, 1);
        assert_eq!(c.wait(t0), Some(LEVEL_EVERY));
        key(&mut c, &mut w, Up, t0 + ms(1000));
        assert_eq!(c.wait(t0 + ms(1000)), Some(PENDING_EVERY));
        done(&mut c, &mut w, 0, "words", t0 + ms(1100));
        // Pasted: wake once, when the banner expires.
        let now = Instant::now();
        assert!(c.wait(now).is_some_and(|d| d > Duration::ZERO && d <= PASTED_FOR));
        assert_eq!(c.wait(now + PASTED_FOR), Some(Duration::ZERO));
        c.tick(&mut w, now + PASTED_FOR);
        assert_eq!(last_shown(&w).0, "idle");
        assert_eq!(c.wait(now + PASTED_FOR), None);
    }

    #[test]
    fn a_short_tap_says_hold_longer_then_clears() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(200));
        assert_eq!(last_reason(&w), ("idle".into(), Some("too_short")));
        assert!(w.history.is_empty());
        c.tick(&mut w, Instant::now() + REASON_FOR);
        assert_eq!(last_reason(&w), ("idle".into(), None));
    }

    #[test]
    fn escape_and_other_keys_say_cancelled() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        key(&mut c, &mut w, Down, t0);
        key(&mut c, &mut w, Escape, t0 + ms(500));
        assert_eq!(last_reason(&w), ("idle".into(), Some("escaped")));
        key(&mut c, &mut w, Down, t0 + ms(1000));
        key(&mut c, &mut w, Other, t0 + ms(1500));
        assert_eq!(last_reason(&w), ("idle".into(), Some("cancelled")));
    }

    #[test]
    fn nothing_heard_names_silence_a_muted_mic_or_filler() {
        // Sound but no words.
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("idle".into(), Some("silence")));

        // The device sent zeros.
        let (mut c, mut w) = (Core::default(), Fake { silent: true, ..Default::default() });
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("idle".into(), Some("muted")));

        // Words, all of them filler, so cleanup left nothing.
        let (mut c, mut w) = (Core::default(), Fake::default());
        hold(&mut c, &mut w, t0, ms(1000));
        outcome(&mut c, &mut w, 0, Outcome { raw: "um uh".into(), ..Default::default() }, t0 + ms(1100));
        assert_eq!(last_reason(&w), ("idle".into(), Some("filler_only")));
        assert!(w.pasted.is_empty() && w.history.is_empty());
    }

    #[test]
    fn a_press_during_a_mic_test_says_busy() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        let (reply, _answer) = oneshot::channel();
        c.handle(&mut w, Msg::TestRecording(reply), t0);
        assert_eq!(last_shown(&w), ("recording".into(), None));
        key(&mut c, &mut w, Down, t0 + ms(500));
        let busy = Reason::Busy.view("fn").sentence();
        assert_eq!(last_shown(&w), ("recording".into(), Some(busy)));
        assert_eq!(w.submitted.len(), 0, "the press did not start a dictation");
    }

    #[test]
    fn a_press_while_paused_says_paused_then_returns_to_paused() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        c.handle(&mut w, Msg::SetPaused(true), t0);
        key(&mut c, &mut w, Down, t0 + ms(100));
        assert!(!w.recording);
        assert_eq!(last_reason(&w), ("idle".into(), Some("paused")));
        c.tick(&mut w, Instant::now() + REASON_FOR);
        assert_eq!(last_reason(&w), ("paused".into(), None));
    }

    #[test]
    fn a_blocked_paste_says_it_is_on_the_clipboard() {
        let (mut c, mut w) = (Core::default(), Fake { paste_err: Some("paste: not allowed".into()), ..Default::default() });
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "hello", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("error".into(), Some("paste_blocked")));
        assert_eq!(w.history.len(), 1, "the dictation is still in history");

        // The clipboard itself failed: nothing to point at, the error is shown as it is.
        let (mut c, mut w) = (Core::default(), Fake { paste_err: Some("clipboard: busy".into()), ..Default::default() });
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "hello", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("error".into(), None));
    }

    #[test]
    fn a_paste_without_cleanup_or_without_pasting_says_so() {
        let (mut c, mut w) = (Core::default(), Fake::default());
        let t0 = Instant::now();
        hold(&mut c, &mut w, t0, ms(1000));
        let o = Outcome { raw: "hi".into(), text: "hi".into(), fallback: Some("slow".into()), ..Default::default() };
        outcome(&mut c, &mut w, 0, o, t0 + ms(1100));
        assert_eq!(last_reason(&w), ("pasted".into(), Some("fallback")));

        let mut w = Fake::default();
        w.settings.paste = false;
        let mut c = Core::default();
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "hi", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("pasted".into(), Some("clipboard_only")));

        let (mut c, mut w) = (Core::default(), Fake::default());
        hold(&mut c, &mut w, t0, ms(1000));
        done(&mut c, &mut w, 0, "hi", t0 + ms(1100));
        assert_eq!(last_reason(&w), ("pasted".into(), None));
    }

    #[test]
    fn a_microphone_that_will_not_open_has_a_reason() {
        let (mut c, mut w) = (Core::default(), Fake { mic_fails: true, ..Default::default() });
        key(&mut c, &mut w, Down, Instant::now());
        assert_eq!(last_reason(&w), ("error".into(), Some("mic")));
    }

    #[test]
    fn reason_mapping() {
        assert_eq!(empty_reason("", 0.0), Reason::Muted);
        assert_eq!(empty_reason("", MUTED_PEAK / 2.0), Reason::Muted);
        assert_eq!(empty_reason("  ", 0.2), Reason::Silence);
        assert_eq!(empty_reason("um", 0.0), Reason::FillerOnly);
        assert_eq!(paste_error_reason("paste: denied"), Some(Reason::PasteBlocked));
        assert_eq!(paste_error_reason("wayland: paste not available"), Some(Reason::PasteBlocked));
        assert_eq!(paste_error_reason("clipboard: busy"), None);
        assert_eq!(pasted_reason(None, true), None);
        assert_eq!(pasted_reason(None, false), Some(Reason::ClipboardOnly));
        assert_eq!(pasted_reason(Some("slow"), false), Some(Reason::Fallback("slow".into())));
        // Every fallback the engine writes has its own words; unknown ones still read plainly.
        for (why, hint) in [
            ("slow", "cleanup took too long"),
            ("cleanup model warming up", "cleanup was still starting up"),
            ("cleanup model not loaded", "the cleanup model isn't loaded"),
            ("engine restarted", "the speech engine restarted"),
            ("truncated", "too long to tidy in one go"),
            ("runaway", "the tidied version didn't match what you said"),
            ("duplicated", "the tidied version didn't match what you said"),
            ("empty", "the tidied version didn't match what you said"),
            ("repeated-context", "the tidied version didn't match what you said"),
            ("error: decode failed", "cleanup ran into an error"),
            ("something new", "without cleanup"),
        ] {
            assert_eq!(Reason::Fallback(why.into()).view("fn").hint, hint, "{why}");
        }
        assert_eq!(peak(&[0.1, -0.5, 0.3]), 0.5);
    }

    /// Every reason's words, as the pill and tray show them with the fn key. A change here is a
    /// change to what users read: update the snapshot on purpose.
    #[test]
    fn reason_copy_snapshot() {
        let v = if cfg!(target_os = "macos") { "⌘V" } else { "Ctrl+V" };
        let all = [
            Reason::TooShort,
            Reason::Silence,
            Reason::Muted,
            Reason::FillerOnly,
            Reason::Cancelled,
            Reason::Escaped,
            Reason::Busy,
            Reason::Paused,
            Reason::PasteBlocked,
            Reason::ClipboardOnly,
            Reason::Fallback("slow".into()),
            Reason::Mic,
        ];
        let got: Vec<String> = all
            .iter()
            .map(|r| {
                let v = r.view("fn");
                format!("{} | {:?} | {} | {}", v.kind, v.tone, v.tag, v.sentence())
            })
            .collect();
        let want = [
            "too_short | Off | TOO SHORT | Too quick to catch · hold fn a little longer".to_string(),
            "silence | Off | NOTHING HEARD | Didn't hear any words · try again a little closer to the mic".into(),
            "muted | Hot | MIC SILENT | The microphone sent only silence · check it isn't muted".into(),
            "filler_only | Off | NOTHING HEARD | Nothing to paste · only filler words were heard".into(),
            "cancelled | Off | CANCELLED | Cancelled · another key was pressed while holding fn".into(),
            "escaped | Off | CANCELLED | Cancelled · Escape stops without pasting".into(),
            "busy | Off | BUSY | Testing the microphone · use fn again when the test ends".into(),
            "paused | Off | PAUSED | Dictation is paused · resume it from the menu bar".into(),
            format!("paste_blocked | Hot | COPIED | Couldn't paste here · it's on the clipboard, press {v}"),
            format!("clipboard_only | Ok | COPIED | Copied · press {v} to paste"),
            "fallback | Ok | AS HEARD | Pasted as heard · cleanup took too long".into(),
            "mic | Hot | NO MIC | Microphone unavailable · check it's connected and Dixi may use it".into(),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn the_payload_carries_the_reason_in_words() {
        let s = DictationState::Idle { reason: Some(Reason::TooShort) };
        let json = serde_json::to_value(StatePayload::new(&s, "Right Ctrl")).unwrap_or_default();
        assert_eq!(
            json,
            json!({"state": "idle", "reason": {"kind": "too_short", "text": "Too quick to catch",
                "hint": "hold Right Ctrl a little longer", "tag": "TOO SHORT", "tone": "off"}})
        );
        // An error without a reason keeps its message in `detail`, as before.
        let e = DictationState::Error { msg: "the speech engine stopped answering".into(), reason: None };
        let json = serde_json::to_value(StatePayload::new(&e, "fn")).unwrap_or_default();
        assert_eq!(json, json!({"state": "error", "detail": "the speech engine stopped answering"}));
    }
}
