//! Global key tap. One rdev listener per process, on its own thread; it reports the configured
//! dictation chord as `Down`/`Up`, Escape, and any other key down. Hold/toggle/min-hold rules live
//! in the shell's state loop, not here.
//!
//! A chord is a main key plus required modifiers (`Hotkey { key: "key_b", modifiers: ["shift",
//! "meta"] }`). The listener tracks every key that is down, so it knows which modifiers are held
//! (left and right folded). The chord goes down when its main key is pressed while exactly its
//! modifiers are held, and up when the main key or one of those modifiers is released. A bare key
//! (no modifiers, e.g. fn) fires on its own press and release whatever else is held, as before.
//!
//! The tap only listens: the focused app also receives the chord. That is harmless for fn, F-keys
//! or ⌃⌥Space, but ⌘B in a text editor also makes the text bold; the UI warns about it.
//!
//! macOS: fn is `rdev::Key::Function` (keycode 63), delivered through flagsChanged by rdev 0.5.3.
//! The tap needs Accessibility (or Input Monitoring) for the process; without it rdev's listen
//! returns an error or simply stays silent.

use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use rdev::{EventType, Key};

use crate::settings::Hotkey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// The configured chord went down (auto-repeat suppressed).
    Down,
    /// The configured chord went up (main key or a required modifier released).
    Up,
    /// Escape went down (cancel in toggle mode).
    Escape,
    /// Any other key went down (cancel in hold mode). Not sent for the chord's own modifiers.
    Other,
}

/// Modifier bits, left/right folded. `fn` is not one: it only ever stands alone.
const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const META: u8 = 8;
const MOD_NAMES: [(u8, &str); 4] = [(CTRL, "ctrl"), (ALT, "alt"), (SHIFT, "shift"), (META, "meta")];

fn mod_bit(key: Key) -> u8 {
    match key {
        Key::ControlLeft | Key::ControlRight => CTRL,
        Key::Alt | Key::AltGr => ALT,
        Key::ShiftLeft | Key::ShiftRight => SHIFT,
        Key::MetaLeft | Key::MetaRight => META,
        _ => 0,
    }
}

/// Keys that can only be captured on their own (pressed and released with nothing else).
fn is_modifier_like(key: Key) -> bool {
    mod_bit(key) != 0 || key == Key::Function
}

/// "ctrl", "control", "cmd", "command", "super", "win", "option", "opt" -> the folded bit.
fn mod_from_name(name: &str) -> u8 {
    match name.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" | "left_ctrl" | "right_ctrl" => CTRL,
        "alt" | "option" | "opt" | "left_alt" | "right_alt" => ALT,
        "shift" | "left_shift" | "right_shift" => SHIFT,
        "meta" | "cmd" | "command" | "super" | "win" | "left_meta" | "right_meta" => META,
        _ => 0,
    }
}

fn mods_to_names(bits: u8) -> Vec<String> {
    MOD_NAMES.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| n.to_string()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chord {
    main: Key,
    mods: u8,
}

impl Chord {
    fn from_hotkey(h: &Hotkey) -> Option<Chord> {
        let main = key_from_name(&h.key)?;
        // fn never takes modifiers; a modifier main key keeps its own side and stands alone too.
        let mods = if is_modifier_like(main) { 0 } else { h.modifiers.iter().fold(0, |m, n| m | mod_from_name(n)) };
        Some(Chord { main, mods })
    }
}

/// A capture in progress: the next chord the user performs.
#[derive(Default)]
struct Capture {
    /// Keys already down when the capture started; their releases are not a gesture.
    stale: HashSet<Key>,
    /// Keys pressed in the current gesture (reset once they are all up again).
    gesture: HashSet<Key>,
}

/// What one key event produced.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fed {
    Nothing,
    Event(KeyEvent),
    Captured(Hotkey),
}

