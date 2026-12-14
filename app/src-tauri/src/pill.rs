//! The floating pill: a small transparent window (`pill`, route `/pill`) shown while recording,
//! transcribing and for 1.2 s after a paste, and for 1.5 s with a reason when a dictation ends
//! some other way (too short, nothing heard, cancelled, couldn't paste…), at the bottom centre of
//! the monitor with the cursor. It never takes focus, so the paste lands in the app the user was
//! typing into, and ignores the mouse, so the window may be wider than the strip it draws.

use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition};

use crate::state::{DictationState, SharedState};

pub const LABEL: &str = "pill";
/// The window: wide enough for the strip with a reason (360 px); the strip is 280 px otherwise and
/// is drawn centred, the rest of the window transparent.
const WIDTH: f64 = 360.0;
const HEIGHT: f64 = 44.0;
/// Gap between the pill and the bottom of the monitor's work area, in logical px.
const BOTTOM_GAP: f64 = 72.0;

/// The pill is up while recording and transcribing, after a paste, after an error, and while a
/// reason says why a dictation pasted nothing.
fn shows(state: &DictationState) -> bool {
    match state {
        DictationState::Recording { .. } | DictationState::Transcribing | DictationState::Pasted { .. } | DictationState::Error { .. } => true,
        DictationState::Idle { reason } => reason.is_some(),
        DictationState::Paused => false,
    }
}

/// Shows or hides the pill for a state.
pub fn sync(app: &AppHandle, state: &DictationState) {
    let Some(win) = app.get_webview_window(LABEL) else { return };
    let wanted = app.state::<SharedState>().settings().pill
        && shows(state);
    if wanted {
        // Position only when it appears, so it does not jump between monitors mid-dictation.
        if matches!(state, DictationState::Recording { .. }) || !win.is_visible().unwrap_or(false) {
            place(app, &win);
        }
        show_without_focus(&win);
    } else {
        let _ = win.hide();
    }
}

/// How long a note (`pill-note`) stays up.
const NOTE_FOR: std::time::Duration = std::time::Duration::from_millis(1600);

/// Shows the pill for a short note outside a dictation (the route shows the `pill-note` text),
/// then hides it unless a dictation has started meanwhile.
pub fn flash(app: &AppHandle) {
    let Some(win) = app.get_webview_window(LABEL) else { return };
    let shared = app.state::<SharedState>().inner().clone();
    if !shared.settings().pill || matches!(shared.state(), DictationState::Recording { .. } | DictationState::Transcribing) {
        return;
    }
    place(app, &win);
    show_without_focus(&win);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(NOTE_FOR);
        let state = app.state::<SharedState>().state();
        sync(&app, &state);
    });
}

fn place(app: &AppHandle, win: &tauri::WebviewWindow) {
    let cursor = app.cursor_position().ok();
    let monitors = app.available_monitors().unwrap_or_default();
    let monitor = cursor
        .and_then(|c| {
            monitors.iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                c.x >= p.x as f64 && c.x < (p.x + s.width as i32) as f64 && c.y >= p.y as f64 && c.y < (p.y + s.height as i32) as f64
            })
        })
        .cloned()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let scale = m.scale_factor();
    let area = m.work_area();
    let x = area.position.x as f64 + (area.size.width as f64 - WIDTH * scale) / 2.0;
    let y = area.position.y as f64 + area.size.height as f64 - (HEIGHT + BOTTOM_GAP) * scale;
    let _ = win.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

/// `show()` would make the window key on macOS and steal focus from the target app, so order it
/// front without activating there.
fn show_without_focus(win: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        let w = win.clone();
        let _ = win.run_on_main_thread(move || {
            if let Ok(ptr) = w.ns_window() {
                let ns: &objc2_app_kit::NSWindow = unsafe { &*(ptr as *const objc2_app_kit::NSWindow) };
                ns.orderFrontRegardless();
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = win.show();
    }
}

/// One-time window setup after the app starts.
pub fn init(app: &AppHandle) {
    let Some(win) = app.get_webview_window(LABEL) else { return };
    let _ = win.set_size(LogicalSize::new(WIDTH, HEIGHT));
    let _ = win.set_focusable(false);
    let _ = win.set_ignore_cursor_events(true);
    let _ = win.set_visible_on_all_workspaces(true);
    let _ = win.set_always_on_top(true);
    #[cfg(target_os = "macos")]
    {
        let w = win.clone();
        let _ = win.run_on_main_thread(move || {
            if let Ok(ptr) = w.ns_window() {
                let ns: &objc2_app_kit::NSWindow = unsafe { &*(ptr as *const objc2_app_kit::NSWindow) };
                ns.setHidesOnDeactivate(false);
                ns.setHasShadow(false);
                // Show over full-screen apps and on every Space, and stay put during Space changes.
                use objc2_app_kit::NSWindowCollectionBehavior as B;
                ns.setCollectionBehavior(B::CanJoinAllSpaces | B::FullScreenAuxiliary | B::Stationary | B::IgnoresCycle);
                ns.setLevel(25); // NSStatusWindowLevel
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Reason;

    #[test]
    fn the_pill_shows_every_outcome_and_hides_when_there_is_nothing_to_say() {
        let s = |reason| DictationState::Idle { reason };
        assert!(!shows(&DictationState::IDLE));
        assert!(!shows(&DictationState::Paused));
        assert!(shows(&s(Some(Reason::TooShort))));
        assert!(shows(&DictationState::Recording { since: std::time::Instant::now() }));
        assert!(shows(&DictationState::Transcribing));
        assert!(shows(&DictationState::Pasted { text: "hi".into(), reason: None }));
        // Errors used to hide the pill, so a blocked paste went unnoticed.
        assert!(shows(&DictationState::Error { msg: "Paste failed".into(), reason: Some(Reason::PasteBlocked) }));
        assert!(shows(&DictationState::Error { msg: "the speech engine stopped answering".into(), reason: None }));
    }
}
