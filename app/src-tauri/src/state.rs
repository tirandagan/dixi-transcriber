//! The dictation state machine. One thread owns the Recorder and Cues and turns hotkey events into
//! recordings, engine jobs, pastes and history lines. Everything the UI and tray need to read lives
//! in `Shared`, which Tauri manages.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio::Recorder;
use crate::cues::Cues;
use crate::quiet::Quiet;
use crate::engine::{EngineHandle, EngineMsg, Outcome};
use crate::hotkey::{HotkeyHandle, KeyEvent};
use crate::models::ModelStatus;
use crate::settings::{Mode, Settings};
use crate::store::{HistoryEntry, Store};

const MIN_HOLD: Duration = Duration::from_millis(350);
const PASTED_FOR: Duration = Duration::from_millis(1200);
const ERROR_FOR: Duration = Duration::from_secs(2);
const LEVEL_EVERY: Duration = Duration::from_millis(50);
const TEST_SECONDS: Duration = Duration::from_secs(4);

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
    /// A hotkey event and when the tap saw it. The loop blocks while a dictation is transcribed,
    /// so a press queued behind it is judged by its own time, not by when it is read.
    Key(KeyEvent, Instant),
    SetPaused(bool),
    /// Record 4 s, transcribe, do not paste.
    TestRecording(oneshot::Sender<Result<Outcome, String>>),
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
}

pub type SharedState = Arc<Shared>;

/// Sets the state, emits `dictation-state`, and refreshes tray and pill.
pub fn set_state(app: &AppHandle, new: DictationState) {
    let shared = app.state::<SharedState>();
    *shared.state.lock().unwrap() = new.clone();
    let _ = app.emit("dictation-state", StatePayload::from(&new));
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
        ..Default::default()
    }
}

/// Spawns the state loop thread. `rx` carries hotkey events (forwarded as `Msg::Key`) and commands.
pub fn spawn_loop(app: AppHandle, rx: Receiver<Msg>) {
    std::thread::Builder::new()
        .name("dictation-state".into())
        .spawn(move || Loop::new(app, rx).run())
        .expect("spawn state loop");
}

struct Loop {
    app: AppHandle,
    rx: Receiver<Msg>,
    recorder: Recorder,
    cues: Cues,
    quiet: Quiet,
    /// When the current Pasted/Error state should fall back to Idle.
    expires: Option<Instant>,
    /// A test recording in progress: stop at the deadline and answer here.
    test: Option<(Instant, oneshot::Sender<Result<Outcome, String>>)>,
}

impl Loop {
    fn new(app: AppHandle, rx: Receiver<Msg>) -> Self {
        Loop { app, rx, recorder: Recorder::new(), cues: Cues::new(), quiet: Quiet::default(), expires: None, test: None }
    }

    fn shared(&self) -> SharedState {
        self.app.state::<SharedState>().inner().clone()
    }

    fn set(&mut self, s: DictationState) {
        log::info!("state: {}", s.name());
        self.expires = match &s {
            DictationState::Pasted { .. } => Some(Instant::now() + PASTED_FOR),
            DictationState::Error(_) => Some(Instant::now() + ERROR_FOR),
            _ => None,
        };
        set_state(&self.app, s);
    }

