//! The `#[tauri::command]` layer: the IPC contract with the UI (names and shapes per
//! ARCHITECTURE.md). Every command returns `Result<T, String>`.

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::cleanup::EvalCase;
use crate::engine::{BackendReport, Change, EngineMsg, LearnResult, Outcome, RuleEdit};
use crate::models::{ModelKind, ModelStatus};
use crate::permissions::Permissions;
use crate::settings::{Hotkey, Mode, Settings};
use crate::state::{Msg, SharedState};
use crate::store::HistoryEntry;

#[derive(Serialize, Clone)]
pub struct Status {
    pub state: String,
    pub asr: ModelStatus,
    pub llm: ModelStatus,
    pub permissions: Permissions,
    pub hotkey: Hotkey,
    pub mode: Mode,
    pub version: String,
    /// What the models run on and why a GPU build is on the processor (`detail`); null until a
    /// model has loaded.
    pub backend: Option<BackendReport>,
    /// A CUDA or Vulkan build: Settings shows the GPU switch.
    pub gpu_build: bool,
}

pub fn status(app: &AppHandle) -> Status {
    let shared = app.state::<SharedState>();
    let settings = shared.settings();
    let (asr, llm) = shared.models.lock().unwrap().clone();
    Status {
        state: shared.state().name().to_string(),
        asr,
        llm,
        permissions: crate::permissions::check(),
        hotkey: settings.hotkey,
        mode: settings.mode,
        version: app.package_info().version.to_string(),
        backend: shared.engine.backend(),
        gpu_build: crate::engine::gpu_build(),
    }
}

/// Emits `status-changed` and rebuilds the tray menu.
pub fn emit_status(app: &AppHandle) {
    let _ = app.emit("status-changed", json!({ "status": status(app) }));
    crate::tray::refresh(app);
}

/// Shows the main window at a route ("/", "/words", "/?select=<id>&teach=1", ...).
pub fn show_main(app: &AppHandle, route: &str) {
    let Some(win) = app.get_webview_window("main") else { return };
    let route = if route.starts_with('/') { route.to_string() } else { format!("/{route}") };
    // Navigate relative to the window's own origin (dev server or the bundled assets).
    match win.url().and_then(|u| u.join(&route).map_err(|e| tauri::Error::Anyhow(e.into()))) {
        Ok(url) => {
            let _ = win.navigate(url);
        }
        Err(e) => log::error!("open main {route}: {e}"),
    }
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.set_focus();
}

/// The About panel: a small borderless window of its own (no title bar, no traffic lights; the
/// page draws its own close button), opened from the tray and from the "?" in the main window.
pub fn show_about(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("about") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, "about", tauri::WebviewUrl::App("/about".into()))
        .title("About Dixi")
        .inner_size(700.0, 780.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        // The page draws its own rounded frame and shadow; the system shadow would outline the
        // rectangular window around it.
        .shadow(false)
        .center()
        .build();
    match built {
        Ok(win) => {
            let _ = win.set_focus();
        }
        Err(e) => log::error!("about window: {e}"),
    }
}

#[tauri::command]
pub fn open_about(app: AppHandle) -> Result<(), String> {
    show_about(&app);
    Ok(())
}

/// Saves new settings and applies whatever changed (hotkey, engine language/style, autostart).
pub fn apply_settings(app: &AppHandle, new: Settings) -> Result<Settings, String> {
    let shared = app.state::<SharedState>();
    let old = shared.settings();
    crate::settings::save(&shared.data_dir, &new)?;
    crate::paste::set_paragraph_key(new.paragraph_key);
    *shared.settings.lock().unwrap() = new.clone();
    if old.hotkey != new.hotkey {
        if let Some(h) = shared.hotkey.lock().unwrap().as_ref() {
            h.set_key(new.hotkey.clone());
        }
    }
    let engine_side = |s: &Settings| (s.language.clone(), s.transcript_style, s.cleanup, s.memory, s.gpu, s.paste, s.join_seconds);
    if engine_side(&old) != engine_side(&new) {
        shared.engine.send(EngineMsg::SetSettings(new.clone()));
    }
    if old.autostart != new.autostart || old.onboarded != new.onboarded {
        apply_autostart(app, new.onboarded && new.autostart);
    }
    if !new.pill {
        if let Some(w) = app.get_webview_window(crate::pill::LABEL) {
            let _ = w.hide();
        }
    }
    emit_status(app);
    Ok(new)
}

