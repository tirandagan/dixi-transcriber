//! Global key tap. One rdev listener per process, on its own thread; it reports the configured
//! dictation key as `Down`/`Up`, Escape, and any other key down. Hold/toggle/min-hold rules live
//! in the shell's state loop, not here.
//!
//! macOS: fn is `rdev::Key::Function` (keycode 63), delivered through flagsChanged by rdev 0.5.3.
//! The tap needs Accessibility (or Input Monitoring) for the process; without it rdev's listen
//! returns an error or simply stays silent.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use rdev::{EventType, Key};

use crate::settings::Hotkey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// The configured key went down (auto-repeat suppressed).
    Down,
    /// The configured key went up.
    Up,
    /// Escape went down (cancel in toggle mode).
    Escape,
    /// Any other key went down (cancel in hold mode).
    Other,
}

struct Shared {
    watched: Option<Key>,
    held: bool,
    capture: Option<Sender<Hotkey>>,
}

/// Handle to the listener thread. Cheap to clone.
#[derive(Clone)]
pub struct HotkeyHandle {
    shared: Arc<Mutex<Shared>>,
}

impl HotkeyHandle {
    /// Watch a different key from the next event on.
    pub fn set_key(&self, hotkey: Hotkey) {
        let mut s = self.shared.lock().unwrap();
        s.watched = key_from_name(&hotkey.key);
        s.held = false;
    }

    /// The next bare key down (modifiers included) is answered on `reply` and not reported as a
    /// `KeyEvent`. Consumed once; a later call replaces a pending one.
    pub fn capture_next(&self, reply: Sender<Hotkey>) {
        self.shared.lock().unwrap().capture = Some(reply);
    }
}

