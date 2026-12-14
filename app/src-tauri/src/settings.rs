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

/// What the cleanup model does between dictations. `Ready` keeps it in memory (every cleanup is
/// fast); `Light` frees it after `LIGHT_IDLE` without a dictation and loads it again when the key
/// goes down, so the load overlaps the speaking.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    Ready,
    Light,
}

/// Whether the models may run on the graphics card. `Off` keeps both on the processor in a CUDA or
/// Vulkan build (for a card that misbehaves, or to leave its memory to something else). The switch is
/// shown only in those builds; on a Mac, Metal is always used unless the file says `Off`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gpu {
    #[default]
    Auto,
    Off,
}

/// How long Light mode keeps the cleanup model after the last dictation.
pub const LIGHT_IDLE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

impl Memory {
    /// The default for a machine with `ram` bytes installed: Light under 16 GB, Ready otherwise
    /// (and when the size is unknown).
    pub fn for_ram(ram: Option<u64>) -> Memory {
        match ram {
            Some(bytes) if bytes < 16 << 30 => Memory::Light,
            _ => Memory::Ready,
        }
    }
}

/// What is sent between paragraphs when pasting, so a blank line in the dictation becomes a
/// line break in the app in front rather than a submitted message. `Plain` pastes the text as is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphKey {
    CmdEnter,
    ShiftEnter,
    OptionEnter,
    CtrlJ,
    Plain,
}

impl Default for ParagraphKey {
    fn default() -> Self {
        // A paste keeps its line breaks in Claude Code and most editors; a chord is for the apps
        // where it does not (and ⌘ Return would send the message in a terminal).
        ParagraphKey::Plain
    }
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
    /// Key chord sent for each paragraph break while pasting (see `ParagraphKey`).
    pub paragraph_key: ParagraphKey,
    pub pill: bool,
    pub autostart: bool,
    pub onboarded: bool,
    /// Detected from the installed RAM when the file has no value (first run, or a file written
    /// before this setting), then kept.
    pub memory: Memory,
    /// Use the graphics card when the build has a GPU backend. Takes effect at once: the engine
    /// loads both models again on the new side.
    pub gpu: Gpu,
    /// Dictating in pieces: a dictation started within this many seconds of the last pasted one
    /// continues it (joined with the right separator, cleaned with its end as context). 0 = off.
    pub join_seconds: u32,
}

/// Default for `join_seconds`.
pub const JOIN_SECONDS: u32 = 20;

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
            paragraph_key: ParagraphKey::default(),
            pill: true,
            autostart: true,
            onboarded: false,
            memory: Memory::for_ram(crate::models::total_ram()),
            gpu: Gpu::Auto,
            join_seconds: JOIN_SECONDS,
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

    #[test]
    fn join_window_defaults_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("vd-settings-join-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a file from before the setting joins at the default
        std::fs::write(dir.join("settings.toml"), "cues = true\n").unwrap();
        assert_eq!(load(&dir).join_seconds, JOIN_SECONDS);
        std::fs::write(dir.join("settings.toml"), "join_seconds = 0\n").unwrap();
        assert_eq!(load(&dir).join_seconds, 0);
        let s = Settings { join_seconds: 45, ..Settings::default() };
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir).join_seconds, 45);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn memory_default_follows_installed_ram() {
        const GB: u64 = 1 << 30;
        assert_eq!(Memory::for_ram(Some(8 * GB)), Memory::Light);
        assert_eq!(Memory::for_ram(Some(16 * GB - 1)), Memory::Light);
        assert_eq!(Memory::for_ram(Some(16 * GB)), Memory::Ready);
        assert_eq!(Memory::for_ram(Some(36 * GB)), Memory::Ready);
        assert_eq!(Memory::for_ram(None), Memory::Ready);
    }

    #[test]
    fn memory_round_trips_and_old_files_get_the_detected_value() {
        let dir = std::env::temp_dir().join(format!("vd-settings-mem-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.toml"), "cues = true\n").unwrap();
        assert_eq!(load(&dir).memory, Memory::for_ram(crate::models::total_ram()));
        std::fs::write(dir.join("settings.toml"), "memory = \"Light\"\n").unwrap();
        assert_eq!(load(&dir).memory, Memory::Light);
        let mut s = Settings::default();
        s.memory = Memory::Ready;
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir).memory, Memory::Ready);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn gpu_defaults_to_auto_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("vd-settings-gpu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a file from before the setting
        std::fs::write(dir.join("settings.toml"), "cues = true\n").unwrap();
        assert_eq!(load(&dir).gpu, Gpu::Auto);
        std::fs::write(dir.join("settings.toml"), "gpu = \"Off\"\n").unwrap();
        assert_eq!(load(&dir).gpu, Gpu::Off);
        let mut s = Settings::default();
        s.gpu = Gpu::Off;
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir).gpu, Gpu::Off);
        std::fs::remove_dir_all(&dir).ok();
    }
}