fn apply_autostart(app: &AppHandle, on: bool) {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let result = if on { launcher.enable() } else { launcher.disable() };
    if let Err(e) = result {
        log::warn!("autostart {}: {e}", if on { "enable" } else { "disable" });
    }
}

/// Edits settings in place (used by the tray).
pub fn update_settings(app: &AppHandle, f: impl FnOnce(&mut Settings)) {
    let mut s = app.state::<SharedState>().settings();
    f(&mut s);
    if let Err(e) = apply_settings(app, s) {
        log::error!("settings: {e}");
    }
}

/// Starts the model download on a background thread; emits `model-progress {kind, bytes, total}`.
pub fn start_download(app: AppHandle) {
    std::thread::spawn(move || {
        let shared = app.state::<SharedState>().inner().clone();
        let (tx, rx) = std::sync::mpsc::channel::<(ModelKind, u64, u64)>();
        let data_dir = shared.data_dir.clone();
        let worker = std::thread::spawn(move || crate::models::download_models(data_dir, tx));
        let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let mut last_pct = (u64::MAX, u64::MAX);
        for (kind, bytes, total) in rx {
            let _ = app.emit("model-progress", json!({ "kind": kind, "bytes": bytes, "total": total }));
            let status = ModelStatus::Downloading { bytes, total };
            {
                let mut models = shared.models.lock().unwrap();
                match kind {
                    ModelKind::Asr => models.0 = status,
                    ModelKind::Llm => models.1 = status,
                }
            }
            // The tray shows whole percents; rebuild it at most 4 times a second.
            let pct = if total > 0 { bytes * 100 / total } else { 0 };
            let key = (kind as u64, pct);
            if key != last_pct && last_emit.elapsed().as_millis() >= 250 {
                last_pct = key;
                last_emit = std::time::Instant::now();
                crate::tray::refresh(&app);
            }
        }
        let result = worker.join().unwrap_or_else(|_| Err("download thread panicked".into()));
        if let Err(e) = &result {
            log::error!("model download: {e}");
        }
        // A failed download names its error on each model still missing, so Settings, onboarding
        // and the tray say why instead of offering the same button again in silence.
        *shared.models.lock().unwrap() = after_download(crate::models::model_status(&shared.data_dir), result.as_ref().err());
        // Have the engine pick up the new files.
        let (reply, answer) = oneshot::channel();
        shared.engine.send(EngineMsg::Reload { reply });
        let _ = answer.recv();
        emit_status(&app);
    });
}

/// The model statuses after a download: a model still missing after a failed one is `Failed`
/// with the download's error.
fn after_download(found: (ModelStatus, ModelStatus), err: Option<&String>) -> (ModelStatus, ModelStatus) {
    let mark = |s: ModelStatus| match (s, err) {
        (ModelStatus::Missing, Some(e)) => ModelStatus::Failed(format!("download stopped: {e}")),
        (s, _) => s,
    };
    (mark(found.0), mark(found.1))
}

async fn engine_call<T>(shared: &SharedState, make: impl FnOnce(oneshot::Sender<Result<T, String>>) -> EngineMsg) -> Result<T, String> {
    let (reply, answer) = oneshot::channel();
    shared.engine.send(make(reply));
    answer.await.map_err(|_| "engine stopped".to_string())?
}

#[tauri::command]
pub fn get_status(app: AppHandle) -> Result<Status, String> {
    Ok(status(&app))
}