/// The pure state machine behind the tap; `feed` is the whole of it, so tests need no real tap.
#[derive(Default)]
struct Machine {
    watched: Option<Chord>,
    pressed: HashSet<Key>,
    held: bool,
    capture: Option<Capture>,
}

impl Machine {
    fn new(h: &Hotkey) -> Self {
        Machine { watched: Chord::from_hotkey(h), ..Default::default() }
    }

    fn set_key(&mut self, h: &Hotkey) {
        self.watched = Chord::from_hotkey(h);
        self.held = false;
    }

    fn start_capture(&mut self) {
        self.capture = Some(Capture { stale: self.pressed.clone(), gesture: HashSet::new() });
    }

    fn held_mods(&self) -> u8 {
        self.pressed.iter().fold(0, |m, k| m | mod_bit(*k))
    }

    fn feed(&mut self, key: Key, down: bool) -> Fed {
        // Modifiers (fn included) arrive through flagsChanged and never auto-repeat, so a second
        // Down without its Up means the Up was lost: the tray menu's tracking loop swallows one,
        // and the next real press would then be dropped as a repeat. Release it first.
        if down && is_modifier_like(key) && self.pressed.contains(&key) {
            let _ = self.feed(key, false);
        }
        let repeat = down && !self.pressed.insert(key);
        if !down {
            self.pressed.remove(&key);
        }
        if repeat {
            return Fed::Nothing;
        }
        if self.capture.is_some() {
            if let Some(h) = self.feed_capture(key, down) {
                self.capture = None;
                return Fed::Captured(h);
            }
        }
        let capturing = self.capture.is_some();
        let out = self.feed_chord(key, down, !capturing);
        // While the user is choosing a key nothing starts or cancels a dictation; an Up still
        // goes through so a recording in progress is never left without its end.
        match out {
            Some(KeyEvent::Up) => Fed::Event(KeyEvent::Up),
            Some(e) if !capturing => Fed::Event(e),
            _ => Fed::Nothing,
        }
    }

    fn feed_capture(&mut self, key: Key, down: bool) -> Option<Hotkey> {
        let mods = self.held_mods();
        let cap = self.capture.as_mut()?;
        if down {
            if key == Key::Escape {
                return None; // Escape cancels dictation; it cannot be the hotkey.
            }
            cap.gesture.insert(key);
            if !is_modifier_like(key) {
                return Some(Hotkey { key: key_name(key), modifiers: mods_to_names(mods) });
            }
            return None;
        }
        if cap.stale.remove(&key) {
            return None;
        }
        if is_modifier_like(key) && cap.gesture.len() == 1 && cap.gesture.contains(&key) {
            return Some(Hotkey::bare(&key_name(key)));
        }
        if !cap.gesture.iter().any(|k| self.pressed.contains(k)) {
            cap.gesture.clear();
        }
        None
    }

    /// `may_start` false (during a capture) keeps the chord from going down.
    fn feed_chord(&mut self, key: Key, down: bool, may_start: bool) -> Option<KeyEvent> {
        let w = self.watched;
        if let Some(w) = w {
            if w.mods == 0 {
                if key == w.main {
                    return match (down, self.held) {
                        (true, false) if may_start => {
                            self.held = true;
                            Some(KeyEvent::Down)
                        }
                        (false, true) => {
                            self.held = false;
                            Some(KeyEvent::Up)
                        }
                        _ => None,
                    };
                }
            } else {
                let bit = mod_bit(key);
                if down && key == w.main {
                    if !self.held && may_start && self.held_mods() == w.mods {
                        self.held = true;
                        return Some(KeyEvent::Down);
                    }
                    if self.held {
                        return None;
                    }
                } else if !down && self.held {
                    // Left and right are folded: releasing one Shift while the other is held is
                    // not a release of the chord.
                    let mod_released = bit & w.mods != 0 && self.held_mods() & bit == 0;
                    if key == w.main || mod_released {
                        self.held = false;
                        return Some(KeyEvent::Up);
                    }
                } else if down && bit & w.mods != 0 {
                    return None; // the chord's own modifier on the way to the chord
                }
            }
        }
        if !down {
            None
        } else if key == Key::Escape {
            Some(KeyEvent::Escape)
        } else {
            Some(KeyEvent::Other)
        }
    }
}

