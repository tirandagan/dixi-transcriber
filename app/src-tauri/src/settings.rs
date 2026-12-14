//! User settings, stored as `~/voice-dictate/settings.toml`. A missing file or missing keys fall
//! back to the per-OS defaults, so old files keep loading after new fields are added.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The dictation key: one main key plus the modifiers that must be held with it ("cmd+shift+b").
/// A bare key (no modifiers) is the old single-key form, e.g. fn or Right Ctrl.
///
/// Serialized with an extra, derived `label` ("⇧⌘B", "fn", "Ctrl+Shift+B") so the UI never has to
/// render key names itself; `label` is ignored when read back.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    /// rdev key name in lowercase snake: "fn", "right_ctrl", "f13", "key_b", "space", ...
    pub key: String,
    /// Required modifiers, left/right folded: any of "ctrl", "alt", "shift", "meta", in that order.
    /// Empty for a bare key; settings files written before chords existed have none.
    #[serde(default)]
    pub modifiers: Vec<String>,
}

impl Hotkey {
    pub fn bare(key: &str) -> Self {
        Hotkey { key: key.into(), modifiers: Vec::new() }
    }

    /// Display label: macOS style on macOS ("⇧⌘B", "⌃⌥Space", "fn", "Right Ctrl"), "Ctrl+Shift+B"
    /// elsewhere.
    pub fn label(&self) -> String {
        crate::hotkey::key_label(self)
    }
}

impl Serialize for Hotkey {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = ser.serialize_struct("Hotkey", 3)?;
        st.serialize_field("key", &self.key)?;
        st.serialize_field("modifiers", &self.modifiers)?;
        st.serialize_field("label", &self.label())?;
        st.end()
    }
}

impl Default for Hotkey {
    fn default() -> Self {
        Hotkey::bare(if cfg!(target_os = "macos") { "fn" } else { "right_ctrl" })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Hold,
    Toggle,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Clean,
    Verbatim,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub hotkey: Hotkey,
    pub mode: Mode,
    pub cues: bool,
    /// Mute the speakers and pause music players while listening, undone afterwards. Off lets the
    /// microphone pick up a video or a call so it can be transcribed.
    pub quiet_others: bool,
    pub language: String,
    pub cleanup: bool,
    pub transcript_style: Style,
    pub paste: bool,
    pub pill: bool,
    pub autostart: bool,
    pub onboarded: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: Hotkey::default(),
            mode: Mode::Hold,
            cues: true,
            quiet_others: true,
            language: "en".into(),
            cleanup: true,
            transcript_style: Style::Clean,
            paste: true,
            pill: true,
            autostart: true,
            onboarded: false,
        }
    }
}

/// `~/voice-dictate` on every OS.
pub fn data_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("voice-dictate")
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.toml")
}

/// Reads `settings.toml`; a missing or unreadable file gives the defaults.
pub fn load(data_dir: &Path) -> Settings {
    match std::fs::read_to_string(path(data_dir)) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            log::warn!("settings.toml unreadable, using defaults: {e}");
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Writes `settings.toml` atomically (temp file, then rename).
pub fn save(data_dir: &Path, settings: &Settings) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let text = toml::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let tmp = data_dir.join("settings.toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path(data_dir)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_partial_file() {
        let dir = std::env::temp_dir().join(format!("vd-settings-{}", std::process::id()));
        let mut s = Settings::default();
        s.mode = Mode::Toggle;
        s.language = "auto".into();
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir), s);
        std::fs::write(dir.join("settings.toml"), "cues = false\n").unwrap();
        let partial = load(&dir);
        assert!(!partial.cues);
        assert_eq!(partial.hotkey, Hotkey::default());
        // A file from before chords: `[hotkey] key = ...` with no modifiers.
        std::fs::write(dir.join("settings.toml"), "[hotkey]\nkey = \"f13\"\n").unwrap();
        assert_eq!(load(&dir).hotkey, Hotkey::bare("f13"));
        let mut chord = Settings::default();
        chord.hotkey = Hotkey { key: "key_b".into(), modifiers: vec!["shift".into(), "meta".into()] };
        save(&dir, &chord).unwrap();
        assert_eq!(load(&dir).hotkey, chord.hotkey);
        std::fs::remove_dir_all(&dir).ok();
    }
}
