//! Put text on the clipboard and, optionally, send Cmd+V (macOS) / Ctrl+V. The text always stays
//! on the clipboard so the user can paste it again by hand.
//!
//! One `Clipboard` is kept alive for the process: on Linux the owning process serves paste
//! requests, so dropping it would empty the clipboard.
//!
//! Dictating in pieces: the end of the last paste is remembered, and a dictation that continues it
//! (`paste_dictation` with `continues`, decided by the engine) is pasted with the separator the
//! join needs, so "...for Mac." and "And then..." land as "...for Mac. And then...".

use std::sync::Mutex;
use std::time::Duration;

use arboard::Clipboard;
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use crate::settings::ParagraphKey;

static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

/// The end of the last text sent with Cmd/Ctrl+V (`TAIL_CHARS` at most); `None` until then.
static LAST: Mutex<Option<String>> = Mutex::new(None);
const TAIL_CHARS: usize = 400;
/// The chord sent between paragraphs; set from the settings at start and on every change.
static PARAGRAPH_KEY: Mutex<ParagraphKey> = Mutex::new(ParagraphKey::CmdEnter);
/// Pause between a pasted paragraph and the break that follows it, so the app in front has taken
/// the paste before the key arrives.
const BETWEEN: Duration = Duration::from_millis(90);

pub fn set_paragraph_key(key: ParagraphKey) {
    if let Ok(mut k) = PARAGRAPH_KEY.lock() {
        *k = key;
    }
}

fn paragraph_key() -> ParagraphKey {
    PARAGRAPH_KEY.lock().map(|k| *k).unwrap_or_default()
}

/// Splits on blank lines; single line breaks (list items) stay inside a paragraph.
pub fn paragraphs(text: &str) -> Vec<&str> {
    text.split("\n\n").map(str::trim_matches_newlines).filter(|p| !p.is_empty()).collect()
}

trait TrimNewlines {
    fn trim_matches_newlines(&self) -> &str;
}
impl TrimNewlines for str {
    fn trim_matches_newlines(&self) -> &str {
        self.trim_matches('\n')
    }
}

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
        return paste_wayland().inspect(|()| remember(text));
    }
    let key = paragraph_key();
    let parts = paragraphs(text);
    if key == ParagraphKey::Plain || parts.len() < 2 {
        return send_paste_chord().inspect(|()| remember(text));
    }
    // Paragraph by paragraph: paste one, send the break chord, paste the next. The whole text
    // goes back on the clipboard at the end, also when a key could not be sent, so "paste again"
    // by hand (and the "it's on the clipboard" the pill then says) gives all of it.
    let sent = (|| {
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                send_break(key)?;
                std::thread::sleep(BETWEEN);
            }
            set_clipboard(part)?;
            std::thread::sleep(SETTLE);
            send_paste_chord()?;
            std::thread::sleep(BETWEEN);
        }
        Ok::<(), String>(())
    })();
    set_clipboard(text)?;
    sent?;
    remember(text);
    Ok(())
}

/// The paragraph break as a key chord. Physical keycodes on macOS (see `send_paste_chord`).
fn send_break(key: ParagraphKey) -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| format!("paste: {e}"))?;
    let (modifier, main) = match key {
        ParagraphKey::CmdEnter => (Some(if cfg!(target_os = "macos") { Key::Meta } else { Key::Control }), Key::Return),
        ParagraphKey::ShiftEnter => (Some(Key::Shift), Key::Return),
        ParagraphKey::OptionEnter => (Some(Key::Alt), Key::Return),
        #[cfg(target_os = "macos")]
        ParagraphKey::CtrlJ => (Some(Key::Control), Key::Other(38)), // kVK_ANSI_J
        #[cfg(not(target_os = "macos"))]
        ParagraphKey::CtrlJ => (Some(Key::Control), Key::Unicode('j')),
        ParagraphKey::Plain => (None, Key::Return),
    };
    if let Some(m) = modifier {
        enigo.key(m, Direction::Press).map_err(|e| format!("paste: {e}"))?;
    }
    let click = enigo.key(main, Direction::Click);
    if let Some(m) = modifier {
        let _ = enigo.key(m, Direction::Release);
    }
    click.map_err(|e| format!("paste: {e}"))
}