/// Handle to the listener thread. Cheap to clone.
#[derive(Clone)]
pub struct HotkeyHandle {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    machine: Machine,
    reply: Option<Sender<Hotkey>>,
}

impl HotkeyHandle {
    /// Watch a different chord from the next event on.
    pub fn set_key(&self, hotkey: Hotkey) {
        self.shared.lock().unwrap().machine.set_key(&hotkey);
    }

    /// The next chord the user performs is answered on `reply` and not reported as `KeyEvent`s:
    /// a non-modifier key with the modifiers held at that moment, or a modifier (fn included)
    /// pressed and released on its own. Keys already down now are ignored. Consumed once; a later
    /// call replaces a pending one.
    pub fn capture_next(&self, reply: Sender<Hotkey>) {
        let mut s = self.shared.lock().unwrap();
        s.machine.start_capture();
        s.reply = Some(reply);
    }

    /// Drops a pending capture (the caller stopped waiting).
    pub fn cancel_capture(&self) {
        let mut s = self.shared.lock().unwrap();
        s.machine.capture = None;
        s.reply = None;
    }
}

/// Start the process-wide listener. Call once: rdev has no stop API and a second tap is not
/// supported. Errors from rdev (no permission) are logged to stderr; the thread then ends.
///
/// The tap callback only updates the key machine and sends: macOS switches off a tap whose
/// callback is slow, so the log lines it produces go to a separate `hotkey-log` thread instead of
/// being written to disk from inside the callback. The vendored rdev switches a disabled tap back
/// on; each time it did is logged with the next key event.
pub fn start_hotkey_listener(initial: Hotkey, tx: Sender<KeyEvent>) -> HotkeyHandle {
    let shared = Arc::new(Mutex::new(Shared { machine: Machine::new(&initial), reply: None }));
    let handle = HotkeyHandle { shared: shared.clone() };
    let (log_tx, log_rx) = std::sync::mpsc::channel::<String>();
    std::thread::Builder::new()
        .name("hotkey-log".into())
        .spawn(move || {
            for line in log_rx {
                log::info!("{line}");
            }
        })
        .expect("spawn hotkey log thread");
    // Test hook: DIXI_TAP_STALL_MS=1500 makes the first hotkey event stall the callback that long,
    // which gets the tap disabled by timeout, to check it comes back (scripts/hotkey-stress.py stall).
    let stall_ms: u64 = std::env::var("DIXI_TAP_STALL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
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
            let log_tx = log_tx.clone();
            let mut reenabled = rdev::tap_reenabled_count();
            let mut stall = stall_ms;
            let cb = move |event: rdev::Event| {
                let (key, down) = match event.event_type {
                    EventType::KeyPress(k) => (k, true),
                    EventType::KeyRelease(k) => (k, false),
                    _ => return,
                };
                let now = rdev::tap_reenabled_count();
                if now != reenabled {
                    let _ = log_tx.send(format!("hotkey: the system disabled the key tap; switched it back on ({now} so far)"));
                    reenabled = now;
                }
                let Ok(mut s) = shared.lock() else { return };
                let watched = s.machine.watched.is_some_and(|w| w.main == key || mod_bit(key) & w.mods != 0);
                let fed = s.machine.feed(key, down);
                match &fed {
                    Fed::Nothing => {}
                    Fed::Event(e) => {
                        let _ = tx.send(*e);
                    }
                    Fed::Captured(h) => {
                        if let Some(reply) = s.reply.take() {
                            let _ = reply.send(h.clone());
                        }
                    }
                }
                drop(s);
                if watched {
                    // One line per hotkey edge, so a missed press can be traced from the log.
                    let _ = log_tx.send(format!("hotkey: {key:?} {} -> {fed:?}", if down { "down" } else { "up" }));
                    if stall > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(std::mem::take(&mut stall)));
                    }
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

/// Parses "meta+shift+b", "cmd+shift+b", "ctrl+alt+space", "fn", "f13" (command-line form).
pub fn parse_hotkey(text: &str) -> Option<Hotkey> {
    let parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let (last, mods) = parts.split_last()?;
    let mut bits = 0;
    for m in mods {
        match mod_from_name(m) {
            0 => return None,
            b => bits |= b,
        }
    }
    let lower = last.to_ascii_lowercase();
    let key = match lower.as_str() {
        l if l.len() == 1 && l.as_bytes()[0].is_ascii_lowercase() => format!("key_{l}"),
        l if l.len() == 1 && l.as_bytes()[0].is_ascii_digit() => format!("num{l}"),
        "cmd" | "command" | "meta" | "super" => "left_meta".into(),
        "ctrl" | "control" => "left_ctrl".into(),
        "alt" | "option" => "left_alt".into(),
        "shift" => "left_shift".into(),
        l => l.into(),
    };
    key_from_name(&key)?;
    let h = Hotkey { key, modifiers: mods_to_names(bits) };
    // Normalise (a modifier or fn main key drops the rest), as the listener sees it.
    let c = Chord::from_hotkey(&h)?;
    Some(Hotkey { key: h.key, modifiers: mods_to_names(c.mods) })
}

/// Human label for settings and the tray: on macOS "fn", "Right Ctrl", "F13", "⇧⌘B", "⌃⌥Space"
/// (Apple's ⌃⌥⇧⌘ order); elsewhere "Right Ctrl", "Ctrl+Shift+B".
pub fn key_label(h: &Hotkey) -> String {
    label_for(h, cfg!(target_os = "macos"))
}

fn label_for(h: &Hotkey, mac: bool) -> String {
    let bits = h.modifiers.iter().fold(0, |m, n| m | mod_from_name(n));
    let main = main_key_label(&h.key, mac);
    if bits == 0 || key_from_name(&h.key).is_some_and(is_modifier_like) {
        return main;
    }
    if mac {
        let syms: String = [(CTRL, "⌃"), (ALT, "⌥"), (SHIFT, "⇧"), (META, "⌘")]
            .iter()
            .filter(|(b, _)| bits & b != 0)
            .map(|(_, s)| *s)
            .collect();
        format!("{syms}{main}")
    } else {
        let meta = if cfg!(target_os = "windows") { "Win" } else { "Super" };
        let mut parts: Vec<&str> = [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (META, meta)]
            .iter()
            .filter(|(b, _)| bits & b != 0)
            .map(|(_, s)| *s)
            .collect();
        parts.push(&main);
        parts.join("+")
    }
}

fn main_key_label(key: &str, mac: bool) -> String {
    let named = match key {
        "fn" => "fn",
        "right_ctrl" => "Right Ctrl",
        "left_ctrl" => "Left Ctrl",
        "right_alt" => if mac { "Right Option" } else { "Right Alt" },
        "left_alt" => if mac { "Left Option" } else { "Left Alt" },
        "right_shift" => "Right Shift",
        "left_shift" => "Left Shift",
        "right_meta" => if mac { "Right Cmd" } else { "Right Super" },
        "left_meta" => if mac { "Left Cmd" } else { "Left Super" },
        "caps_lock" => "Caps Lock",
        "escape" => "Esc",
        "space" => "Space",
        "tab" => "Tab",
        "return" => if mac { "Return" } else { "Enter" },
        "backspace" => if mac { "Delete" } else { "Backspace" },
        "insert" => "Insert",
        "pause" => "Pause",
        "scroll_lock" => "Scroll Lock",
        "back_quote" => "`",
        "minus" => "-",
        "equal" => "=",
        "left_bracket" => "[",
        "right_bracket" => "]",
        "semi_colon" => ";",
        "quote" => "'",
        "back_slash" => "\\",
        "comma" => ",",
        "dot" => ".",
        "slash" => "/",
        "up_arrow" => "↑",
        "down_arrow" => "↓",
        "left_arrow" => "←",
        "right_arrow" => "→",
        other => {
            if let Some(c) = other.strip_prefix("key_").filter(|c| c.len() == 1) {
                return c.to_uppercase();
            }
            if let Some(d) = other.strip_prefix("num").filter(|d| d.len() == 1) {
                return d.to_string();
            }
            if let Some(n) = other.strip_prefix('f').filter(|n| n.parse::<u8>().is_ok()) {
                return format!("F{n}");
            }
            if let Some(code) = other.strip_prefix("raw_") {
                return format!("Key {code}");
            }
            // "page_down" -> "Page Down", "kp5" -> "Kp5".
            return other
                .split('_')
                .map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ");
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
    if let Some(code) = name.strip_prefix("raw_") {
        return code.parse().ok().map(Key::Unknown);
    }
    ALL_KEYS.iter().copied().find(|k| key_name(*k) == name)
}

/// Every named rdev key, for looking up "key_b", "num1", "page_down" and the rest by name.
const ALL_KEYS: &[Key] = {
    use Key::*;
    &[
        Alt, AltGr, Backspace, CapsLock, ControlLeft, ControlRight, Delete, DownArrow, End, Escape, F1, F10, F11,
        F12, F2, F3, F4, F5, F6, F7, F8, F9, Home, LeftArrow, MetaLeft, MetaRight, PageDown, PageUp, Return,
        RightArrow, ShiftLeft, ShiftRight, Space, Tab, UpArrow, PrintScreen, ScrollLock, Pause, NumLock, BackQuote,
        Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0, Minus, Equal, KeyQ, KeyW, KeyE, KeyR, KeyT,
        KeyY, KeyU, KeyI, KeyO, KeyP, LeftBracket, RightBracket, KeyA, KeyS, KeyD, KeyF, KeyG, KeyH, KeyJ, KeyK,
        KeyL, SemiColon, Quote, BackSlash, IntlBackslash, KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM, Comma, Dot,
        Slash, Insert, KpReturn, KpMinus, KpPlus, KpMultiply, KpDivide, Kp0, Kp1, Kp2, Kp3, Kp4, Kp5, Kp6, Kp7,
        Kp8, Kp9, KpDelete, Function,
    ]
};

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

    fn chord(key: &str, mods: &[&str]) -> Hotkey {
        Hotkey { key: key.into(), modifiers: mods.iter().map(|m| m.to_string()).collect() }
    }
    fn ev(e: KeyEvent) -> Fed {
        Fed::Event(e)
    }
    use KeyEvent::*;

    #[test]
    fn names_round_trip() {
        for n in ["fn", "right_ctrl", "right_alt", "caps_lock", "f13", "f20", "f5", "right_meta", "key_b", "num1", "space", "page_down"] {
            let k = key_from_name(n).unwrap();
            assert_eq!(key_name(k), n);
        }
        assert_eq!(key_label(&Hotkey::bare("f13")), "F13");
        assert_eq!(key_label(&Hotkey::bare("right_ctrl")), "Right Ctrl");
        assert_eq!(key_name(Key::KeyA), "key_a");
    }

    #[test]
    fn labels() {
        let cmd_shift_b = chord("key_b", &["meta", "shift"]);
        assert_eq!(label_for(&cmd_shift_b, true), "⇧⌘B");
        assert_eq!(label_for(&chord("space", &["ctrl", "alt"]), true), "⌃⌥Space");
        assert_eq!(label_for(&Hotkey::bare("fn"), true), "fn");
        assert_eq!(label_for(&Hotkey::bare("right_ctrl"), true), "Right Ctrl");
        assert_eq!(label_for(&chord("key_b", &["shift", "ctrl"]), false), "Ctrl+Shift+B");
        assert_eq!(label_for(&chord("f13", &[]), false), "F13");
        assert_eq!(label_for(&chord("num7", &["alt"]), false), "Alt+7");
    }

    #[test]
    fn parse() {
        assert_eq!(parse_hotkey("meta+shift+b"), Some(chord("key_b", &["shift", "meta"])));
        assert_eq!(parse_hotkey("cmd+Shift+B"), Some(chord("key_b", &["shift", "meta"])));
        assert_eq!(parse_hotkey("ctrl+alt+space"), Some(chord("space", &["ctrl", "alt"])));
        assert_eq!(parse_hotkey("fn"), Some(Hotkey::bare("fn")));
        assert_eq!(parse_hotkey("shift+fn"), Some(Hotkey::bare("fn")));
        assert_eq!(parse_hotkey("f13"), Some(Hotkey::bare("f13")));
        assert_eq!(parse_hotkey("hyper+b"), None);
        assert_eq!(parse_hotkey("nope"), None);
    }

    #[test]
    fn fn_alone() {
        let mut m = Machine::new(&Hotkey::bare("fn"));
        assert_eq!(m.feed(Key::Function, true), ev(Down));
        // A second Down means the Up was lost (modifiers never repeat): it counts as a new press.
        assert_eq!(m.feed(Key::Function, true), ev(Down));
        assert_eq!(m.feed(Key::KeyA, true), ev(Other));
        assert_eq!(m.feed(Key::KeyA, false), Fed::Nothing);
        assert_eq!(m.feed(Key::Function, false), ev(Up));
        assert_eq!(m.feed(Key::Escape, true), ev(Escape));
        // A bare key still fires with a modifier held, as before chords.
        assert_eq!(m.feed(Key::ShiftLeft, true), ev(Other));
        assert_eq!(m.feed(Key::Function, true), ev(Down));
        assert_eq!(m.feed(Key::Function, false), ev(Up));
    }

    #[test]
    fn cmd_shift_b_down_up() {
        let mut m = Machine::new(&chord("key_b", &["shift", "meta"]));
        assert_eq!(m.feed(Key::MetaLeft, true), Fed::Nothing); // own modifiers: no Other
        assert_eq!(m.feed(Key::ShiftRight, true), Fed::Nothing);
        assert_eq!(m.feed(Key::KeyB, true), ev(Down));
        assert_eq!(m.feed(Key::KeyB, true), Fed::Nothing); // auto-repeat
        assert_eq!(m.feed(Key::KeyB, true), Fed::Nothing);
        assert_eq!(m.feed(Key::KeyX, true), ev(Other)); // an unrelated key while held
        assert_eq!(m.feed(Key::KeyX, false), Fed::Nothing);
        assert_eq!(m.feed(Key::KeyB, false), ev(Up));
        assert_eq!(m.feed(Key::ShiftRight, false), Fed::Nothing);
        assert_eq!(m.feed(Key::MetaLeft, false), Fed::Nothing);
        // B alone, or with only one of the modifiers, or with an extra one, is not the chord.
        assert_eq!(m.feed(Key::KeyB, true), ev(Other));
        assert_eq!(m.feed(Key::KeyB, false), Fed::Nothing);
        m.feed(Key::MetaRight, true);
        assert_eq!(m.feed(Key::KeyB, true), ev(Other));
        m.feed(Key::KeyB, false);
        m.feed(Key::ShiftLeft, true);
        m.feed(Key::ControlLeft, true);
        assert_eq!(m.feed(Key::KeyB, true), ev(Other));
    }

    #[test]
    fn releasing_a_modifier_first_ends_the_chord() {
        let mut m = Machine::new(&chord("key_b", &["shift", "meta"]));
        m.feed(Key::MetaLeft, true);
        m.feed(Key::ShiftLeft, true);
        assert_eq!(m.feed(Key::KeyB, true), ev(Down));
        // Both shifts down, one released: Shift is still held, the chord too.
        assert_eq!(m.feed(Key::ShiftRight, true), Fed::Nothing);
        assert_eq!(m.feed(Key::ShiftRight, false), Fed::Nothing);
        assert_eq!(m.feed(Key::MetaLeft, false), ev(Up));
        assert_eq!(m.feed(Key::KeyB, true), Fed::Nothing); // still physically down: repeat
        assert_eq!(m.feed(Key::KeyB, false), Fed::Nothing);
        assert_eq!(m.feed(Key::ShiftLeft, false), Fed::Nothing);
        // And it fires again from scratch.
        m.feed(Key::MetaLeft, true);
        m.feed(Key::ShiftLeft, true);
        assert_eq!(m.feed(Key::KeyB, true), ev(Down));
    }

    fn captured(m: &mut Machine, seq: &[(Key, bool)]) -> Option<Hotkey> {
        m.start_capture();
        for (k, d) in seq {
            if let Fed::Captured(h) = m.feed(*k, *d) {
                return Some(h);
            }
        }
        None
    }

    #[test]
    fn capture_cases() {
        let mut m = Machine::new(&Hotkey::bare("fn"));
        // fn pressed and released alone.
        assert_eq!(captured(&mut m, &[(Key::Function, true), (Key::Function, false)]), Some(Hotkey::bare("fn")));
        // A bare modifier keeps its side.
        assert_eq!(captured(&mut m, &[(Key::ControlRight, true), (Key::ControlRight, false)]), Some(Hotkey::bare("right_ctrl")));
        // cmd+shift+b: captured on the B press, with the held modifiers.
        let got = captured(&mut m, &[(Key::MetaLeft, true), (Key::ShiftLeft, true), (Key::KeyB, true)]);
        assert_eq!(got, Some(chord("key_b", &["shift", "meta"])));
        for k in [Key::KeyB, Key::ShiftLeft, Key::MetaLeft] {
            m.feed(k, false);
        }
        // ctrl+alt+space.
        let got = captured(&mut m, &[(Key::ControlLeft, true), (Key::AltGr, true), (Key::Space, true)]);
        assert_eq!(got, Some(chord("space", &["ctrl", "alt"])));
        for k in [Key::Space, Key::AltGr, Key::ControlLeft] {
            m.feed(k, false);
        }
        // A plain F-key.
        assert_eq!(captured(&mut m, &[(Key::F5, true)]), Some(Hotkey::bare("f5")));
        m.feed(Key::F5, false);
        // Two modifiers pressed and released together are not a chord; the next gesture counts.
        let seq = [
            (Key::ControlLeft, true),
            (Key::ShiftLeft, true),
            (Key::ShiftLeft, false),
            (Key::ControlLeft, false),
            (Key::Escape, true), // never the hotkey
            (Key::Escape, false),
            (Key::AltGr, true),
            (Key::AltGr, false),
        ];
        assert_eq!(captured(&mut m, &seq), Some(Hotkey::bare("right_alt")));
    }

    #[test]
    fn capture_ignores_keys_already_down() {
        let mut m = Machine::new(&Hotkey::bare("fn"));
        m.feed(Key::Function, true); // dictating with fn when the capture starts
        m.feed(Key::ShiftLeft, true);
        m.start_capture();
        // The release of a key that was down before is not a capture; the chord's Up still goes out.
        assert_eq!(m.feed(Key::ShiftLeft, false), Fed::Nothing);
        assert_eq!(m.feed(Key::Function, false), ev(Up));
        // Keys during capture start nothing.
        assert_eq!(m.feed(Key::Function, true), Fed::Nothing);
        assert_eq!(m.feed(Key::Function, false), Fed::Captured(Hotkey::bare("fn")));
        assert_eq!(m.feed(Key::Function, true), ev(Down));
    }
}
