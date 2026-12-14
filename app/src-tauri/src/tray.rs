//! Menu-bar / system-tray icon. The menu is rebuilt on every state or status change; on macOS the
//! tray shows a text title (🎙 / 🔴 / ⏳), elsewhere one of three icons.

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Wry};

use crate::models::ModelStatus;
use crate::permissions::PermState;
use crate::settings::Mode;
use crate::state::{DictationState, Msg, SharedState};

const TRAY_ID: &str = "main";
const LAST_CHARS: usize = 48;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Ready,
    Recording,
    Busy,
}

impl Look {
    fn of(state: &DictationState) -> Look {
        match state {
            DictationState::Recording { .. } => Look::Recording,
            DictationState::Transcribing => Look::Busy,
            _ => Look::Ready,
        }
    }
    #[cfg(target_os = "macos")]
    fn title(self) -> &'static str {
        match self {
            Look::Ready => "🎙",
            Look::Recording => "🔴",
            Look::Busy => "⏳",
        }
    }
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn icon(self) -> Image<'static> {
        let bytes: &[u8] = match self {
            Look::Ready => include_bytes!("../icons/tray-mic.png"),
            Look::Recording => include_bytes!("../icons/tray-mic-red.png"),
            Look::Busy => include_bytes!("../icons/tray-hourglass.png"),
        };
        Image::from_bytes(bytes).expect("tray icon png")
    }
}

/// The disabled first line of the menu, also used by `get_status`-adjacent UI.
pub fn status_line(app: &AppHandle) -> String {
    let shared = app.state::<SharedState>();
    let settings = shared.settings();
    let key = crate::hotkey::key_label(&settings.hotkey);
    let (asr, llm) = shared.models.lock().unwrap().clone();
    let state = shared.state();
    // The same sentence the pill shows: too short, nothing heard, couldn't paste…
    if let Some(r) = state.reason() {
        return format!("● {}", r.view(&key).sentence());
    }
    let text = match state {
        DictationState::Recording { .. } => "Listening…".to_string(),
        DictationState::Transcribing if shared.models_loading() => crate::state::LOADING_DETAIL.to_string(),
        DictationState::Transcribing => "Transcribing…".to_string(),
        DictationState::Pasted { .. } => "Pasted".to_string(),
        DictationState::Error { msg, .. } => msg,
        DictationState::Paused => "Paused".to_string(),
        DictationState::Idle { .. } => {
            let downloading: Vec<(u64, u64)> = [&asr, &llm]
                .iter()
                .filter_map(|s| match s {
                    ModelStatus::Downloading { bytes, total } => Some((*bytes, *total)),
                    _ => None,
                })
                .collect();
            if !downloading.is_empty() {
                let (b, t) = downloading.iter().fold((0, 0), |acc, x| (acc.0 + x.0, acc.1 + x.1));
                format!("Models downloading {}%", if t > 0 { b * 100 / t } else { 0 })
            } else if [&asr, &llm].iter().any(|s| matches!(s, ModelStatus::Missing)) {
                "Models needed".to_string()
            } else if let Some(msg) = [&asr, &llm].iter().find_map(|s| match s {
                ModelStatus::Failed(m) => Some(m.clone()),
                _ => None,
            }) {
                format!("Model failed: {msg}")
            } else if [&asr, &llm].iter().any(|s| matches!(s, ModelStatus::Loading)) {
                "Loading models…".to_string()
            } else if crate::permissions::check().accessibility == PermState::Denied {
                "Accessibility needed".to_string()
            } else {
                let verb = if settings.mode == Mode::Hold { "hold" } else { "tap" };
                format!("Ready · {verb} {key} to dictate")
            }
        }
    };
    format!("● {text}")
}

fn truncate(s: &str, n: usize) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= n {
        one_line
    } else {
        format!("{}…", one_line.chars().take(n).collect::<String>().trim_end())
    }
}

/// "3 edits", "1 edit"; empty for none.
pub fn edits_label(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "1 edit".into(),
        n => format!("{n} edits"),
    }
}