/// Start the process-wide listener. Call once: rdev has no stop API and a second tap is not
/// supported. Errors from rdev (no permission) are logged to stderr; the thread then ends.
pub fn start_hotkey_listener(initial: Hotkey, tx: Sender<KeyEvent>) -> HotkeyHandle {
    let shared = Arc::new(Mutex::new(Shared {
        watched: key_from_name(&initial.key),
        held: false,
        capture: None,
    }));
    let handle = HotkeyHandle { shared: shared.clone() };
    std::thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || loop {
            // Without Accessibility / Input Monitoring the tap cannot be created, or is created
            // silent and never delivers events, so wait for the grant before creating it. Then
            // the hotkey starts working the moment the user flips the switch, no relaunch.
            #[cfg(target_os = "macos")]
            {
                let mut waited = false;
                loop {
                    let p = crate::permissions::check();
                    let ok = p.accessibility == crate::permissions::PermState::Granted
                        || p.input_monitoring == crate::permissions::PermState::Granted;
                    if ok {
                        break;
                    }
                    if !waited {
                        log::warn!("hotkey: waiting for Accessibility or Input Monitoring to be granted");
                        waited = true;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
            let shared = shared.clone();
            let tx = tx.clone();
            let cb = move |event: rdev::Event| {
                let (key, down) = match event.event_type {
                    EventType::KeyPress(k) => (k, true),
                    EventType::KeyRelease(k) => (k, false),
                    _ => return,
                };
                let mut s = shared.lock().unwrap();
                if down {
                    if let Some(reply) = s.capture.take() {
                        let _ = reply.send(Hotkey { key: key_name(key) });
                        return;
                    }
                }
                let out = if Some(key) == s.watched {
                    match (down, s.held) {
                        (true, false) => {
                            s.held = true;
                            Some(KeyEvent::Down)
                        }
                        (false, true) => {
                            s.held = false;
                            Some(KeyEvent::Up)
                        }
                        _ => None, // auto-repeat or stray release
                    }
                } else if down && key == Key::Escape {
                    Some(KeyEvent::Escape)
                } else if down {
                    Some(KeyEvent::Other)
                } else {
                    None
                };
                drop(s);
                if let Some(e) = out {
                    let _ = tx.send(e);
                }
            };
            match rdev::listen(cb) {
                Ok(()) => break,
                Err(e) => {
                    log::warn!("hotkey: listener failed: {e:?} (Accessibility / Input Monitoring not granted?); retrying in 3 s");
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            }
        })
        .expect("spawn hotkey thread");
    handle
}

/// Human label for settings and the tray: "fn", "Right Ctrl", "F13".
pub fn key_label(h: &Hotkey) -> String {
    let named = match h.key.as_str() {
        "fn" => "fn",
        "right_ctrl" => "Right Ctrl",
        "left_ctrl" => "Left Ctrl",
        "right_alt" => if cfg!(target_os = "macos") { "Right Option" } else { "Right Alt" },
        "left_alt" => if cfg!(target_os = "macos") { "Left Option" } else { "Left Alt" },
        "right_shift" => "Right Shift",
        "left_shift" => "Left Shift",
        "right_meta" => if cfg!(target_os = "macos") { "Right Cmd" } else { "Right Super" },
        "left_meta" => if cfg!(target_os = "macos") { "Left Cmd" } else { "Left Super" },
        "caps_lock" => "Caps Lock",
        "escape" => "Esc",
        "space" => "Space",
        "tab" => "Tab",
        "insert" => "Insert",
        "pause" => "Pause",
        "scroll_lock" => "Scroll Lock",
        other => {
            if let Some(n) = other.strip_prefix('f').filter(|n| n.parse::<u8>().is_ok()) {
                return format!("F{n}");
            }
            if let Some(code) = other.strip_prefix("raw_") {
                return format!("Key {code}");
            }
            return other.replace('_', " ").to_uppercase();
        }
    };
    named.to_string()
}

// Platform scan codes rdev reports as `Key::Unknown` for F13..F20.
#[cfg(target_os = "macos")]
const F13_F20: [u32; 8] = [105, 107, 113, 106, 64, 79, 80, 90];
#[cfg(target_os = "windows")]
const F13_F20: [u32; 8] = [0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x81, 0x82, 0x83];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const F13_F20: [u32; 8] = [191, 192, 193, 194, 195, 196, 197, 198];

const NAMED: &[(&str, Key)] = &[
    ("fn", Key::Function),
    ("right_ctrl", Key::ControlRight),
    ("left_ctrl", Key::ControlLeft),
    ("right_alt", Key::AltGr),
    ("left_alt", Key::Alt),
    ("right_shift", Key::ShiftRight),
    ("left_shift", Key::ShiftLeft),
    ("right_meta", Key::MetaRight),
    ("left_meta", Key::MetaLeft),
    ("caps_lock", Key::CapsLock),
    ("escape", Key::Escape),
    ("space", Key::Space),
    ("tab", Key::Tab),
    ("insert", Key::Insert),
    ("pause", Key::Pause),
    ("scroll_lock", Key::ScrollLock),
    ("f1", Key::F1),
    ("f2", Key::F2),
    ("f3", Key::F3),
    ("f4", Key::F4),
    ("f5", Key::F5),
    ("f6", Key::F6),
    ("f7", Key::F7),
    ("f8", Key::F8),
    ("f9", Key::F9),
    ("f10", Key::F10),
    ("f11", Key::F11),
    ("f12", Key::F12),
];

fn key_from_name(name: &str) -> Option<Key> {
    if let Some((_, k)) = NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*k);
    }
    if let Some(i) = name
        .strip_prefix('f')
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| (13..=20).contains(n))
    {
        return Some(Key::Unknown(F13_F20[i - 13]));
    }
    name.strip_prefix("raw_").and_then(|c| c.parse().ok()).map(Key::Unknown)
}

fn key_name(key: Key) -> String {
    if let Some((n, _)) = NAMED.iter().find(|(_, k)| *k == key) {
        return (*n).to_string();
    }
    if let Key::Unknown(code) = key {
        if let Some(i) = F13_F20.iter().position(|c| *c == code) {
            return format!("f{}", i + 13);
        }
        return format!("raw_{code}");
    }
    // Letters, digits and the rest: rdev's variant name in snake case ("KeyA" -> "key_a").
    let dbg = format!("{key:?}");
    let mut out = String::new();
    for (i, ch) in dbg.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for n in ["fn", "right_ctrl", "right_alt", "caps_lock", "f13", "f20", "f5", "right_meta"] {
            let k = key_from_name(n).unwrap();
            assert_eq!(key_name(k), n);
        }
        assert_eq!(key_label(&Hotkey { key: "f13".into() }), "F13");
        assert_eq!(key_label(&Hotkey { key: "right_ctrl".into() }), "Right Ctrl");
        assert_eq!(key_name(Key::KeyA), "key_a");
    }
}