    fn run(mut self) {
        loop {
            let recording = matches!(self.shared().state(), DictationState::Recording { .. });
            // Wake only for the level meter while recording or a pending Pasted/Error expiry; an
            // idle app sleeps until the next message.
            let received = match next_wake(recording, self.expires, Instant::now()) {
                Some(wait) => self.rx.recv_timeout(wait),
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tick();
        }
    }

    fn tick(&mut self) {
        let state = self.shared().state();
        if let DictationState::Recording { .. } = state {
            let _ = self.app.emit("audio-level", json!({ "rms": self.recorder.level() }));
            if self.test.as_ref().is_some_and(|(deadline, _)| Instant::now() >= *deadline) {
                self.finish_test();
            }
        }
        if self.expires.is_some_and(|t| Instant::now() >= t) {
            self.set(DictationState::Idle);
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Key(ev, at) => self.key(ev, at),
            Msg::SetPaused(true) => {
                if let DictationState::Recording { .. } = self.shared().state() {
                    self.cancel();
                }
                self.set(DictationState::Paused);
            }
            Msg::SetPaused(false) => {
                if self.shared().state() == DictationState::Paused {
                    self.set(DictationState::Idle);
                }
            }
            Msg::TestRecording(reply) => {
                if let DictationState::Recording { .. } | DictationState::Transcribing = self.shared().state() {
                    let _ = reply.send(Err("busy: a dictation is in progress".into()));
                    return;
                }
                if self.start(Instant::now()) {
                    self.test = Some((Instant::now() + TEST_SECONDS, reply));
                } else {
                    let _ = reply.send(Err("could not open the microphone".into()));
                }
            }
        }
    }

    fn key(&mut self, ev: KeyEvent, at: Instant) {
        if self.test.is_some() {
            return;
        }
        let state = self.shared().state();
        let mode = self.shared().settings().mode;
        log::info!("key: {ev:?} in {} ({} ms old)", state.name(), at.elapsed().as_millis());
        match (&state, ev) {
            (DictationState::Paused | DictationState::Transcribing, _) => {}
            (DictationState::Recording { .. }, KeyEvent::Escape) => self.cancel(),
            (DictationState::Recording { since }, KeyEvent::Up) if mode == Mode::Hold => {
                if at.saturating_duration_since(*since) < MIN_HOLD {
                    self.cancel();
                } else {
                    self.finish();
                }
            }
            (DictationState::Recording { .. }, KeyEvent::Other) if mode == Mode::Hold => self.cancel(),
            (DictationState::Recording { since }, KeyEvent::Down) if mode == Mode::Toggle => {
                if at.saturating_duration_since(*since) >= MIN_HOLD {
                    self.finish();
                }
            }
            (DictationState::Recording { .. }, _) => {}
            (_, KeyEvent::Down) => {
                self.start(at);
            }
            _ => {}
        }
    }

    fn start(&mut self, at: Instant) -> bool {
        let settings = self.shared().settings();
        // Light mode: reload the cleanup model while the user speaks (a no-op when it is loaded).
        self.shared().engine.send(EngineMsg::Prewarm);
        match self.recorder.start() {
            Ok(()) => {
                if settings.cues {
                    self.cues.start();
                }
                if settings.quiet_others {
                    self.quiet.hush();
                }
                self.set(DictationState::Recording { since: at });
                true
            }
            Err(e) => {
                self.fail(format!("Microphone: {e}"));
                false
            }
        }
    }

    fn cancel(&mut self) {
        let _ = self.recorder.stop();
        self.quiet.restore();
        if let Some((_, reply)) = self.test.take() {
            let _ = reply.send(Err("cancelled".into()));
        }
        self.set(DictationState::Idle);
    }

    fn fail(&mut self, msg: String) {
        log::error!("{msg}");
        if self.shared().settings().cues {
            self.cues.error();
        }
        self.set(DictationState::Error(msg));
    }

    fn transcribe(&mut self, raw_only: bool) -> Result<Outcome, String> {
        let mut job = self.recorder.stop();
        job.raw_only = raw_only;
        self.set(DictationState::Transcribing);
        let (reply, answer) = oneshot::channel();
        self.shared().engine.send(EngineMsg::Transcribe { job, reply });
        answer.recv().map_err(|_| "engine stopped".to_string())?
    }

    fn finish(&mut self) {
        let settings = self.shared().settings();
        self.quiet.restore();
        if settings.cues {
            self.cues.stop();
        }
        let outcome = match self.transcribe(!settings.cleanup) {
            Ok(o) => o,
            Err(e) => return self.fail(e),
        };
        if outcome.text.trim().is_empty() {
            return self.set(DictationState::Idle);
        }
        let pasted = crate::paste::paste_text(&outcome.text, settings.paste);
        record_history(&self.app, entry_from_outcome(&outcome, settings.cleanup));
        match pasted {
            Ok(()) => self.set(DictationState::Pasted { text: outcome.text }),
            Err(e) => self.fail(format!("Paste failed: {e} (text is on the clipboard)")),
        }
    }

    fn finish_test(&mut self) {
        let Some((_, reply)) = self.test.take() else { return };
        let cleanup = self.shared().settings().cleanup;
        let result = self.transcribe(!cleanup);
        let _ = reply.send(result.clone());
        match result {
            Ok(o) => self.set(DictationState::Pasted { text: o.text }),
            Err(e) => self.fail(e),
        }
    }
}

/// How long the state loop may sleep: the level-meter period while recording, until a
/// Pasted/Error state expires, or (None) until the next message.
fn next_wake(recording: bool, expires: Option<Instant>, now: Instant) -> Option<Duration> {
    if recording {
        return Some(LEVEL_EVERY);
    }
    expires.map(|t| t.saturating_duration_since(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_loop_sleeps_until_a_message() {
        let now = Instant::now();
        assert_eq!(next_wake(true, None, now), Some(LEVEL_EVERY));
        assert_eq!(next_wake(false, Some(now + PASTED_FOR), now), Some(PASTED_FOR));
        assert_eq!(next_wake(false, Some(now), now + ERROR_FOR), Some(Duration::ZERO));
        assert_eq!(next_wake(false, None, now), None);
    }
}