/// The About screen's memory readout: this process's footprint (Activity Monitor's Memory column)
/// and the installed RAM, in bytes; null where the OS does not say.
#[derive(Serialize, Clone)]
pub struct Footprint {
    pub bytes: Option<u64>,
    pub ram: Option<u64>,
}

#[tauri::command]
pub fn get_footprint() -> Result<Footprint, String> {
    Ok(Footprint { bytes: crate::models::process_footprint(), ram: crate::models::total_ram() })
}

#[tauri::command]
pub fn get_settings(shared: State<'_, SharedState>) -> Result<Settings, String> {
    Ok(shared.settings())
}

#[tauri::command]
pub fn set_settings(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    apply_settings(&app, settings)
}

fn matches_filter(e: &HistoryEntry, filter: &str) -> bool {
    match filter {
        "" => true,
        "today" => {
            let today = crate::store::now_rfc3339();
            e.ts.get(..10) == today.get(..10)
        }
        "fallback" | "raw" => e.fallback.is_some() || e.mode == "raw",
        "taught" | "learn" => e.mode == "learn",
        q => {
            let q = q.to_lowercase();
            e.text.to_lowercase().contains(&q) || e.raw.to_lowercase().contains(&q)
        }
    }
}

/// `filter`: "today", "fallback", "taught", or free text matched against heard/pasted text.
#[tauri::command]
pub fn list_history(shared: State<'_, SharedState>, limit: usize, offset: usize, filter: Option<String>) -> Result<Vec<HistoryEntry>, String> {
    match filter.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        None => shared.store.list_history(limit, offset),
        Some(f) => {
            let all = shared.store.list_history(usize::MAX, 0)?;
            Ok(all.into_iter().filter(|e| matches_filter(e, f)).skip(offset).take(limit).collect())
        }
    }
}

/// Deletes chosen dictations. If the one the tray calls "last" is among them, the tray forgets it.
#[tauri::command]
pub fn delete_history(app: AppHandle, shared: State<'_, SharedState>, ids: Vec<String>) -> Result<usize, String> {
    let n = shared.store.delete_history(&ids)?;
    forget_last_if(&shared, |e| ids.contains(&e.id));
    let _ = app.emit("history-removed", json!({ "ids": ids, "cleared": false }));
    crate::tray::refresh(&app);
    Ok(n)
}

#[tauri::command]
pub fn clear_history(app: AppHandle, shared: State<'_, SharedState>) -> Result<usize, String> {
    let n = shared.store.clear_history()?;
    forget_last_if(&shared, |_| true);
    let _ = app.emit("history-removed", json!({ "ids": [], "cleared": true }));
    crate::tray::refresh(&app);
    Ok(n)
}

fn forget_last_if(shared: &SharedState, gone: impl Fn(&HistoryEntry) -> bool) {
    let mut last = shared.last.lock().unwrap();
    if last.as_ref().is_some_and(|e| gone(e)) {
        *last = None;
    }
}

#[tauri::command]
pub fn acknowledge(shared: State<'_, SharedState>, id: String) -> Result<(), String> {
    shared.store.acknowledge(&id)
}

fn find_entry(shared: &SharedState, id: &str) -> Result<HistoryEntry, String> {
    if let Some(e) = shared.last.lock().unwrap().clone().filter(|e| e.id == id) {
        return Ok(e);
    }
    shared
        .store
        .list_history(usize::MAX, 0)?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("no history entry {id}"))
}

#[tauri::command]
pub fn copy_text(shared: State<'_, SharedState>, id: String) -> Result<(), String> {
    let e = find_entry(&shared, &id)?;
    let text = if e.mode == "learn" { e.corrected.unwrap_or(e.text) } else { e.text };
    crate::paste::paste_text(&text, false)
}

#[tauri::command]
pub fn paste_again(shared: State<'_, SharedState>) -> Result<(), String> {
    let last = shared.last.lock().unwrap().clone().ok_or("nothing dictated yet")?;
    crate::paste::paste_text(&last.text, true)
}

