//! Menu-bar / system-tray icon. The menu is rebuilt on every state or status change; on macOS the
//! tray shows a text title (🎙 / 🔴 / ⏳), elsewhere one of three icons.

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Wry};

use crate::models::ModelStatus;
use crate::permissions::PermState;
use crate::settings::Mode;
use crate::state::{DictationState, Msg, Reason, SharedState};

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

/// One line on what Dixi is doing: the tray icon's tooltip (the menu has no status row).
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

/// Word-wraps `text` into at most `max_lines` lines of about `width` characters; a last line that
/// cannot fit ends in an ellipsis.
fn wrap_lines(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
            if lines.len() == max_lines {
                let l = lines.last_mut().unwrap();
                let keep: String = l.chars().take(width.saturating_sub(1)).collect();
                *l = format!("{}…", keep.trim_end());
                return lines;
            }
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// "3 edits", "1 edit"; empty for none.
pub fn edits_label(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "1 edit".into(),
        n => format!("{n} edits"),
    }
}

/// Paused, or showing for a moment that a press was ignored because it is paused.
fn is_paused(state: &DictationState) -> bool {
    matches!(state, DictationState::Paused | DictationState::Idle { reason: Some(Reason::Paused) })
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let shared = app.state::<SharedState>();
    let settings = shared.settings();
    let state = shared.state();
    let last = shared.last.lock().unwrap().clone();
    let (asr, llm) = shared.models.lock().unwrap().clone();
    let needs_models = [&asr, &llm].iter().any(|s| matches!(s, ModelStatus::Missing | ModelStatus::Failed(_)));
    let needs_ax = crate::permissions::check().accessibility == PermState::Denied;

    // Reads top to bottom the way the day goes: what is going on, what was just said, what to do
    // about it, then how it behaves, then where to go. Settings that are rarely touched sit in
    // submenus so the top level stays short.
    // No status line: the menu cannot be read while dictating, so the top row is only used when
    // something needs attention (Tiran, 2026-12-14).
    let menu = Menu::new(app)?;
    if needs_models {
        menu.append(&MenuItem::with_id(app, "download", "Download the models…", true, None::<&str>)?)?;
    }
    if needs_ax {
        menu.append(&MenuItem::with_id(app, "grant_ax", "Allow Accessibility… (if it already shows on, remove and re-add Dixi)", true, None::<&str>)?)?;
    }
    if needs_models || needs_ax {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }

    // "Last heard" is a flyout: the text wrapped into short lines (a native menu cannot wrap), then
    // what can be done with it. Keeping it off the top level keeps the menu narrow.
    let corrections = shared.store.get_corrections().unwrap_or_default();
    let can_paste_spoken = last.as_ref().is_some_and(|e| crate::commands::spoken_text(e, &corrections).is_some());
    let mut items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    match &last {
        Some(e) => {
            for (i, line) in wrap_lines(&e.text, LAST_CHARS, 8).into_iter().enumerate() {
                items.push(Box::new(MenuItem::with_id(app, format!("last_{i}"), line, false, None::<&str>)?));
            }
            if !e.changes.is_empty() {
                items.push(Box::new(MenuItem::with_id(app, "last_edits", edits_label(e.changes.len()), false, None::<&str>)?));
            }
        }
        None => items.push(Box::new(MenuItem::with_id(app, "last_0", "Nothing dictated yet", false, None::<&str>)?)),
    }
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(MenuItem::with_id(app, "correct", "Fix a word in it…", last.is_some(), None::<&str>)?));
    items.push(Box::new(MenuItem::with_id(app, "paste_again", "Paste it again", last.is_some(), None::<&str>)?));
    items.push(Box::new(MenuItem::with_id(app, "paste_spoken", "Paste it as spoken", can_paste_spoken, None::<&str>)?));
    let refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = items.iter().map(|b| b.as_ref()).collect();
    menu.append(&Submenu::with_items(app, "Last heard", last.is_some(), &refs)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let paused = is_paused(&state);
    let pause_label = if paused { "Resume listening for the key" } else { "Pause listening for the key" };
    menu.append(&MenuItem::with_id(app, "pause", pause_label, true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Open Dixi", true, None::<&str>)?)?;
    // One Settings flyout holds every option and every other window (Tiran, 2026-12-14).
    let hold = CheckMenuItem::with_id(app, "mode_hold", "Hold the key to talk", true, settings.mode == Mode::Hold, None::<&str>)?;
    let toggle = CheckMenuItem::with_id(app, "mode_toggle", "Tap the key to start and stop", true, settings.mode == Mode::Toggle, None::<&str>)?;
    let cleanup = CheckMenuItem::with_id(app, "cleanup", "Clean up the text", true, settings.cleanup, None::<&str>)?;
    let quiet = CheckMenuItem::with_id(app, "quiet", "Quiet other audio while I talk", true, settings.quiet_others, None::<&str>)?;
    let words = MenuItem::with_id(app, "words", "Words and corrections…", true, None::<&str>)?;
    let rules = MenuItem::with_id(app, "rules", "Cleanup rules…", true, None::<&str>)?;
    let all = MenuItem::with_id(app, "settings", "All settings…", true, None::<&str>)?;
    let settings_menu = Submenu::with_items(
        app,
        "Settings",
        true,
        &[&hold, &toggle, &PredefinedMenuItem::separator(app)?, &cleanup, &quiet, &PredefinedMenuItem::separator(app)?, &words, &rules, &all],
    )?;
    menu.append(&settings_menu)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "about", "About Dixi", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Dixi", true, None::<&str>)?)?;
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
            MenuItemKind::Submenu(i) => {
                sig.push_str(&format!("s:{}|", i.text().unwrap_or_default()));
                for sub in i.items().unwrap_or_default() {
                    match sub {
                        MenuItemKind::Check(c) => sig.push_str(&format!("c:{}:{}|", c.text().unwrap_or_default(), c.is_checked().unwrap_or(false))),
                        MenuItemKind::MenuItem(m) => sig.push_str(&format!("m:{}:{}|", m.text().unwrap_or_default(), m.is_enabled().unwrap_or(true))),
                        _ => sig.push_str("-|"),
                    }
                }
            }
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
    // The status moved out of the menu; the icon's tooltip carries it.
    let _ = tray.set_tooltip(Some(status_line(app)));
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
        "quiet" => {
            crate::commands::update_settings(app, |s| s.quiet_others = !s.quiet_others);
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
            let paused = is_paused(&shared.state());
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
    // Check items toggle themselves on click; rebuild so they match the settings. Force it: a click
    // on the checked mode item unchecks it natively while the settings, and so the signature, stay
    // the same. The menu has closed by now, so swapping it in is safe.
    LAST_MENU.lock().unwrap().clear();
    refresh(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_label_counts() {
        assert_eq!(edits_label(0), "");
        assert_eq!(edits_label(1), "1 edit");
        assert_eq!(edits_label(3), "3 edits");
    }

    #[test]
    fn last_heard_wraps_into_short_lines() {
        assert_eq!(wrap_lines("It takes about a minute.", LAST_CHARS, 8), vec!["It takes about a minute."]);
        let long = "word ".repeat(40);
        let lines = wrap_lines(&long, 20, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| l.chars().count() <= 20));
        assert!(lines[2].ends_with('…'));
        // a last line that fills the width exactly gets one ellipsis, not two
        let lines = wrap_lines("abcdefghij abcdefghi abcdefghij abcdefghi more", 20, 2);
        assert_eq!(lines, vec!["abcdefghij abcdefghi", "abcdefghij abcdefgh…"]);
    }

    #[test]
    fn a_press_while_paused_still_reads_as_paused() {
        assert!(is_paused(&DictationState::Paused));
        assert!(is_paused(&DictationState::Idle { reason: Some(Reason::Paused) }));
        assert!(!is_paused(&DictationState::IDLE));
        assert!(!is_paused(&DictationState::Idle { reason: Some(Reason::TooShort) }));
    }
}