/// `Last: "It takes about a minute." · 1 edit`: the suffix says there is something to check.
fn last_line(text: &str, edits: usize) -> String {
    let quoted = format!("Last: \"{}\"", truncate(text, LAST_CHARS));
    match edits {
        0 => quoted,
        n => format!("{quoted} · {}", edits_label(n)),
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let shared = app.state::<SharedState>();
    let settings = shared.settings();
    let state = shared.state();
    let last = shared.last.lock().unwrap().clone();
    let (asr, llm) = shared.models.lock().unwrap().clone();
    let needs_models = [&asr, &llm].iter().any(|s| matches!(s, ModelStatus::Missing | ModelStatus::Failed(_)));
    let needs_ax = crate::permissions::check().accessibility == PermState::Denied;

    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "status", status_line(app), false, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let last_label = match &last {
        Some(e) => last_line(&e.text, e.changes.len()),
        None => "No dictation yet".to_string(),
    };
    // Enabled only when the spoken version differs from what was pasted (reads corrections.txt,
    // a few lines, so names stay fixed in what it would paste).
    let corrections = shared.store.get_corrections().unwrap_or_default();
    let can_paste_spoken = last.as_ref().is_some_and(|e| crate::commands::spoken_text(e, &corrections).is_some());
    menu.append(&MenuItem::with_id(app, "last", last_label, false, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "correct", "Correct last dictation…", last.is_some(), None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "paste_again", "Paste again", last.is_some(), None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "paste_spoken", "Paste as spoken (no cleanup)", can_paste_spoken, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&CheckMenuItem::with_id(app, "cleanup", "Clean up with AI", true, settings.cleanup, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "mode_hold", "Hold to talk", true, settings.mode == Mode::Hold, None::<&str>)?)?;
    menu.append(&CheckMenuItem::with_id(app, "mode_toggle", "Tap to toggle", true, settings.mode == Mode::Toggle, None::<&str>)?)?;
    let paused = state == DictationState::Paused;
    let pause_label = if paused { "Resume dictation" } else { "Pause dictation" };
    menu.append(&MenuItem::with_id(app, "pause", pause_label, true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Open Dixi", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "words", "Words & corrections", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "rules", "Rules", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "about", "About Dixi", true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if needs_models {
        menu.append(&MenuItem::with_id(app, "download", "Download models…", true, None::<&str>)?)?;
    }
    if needs_ax {
        menu.append(&MenuItem::with_id(app, "grant_ax", "Grant Accessibility…", true, None::<&str>)?)?;
    }
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn create(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let state = app.state::<SharedState>().state();
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&build_menu(app)?)
        .show_menu_on_left_click(true)
        .tooltip("Dixi")
        .on_menu_event(on_menu);
    #[cfg(target_os = "macos")]
    let builder = builder.title(Look::of(&state).title());
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(Look::of(&state).icon());
    builder.build(app)
}

/// Rebuilds the menu and updates the title/icon. Safe to call from any thread.
/// Text and check state of every item: swapping in an identical menu would close it under the
/// user's cursor (status is refreshed every two seconds while onboarding polls permissions).
fn menu_signature(menu: &Menu<Wry>) -> String {
    use tauri::menu::MenuItemKind;
    let mut sig = String::new();
    for item in menu.items().unwrap_or_default() {
        match item {
            MenuItemKind::MenuItem(i) => sig.push_str(&format!("m:{}:{}|", i.text().unwrap_or_default(), i.is_enabled().unwrap_or(true))),
            MenuItemKind::Check(i) => sig.push_str(&format!("c:{}:{}|", i.text().unwrap_or_default(), i.is_checked().unwrap_or(false))),
            MenuItemKind::Submenu(i) => sig.push_str(&format!("s:{}|", i.text().unwrap_or_default())),
            MenuItemKind::Predefined(_) => sig.push_str("-|"),
            MenuItemKind::Icon(i) => sig.push_str(&format!("i:{}|", i.text().unwrap_or_default())),
        }
    }
    sig
}

static LAST_MENU: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let state = app.state::<SharedState>().state();
    match build_menu(app) {
        Ok(menu) => {
            let sig = menu_signature(&menu);
            let mut last = LAST_MENU.lock().unwrap();
            if *last != sig {
                *last = sig;
                let _ = tray.set_menu(Some(menu));
            }
        }
        Err(e) => log::error!("tray menu: {e}"),
    }
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(Some(Look::of(&state).title()));
    #[cfg(not(target_os = "macos"))]
    let _ = tray.set_icon(Some(Look::of(&state).icon()));
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    let shared = app.state::<SharedState>().inner().clone();
    match event.id().as_ref() {
        "correct" => {
            if let Some(e) = shared.last.lock().unwrap().clone() {
                crate::commands::show_main(app, &format!("/?select={}&teach=1", e.id));
            }
        }
        "paste_again" => {
            if let Some(e) = shared.last.lock().unwrap().clone() {
                if let Err(err) = crate::paste::paste_text(&e.text, true) {
                    log::error!("paste again: {err}");
                }
            }
        }
        "paste_spoken" => {
            if let Err(err) = crate::commands::paste_spoken(app) {
                log::error!("paste as spoken: {err}");
            }
        }
        "cleanup" => {
            crate::commands::update_settings(app, |s| s.cleanup = !s.cleanup);
        }
        "mode_hold" => {
            crate::commands::update_settings(app, |s| s.mode = Mode::Hold);
        }
        "mode_toggle" => {
            crate::commands::update_settings(app, |s| s.mode = Mode::Toggle);
        }
        "pause" => {
            let paused = shared.state() == DictationState::Paused;
            let _ = shared.tx.send(Msg::SetPaused(!paused));
        }
        "open" => crate::commands::show_main(app, "/"),
        "words" => crate::commands::show_main(app, "/words"),
        "rules" => crate::commands::show_main(app, "/rules"),
        "settings" => crate::commands::show_main(app, "/settings"),
        "about" => crate::commands::show_main(app, "/about"),
        "download" => {
            crate::commands::start_download(app.clone());
            crate::commands::show_main(app, "/settings");
        }
        "grant_ax" => {
            crate::permissions::request_accessibility();
            crate::permissions::open_settings("accessibility");
        }
        "quit" => app.exit(0),
        _ => {}
    }
    // Check items toggle themselves on click; rebuild so they match the settings.
    refresh(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_counts_edits() {
        assert_eq!(edits_label(0), "");
        assert_eq!(edits_label(1), "1 edit");
        assert_eq!(edits_label(3), "3 edits");
        assert_eq!(last_line("It takes about a minute.", 1), "Last: \"It takes about a minute.\" · 1 edit");
        assert_eq!(last_line("Hi.", 0), "Last: \"Hi.\"");
        let long = "word ".repeat(30);
        assert!(last_line(&long, 2).ends_with("…\" · 2 edits"));
    }
}