/// A dictation: when it `continues` the previous one and that was pasted, the separator the join
/// needs goes in front of it (and stays on the clipboard with it). Returns the text pasted.
pub fn paste_dictation(text: &str, paste: bool, continues: bool) -> Result<String, String> {
    let sep = match (paste && continues, LAST.lock()) {
        (true, Ok(last)) => last.as_deref().map_or("", |prev| separator(prev, text)),
        _ => "",
    };
    let joined = format!("{sep}{text}");
    paste_text(&joined, paste).map(|()| joined)
}

fn remember(text: &str) {
    if let Ok(mut last) = LAST.lock() {
        let start = text.char_indices().rev().nth(TAIL_CHARS - 1).map_or(0, |(i, _)| i);
        *last = Some(text[start..].to_string());
    }
}

/// What goes between the previous paste and the next one: nothing after a line break, a space,
/// an open bracket or quote, a dash or a slash, or before punctuation; a line break between two
/// list items (or a list item after a colon); otherwise one space (after a sentence end as after a word).
pub fn separator(prev: &str, next: &str) -> &'static str {
    let (Some(p), Some(n)) = (prev.chars().next_back(), next.chars().next()) else { return "" };
    if p.is_whitespace() || n.is_whitespace() || "([{\"'“‘-–—/".contains(p) || ",.;:!?)]}”’…".contains(n) {
        return "";
    }
    let last_line = prev.rsplit('\n').next().unwrap_or(prev);
    if (is_list_item(last_line) || p == ':') && is_list_item(next) {
        return "\n";
    }
    " "
}

/// "- x", "* x", "• x", "3. x", "3) x".
fn is_list_item(line: &str) -> bool {
    let line = line.trim_start();
    if ["- ", "* ", "• "].iter().any(|m| line.starts_with(m)) {
        return true;
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_after_a_sentence_and_a_word() {
        // history #33-34: "...for Mac.And give sample prompts"
        assert_eq!(separator("troubleshooting for Mac.", "And then give"), " ");
        assert_eq!(separator("first fix the build", "and then the tests"), " ");
        assert_eq!(separator("Done!", "Next"), " ");
    }

    #[test]
    fn nothing_where_a_space_would_be_wrong() {
        for prev in ["see (", "a dash -", "an em dash —", "and/", "he said \"", "ends with a space ", "line\n"] {
            assert_eq!(separator(prev, "word"), "", "{prev:?}");
        }
        for next in [", then", ". Done", "?", ") after", " leading space", "\nnew line"] {
            assert_eq!(separator("word", next), "", "{next:?}");
        }
        assert_eq!(separator("", "word"), "");
        assert_eq!(separator("word", ""), "");
    }

    #[test]
    fn list_items_go_on_their_own_line() {
        assert_eq!(separator("Two changes:\n1. Rename it.\n2. Add a type.", "3. Update the tests."), "\n");
        assert_eq!(separator("- milk\n- eggs", "- bread"), "\n");
        assert_eq!(separator("Two changes:", "1. Rename it."), "\n");
        // a list item after prose, or prose after a list, is a plain join
        assert_eq!(separator("Two changes", "1. Rename it."), " ");
        assert_eq!(separator("1. Rename it.", "And that is all."), " ");
        assert!(!is_list_item("2026 was a year"));
        assert!(is_list_item("10) ten"));
    }
}

#[cfg(test)]
mod paragraph_tests {
    use super::paragraphs;

    #[test]
    fn paragraphs_split_on_blank_lines() {
        assert_eq!(paragraphs("One.\n\nTwo.\n\n\nThree."), vec!["One.", "Two.", "Three."]);
        assert_eq!(paragraphs("A list:\n1. a\n2. b"), vec!["A list:\n1. a\n2. b"]);
        assert_eq!(paragraphs("plain"), vec!["plain"]);
    }
}