/// What "Paste as spoken" pastes for an entry: the transcript as heard with only the correction
/// pairs applied (names stay fixed), no cleanup. None when that is what was pasted already.
pub fn spoken_text(e: &HistoryEntry, corrections: &[(String, String)]) -> Option<String> {
    if e.mode == "learn" || (e.mode == "raw" && e.fallback.as_deref() == Some("user")) {
        return None;
    }
    let spoken = crate::cleanup::apply_corrections(e.raw.trim(), corrections);
    (!spoken.is_empty() && spoken != e.text.trim()).then_some(spoken)
}

/// Pastes the last dictation as spoken (see `spoken_text`), rewrites its history line
/// (`mode: "raw"`, `fallback: "user"`), and has the pill say so. Used by the tray and the Board.
pub fn paste_spoken(app: &AppHandle) -> Result<String, String> {
    let shared = app.state::<SharedState>().inner().clone();
    let last = shared.last.lock().unwrap().clone().ok_or("nothing dictated yet")?;
    let corrections = shared.store.get_corrections()?;
    let spoken = spoken_text(&last, &corrections).ok_or("the last dictation was already pasted as spoken")?;
    crate::paste::paste_text(&spoken, shared.settings().paste)?;
    let dictionary = shared.store.get_dictionary()?;
    // Only pair edits remain; nothing here came from the sound-alike pass or the model.
    let changes = crate::engine::diff_changes(&last.raw, &spoken, &corrections, &dictionary, &|_| true);
    match shared.store.mark_spoken(&last.id, &spoken, &changes) {
        Ok(entry) => {
            *shared.last.lock().unwrap() = Some(entry.clone());
            let _ = app.emit("history-updated", json!({ "entry": entry }));
        }
        Err(e) => log::warn!("paste as spoken: history not updated: {e}"),
    }
    let _ = app.emit("pill-note", json!({ "text": "Pasted as spoken", "tag": "NO CLEANUP" }));
    crate::pill::flash(app);
    crate::tray::refresh(app);
    Ok(spoken)
}

#[tauri::command]
pub fn paste_as_spoken(app: AppHandle) -> Result<String, String> {
    paste_spoken(&app)
}

/// Runs one `RuleEdit` on the engine (file write, prompt rebuild, learn line) and tells the UI.
async fn edit_rules(app: &AppHandle, edit: RuleEdit) -> Result<HistoryEntry, String> {
    let shared = app.state::<SharedState>().inner().clone();
    let entry = engine_call(&shared, move |reply| EngineMsg::Unlearn { edit, reply }).await?;
    let _ = app.emit("history-added", json!({ "entry": entry }));
    let result = LearnResult { corrections: entry.corrections.clone().unwrap_or_default(), terms: Vec::new() };
    let _ = app.emit("learned", json!({ "result": result }));
    Ok(entry)
}

/// "That edit was wrong": removes the correction pair behind `change`, or for an edit no pair
/// made, keeps the words as spoken next time. Returns the learn entry (`removed` or `kept`).
#[tauri::command]
pub async fn reject_change(app: AppHandle, change: Change) -> Result<HistoryEntry, String> {
    edit_rules(&app, RuleEdit::Reject(change)).await
}

#[tauri::command]
pub async fn remove_correction(app: AppHandle, wrong: String, right: String) -> Result<HistoryEntry, String> {
    edit_rules(&app, RuleEdit::RemovePair { wrong, right }).await
}

#[tauri::command]
pub async fn restore_correction(app: AppHandle, wrong: String, right: String) -> Result<HistoryEntry, String> {
    edit_rules(&app, RuleEdit::RestorePair { wrong, right }).await
}

/// Edits rejected from the Board, as [heard, written] (either may be empty).
#[tauri::command]
pub fn get_kept(shared: State<'_, SharedState>) -> Result<Vec<[String; 2]>, String> {
    Ok(shared.store.get_kept()?.into_iter().map(|(a, b)| [a, b]).collect())
}

