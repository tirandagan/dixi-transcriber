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
const LEVEL_EVERY: Duration = Duration::from_millis(50);
const TEST_SECONDS: Duration = Duration::from_secs(4);
/// How often the loop looks at deadlines while dictations are in flight.
const PENDING_EVERY: Duration = Duration::from_millis(50);
/// Extra time on top of the engine's own cleanup deadline before the loop pastes the raw text
/// itself (the engine normally gives up first and answers with fallback "slow").
const CLEAN_GRACE: Duration = Duration::from_millis(1000);
/// An engine busy this long on one dictation is hung: restart it.
const HANG_AFTER: Duration = Duration::from_secs(20);
/// Our own paste (Cmd/Ctrl+V) comes back through the key tap as `Other`; keys seen this long
/// after the paste returned still count as ours and do not cancel a recording in progress.
const OWN_KEYS_SLACK: Duration = Duration::from_millis(250);

pub const LOADING_DETAIL: &str = "Loading models… your words are saved";

#[derive(Clone, Debug, PartialEq)]
pub enum DictationState {
    Idle,
    Recording { since: Instant },
    Transcribing,
    Pasted { text: String },
    Error(String),
    Paused,
}

impl DictationState {
    pub fn name(&self) -> &'static str {
        match self {
            DictationState::Idle => "idle",
            DictationState::Recording { .. } => "recording",
            DictationState::Transcribing => "transcribing",
            DictationState::Pasted { .. } => "pasted",
            DictationState::Error(_) => "error",
            DictationState::Paused => "paused",
        }
    }
}

/// Payload of the `dictation-state` event.
#[derive(Serialize, Clone)]
pub struct StatePayload {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl From<&DictationState> for StatePayload {
    fn from(s: &DictationState) -> Self {
        let (text, detail) = match s {
            DictationState::Pasted { text } => (Some(text.clone()), None),
            DictationState::Error(msg) => (None, Some(msg.clone())),
            _ => (None, None),
        };
        StatePayload { state: s.name(), text, detail }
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
    let mut payload = StatePayload::from(&new);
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
                    self.cancel(w);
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
        if self.queue.iter().any(|p| p.done.is_none()) && w.engine_busy_for().is_some_and(|d| d >= HANG_AFTER) {
            self.recover(w, now, "the speech engine stopped answering");
        }
        self.drain(w);
        if self.banner.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.banner = None;
        }
        self.render(w);
    }

    fn key(&mut self, w: &mut impl World, ev: KeyEvent, at: Instant) {
        if self.rec.as_ref().is_some_and(|r| r.test.is_some()) {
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
            (KeyEvent::Escape, _) => self.cancel(w),
            (KeyEvent::Up, Mode::Hold) if held < MIN_HOLD => self.cancel(w),
            (KeyEvent::Up, Mode::Hold) => self.finish(w),
            (KeyEvent::Other, Mode::Hold) => {
                if self.own_keys.is_some_and(|(from, to)| at >= from && at <= to) {
                    log::info!("key: Other from our own paste, ignored");
                } else {
                    self.cancel(w);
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
                self.rec = Some(Rec { since: at, test: None });
                true
            }
            Err(e) => {
                self.fail(w, format!("Microphone: {e}"));
                false
            }
        }
    }

    fn cancel(&mut self, w: &mut impl World) {
        let Some(rec) = self.rec.take() else { return };
        let _ = w.mic_stop();
        w.restore();
        if let Some((_, reply)) = rec.test {
            let _ = reply.send(Err("cancelled".into()));
        }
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
                Ok(o) => self.banner = Some((DictationState::Pasted { text: o.text }, Instant::now() + PASTED_FOR)),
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
            log::info!("deliver: #{} nothing to paste", p.seq);
            return;
        }
        let from = Instant::now();
        let pasted = w.paste(&outcome.text, p.paste, outcome.continues);
        self.own_keys = Some((from, Instant::now() + OWN_KEYS_SLACK));
        w.record(entry_from_outcome(&outcome, p.cleanup));
        match pasted {
            Ok(()) => {
                log::info!("deliver: #{} pasted{}", p.seq, outcome.fallback.as_deref().map(|f| format!(" (fallback: {f})")).unwrap_or_default());
                self.banner = Some((DictationState::Pasted { text: outcome.text }, Instant::now() + PASTED_FOR));
            }
            Err(e) => self.fail(w, format!("Paste failed: {e} (text is on the clipboard)")),
        }
    }

    fn fail(&mut self, w: &mut impl World, msg: String) {
        log::error!("{msg}");
        if w.settings().cues {
            w.sound(Sound::Error);
        }
        self.banner = Some((DictationState::Error(msg), Instant::now() + ERROR_FOR));
    }

    /// What the pill, tray and board should show now; pushed only when it changed.
    fn render(&mut self, w: &mut impl World) {
        let waiting = self.queue.len();
        let (state, detail) = if let Some(r) = &self.rec {
            let detail = (waiting > 0).then(|| format!("Listening · {waiting} in progress"));
            (DictationState::Recording { since: r.since }, detail)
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
            (DictationState::Idle, None)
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
        sounds: Vec<Sound>,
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
            Job { pcm16k: vec![self.next_pcm], raw_only: false, seconds: 1.0 }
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
            Ok(())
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
        w.busy = Some(HANG_AFTER);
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
        key(&mut c, &mut w, Down, t0 + ms(100));
        assert!(!w.recording);
        assert_eq!(last_shown(&w).0, "paused");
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
        done(&mut c, &mut w, 0, "testing", t0 + TEST_SECONDS + ms(100));
        assert!(w.pasted.is_empty());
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
}
