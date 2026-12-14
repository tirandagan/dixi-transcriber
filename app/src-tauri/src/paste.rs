//! Put text on the clipboard and, optionally, send Cmd+V (macOS) / Ctrl+V. The text always stays
//! on the clipboard so the user can paste it again by hand.
//!
//! One `Clipboard` is kept alive for the process: on Linux the owning process serves paste
//! requests, so dropping it would empty the clipboard.

use std::sync::Mutex;
use std::time::Duration;

use arboard::Clipboard;
use enigo::{Direction, Enigo, Key, Keyboard, Settings};

static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

/// Wait after the hotkey release so the modifier state has settled before we press Cmd+V.
const SETTLE: Duration = Duration::from_millis(60);

pub fn set_clipboard(text: &str) -> Result<(), String> {
    let mut guard = CLIPBOARD.lock().map_err(|_| "clipboard lock poisoned".to_string())?;
    if guard.is_none() {
        *guard = Some(Clipboard::new().map_err(|e| format!("clipboard: {e}"))?);
    }
    guard
        .as_mut()
        .unwrap()
        .set_text(text.to_owned())
        .map_err(|e| format!("clipboard: {e}"))
}

pub fn paste_text(text: &str, paste: bool) -> Result<(), String> {
    set_clipboard(text)?;
    if !paste {
        return Ok(());
    }
    std::thread::sleep(SETTLE);
    #[cfg(target_os = "linux")]
    if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return paste_wayland();
    }
    send_paste_chord()
}

fn send_paste_chord() -> Result<(), String> {
    let modifier = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| format!("paste: {e}"))?;
    enigo.key(modifier, Direction::Press).map_err(|e| format!("paste: {e}"))?;
    // macOS: `Key::Unicode('v')` asks the input source for a layout-dependent keycode, and that
    // call traps when made off the main thread on macOS 26. Post the physical V key instead
    // (kVK_ANSI_V = 9), which Cmd+V shortcuts use on every layout macOS ships.
    #[cfg(target_os = "macos")]
    let v_key = Key::Other(9);
    #[cfg(not(target_os = "macos"))]
    let v_key = Key::Unicode('v');
    let click = enigo.key(v_key, Direction::Click);
    // Always release the modifier, even if the click failed.
    let release = enigo.key(modifier, Direction::Release);
    click.and(release).map_err(|e| format!("paste: {e}"))
}

/// Wayland: best effort. enigo (libei/X fallback), then `wtype`, then `ydotool`; otherwise the
/// text is left on the clipboard and an error says so.
#[cfg(target_os = "linux")]
fn paste_wayland() -> Result<(), String> {
    use std::process::Command;
    if send_paste_chord().is_ok() {
        return Ok(());
    }
    let ok = |c: &mut Command| c.status().map(|s| s.success()).unwrap_or(false);
    if ok(Command::new("wtype").args(["-M", "ctrl", "v", "-m", "ctrl"])) {
        return Ok(());
    }
    // 29 = KEY_LEFTCTRL, 47 = KEY_V
    if ok(Command::new("ydotool").args(["key", "29:1", "47:1", "47:0", "29:0"])) {
        return Ok(());
    }
    Err("wayland: paste not available".into())
}