#[tauri::command]
pub async fn forget_kept(app: AppHandle, from: String, to: String) -> Result<HistoryEntry, String> {
    edit_rules(&app, RuleEdit::ForgetKept { from, to }).await
}

#[tauri::command]
pub async fn teach(app: AppHandle, pasted: String, corrected: String) -> Result<LearnResult, String> {
    let shared = app.state::<SharedState>().inner().clone();
    let result = engine_call(&shared, move |reply| EngineMsg::Learn { pasted, corrected, reply }).await?;
    // The engine appends the learn line to history.jsonl; announce it to the Board.
    if let Some(entry) = shared.store.list_history(1, 0)?.into_iter().next().filter(|e| e.mode == "learn") {
        let _ = app.emit("history-added", json!({ "entry": entry }));
    }
    let _ = app.emit("learned", json!({ "result": result }));
    Ok(result)
}

#[tauri::command]
pub async fn reload_rules(shared: State<'_, SharedState>) -> Result<(), String> {
    let shared = shared.inner().clone();
    engine_call(&shared, |reply| EngineMsg::Reload { reply }).await
}

#[tauri::command]
pub fn get_dictionary(shared: State<'_, SharedState>) -> Result<Vec<String>, String> {
    shared.store.get_dictionary()
}

#[tauri::command]
pub async fn set_dictionary(shared: State<'_, SharedState>, terms: Vec<String>) -> Result<(), String> {
    let shared = shared.inner().clone();
    shared.store.set_dictionary(&terms)?;
    engine_call(&shared, |reply| EngineMsg::Reload { reply }).await
}

#[tauri::command]
pub fn get_corrections(shared: State<'_, SharedState>) -> Result<Vec<[String; 2]>, String> {
    Ok(shared.store.get_corrections()?.into_iter().map(|(a, b)| [a, b]).collect())
}

#[tauri::command]
pub async fn set_corrections(shared: State<'_, SharedState>, pairs: Vec<[String; 2]>) -> Result<(), String> {
    let shared = shared.inner().clone();
    let pairs: Vec<(String, String)> = pairs.into_iter().map(|[a, b]| (a, b)).collect();
    shared.store.set_corrections(&pairs)?;
    engine_call(&shared, |reply| EngineMsg::Reload { reply }).await
}

#[tauri::command]
pub fn get_prompt(shared: State<'_, SharedState>) -> Result<String, String> {
    shared.store.get_prompt()
}

#[tauri::command]
pub async fn set_prompt(shared: State<'_, SharedState>, markdown: String) -> Result<(), String> {
    let shared = shared.inner().clone();
    shared.store.set_prompt(&markdown)?;
    engine_call(&shared, |reply| EngineMsg::Reload { reply }).await
}

#[tauri::command]
pub async fn run_eval(app: AppHandle) -> Result<Vec<EvalCase>, String> {
    let shared = app.state::<SharedState>().inner().clone();
    let (progress, cases) = std::sync::mpsc::channel::<EvalCase>();
    let emitter = app.clone();
    std::thread::spawn(move || {
        for case in cases {
            let _ = emitter.emit("eval-progress", json!({ "case": case }));
        }
    });
    engine_call(&shared, move |reply| EngineMsg::Eval { reply, progress }).await
}

#[tauri::command]
pub fn download_models(app: AppHandle) -> Result<(), String> {
    start_download(app);
    Ok(())
}

#[tauri::command]
pub fn check_permissions(app: AppHandle) -> Result<Permissions, String> {
    let p = crate::permissions::check();
    crate::tray::refresh(&app);
    Ok(p)
}

#[tauri::command]
pub fn open_permission_settings(which: String) -> Result<(), String> {
    // Ask the OS first (that is what makes the app appear in the privacy pane), then open the pane.
    match which.as_str() {
        "accessibility" => crate::permissions::request_accessibility_prompt(),
        "input_monitoring" => crate::permissions::request_input_monitoring(),
        "microphone" => {
            crate::permissions::request_microphone();
            // The system prompt is the whole interaction the first time; only open the pane when
            // the user was already asked and said no.
            if crate::permissions::check().microphone != crate::permissions::PermState::Denied {
                return Ok(());
            }
        }
        _ => {}
    }
    crate::permissions::open_settings(&which);
    Ok(())
}

/// Waits (up to 60 s) for the next key or chord the user performs, makes it the hotkey, saves,
/// and returns it. The returned `Hotkey` carries its display `label`.
#[tauri::command]
pub async fn capture_hotkey(app: AppHandle) -> Result<Hotkey, String> {
    let shared = app.state::<SharedState>().inner().clone();
    let (tx, rx) = std::sync::mpsc::channel::<Hotkey>();
    let handle = shared.hotkey.lock().unwrap().clone().ok_or("hotkey listener not running")?;
    handle.capture_next(tx);
    let got = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(60)))
        .await
        .map_err(|e| e.to_string())?;
    let hotkey = match got {
        Ok(h) => h,
        Err(_) => {
            handle.cancel_capture();
            return Err("no key pressed".to_string());
        }
    };
    let mut s = shared.settings();
    s.hotkey = hotkey.clone();
    apply_settings(&app, s)?;
    Ok(hotkey)
}

#[tauri::command]
pub async fn test_recording(shared: State<'_, SharedState>) -> Result<Outcome, String> {
    let (reply, answer) = oneshot::channel();
    shared.tx.send(Msg::TestRecording(reply)).map_err(|_| "state loop stopped".to_string())?;
    answer.await.map_err(|_| "state loop stopped".to_string())?
}

#[tauri::command]
pub fn set_paused(shared: State<'_, SharedState>, paused: bool) -> Result<(), String> {
    shared.tx.send(Msg::SetPaused(paused)).map_err(|_| "state loop stopped".to_string())
}

#[tauri::command]
pub fn open_main(app: AppHandle, route: String) -> Result<(), String> {
    show_main(&app, &route);
    Ok(())
}

#[tauri::command]
pub fn quit(app: AppHandle) -> Result<(), String> {
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(raw: &str, text: &str, mode: &str, fallback: Option<&str>) -> HistoryEntry {
        HistoryEntry { raw: raw.into(), text: text.into(), mode: mode.into(), fallback: fallback.map(str::to_string), ..Default::default() }
    }

    #[test]
    fn a_failed_download_names_its_error_on_the_missing_models() {
        use ModelStatus::*;
        let err = "connection reset".to_string();
        assert_eq!(
            after_download((Present, Missing), Some(&err)),
            (Present, Failed("download stopped: connection reset".into()))
        );
        assert_eq!(after_download((Present, Missing), None), (Present, Missing));
        assert_eq!(after_download((Present, Present), Some(&err)), (Present, Present));
    }

    #[test]
    fn spoken_text_is_the_raw_transcript_with_pairs_only() {
        let pairs = vec![("Tyrone the Gun".to_string(), "Tiran Dagan".to_string())];
        // history #85: the model dropped "for"
        let e = entry("fix it once and for all", "Fix it once and all.", "clean", None);
        assert_eq!(spoken_text(&e, &pairs).as_deref(), Some("fix it once and for all"));
        // names stay fixed
        let e = entry("credit to Tyrone the Gun", "Credit to Tiran Dagan.", "clean", None);
        assert_eq!(spoken_text(&e, &pairs).as_deref(), Some("credit to Tiran Dagan"));
        // nothing to offer: same text, already spoken, a learn line, silence
        assert_eq!(spoken_text(&entry("hello there", "hello there", "raw", None), &pairs), None);
        assert_eq!(spoken_text(&entry("a b", "a b c", "raw", Some("user")), &pairs), None);
        assert_eq!(spoken_text(&entry("", "x", "learn", None), &pairs), None);
        assert_eq!(spoken_text(&entry("  ", "x", "clean", None), &pairs), None);
    }
}
