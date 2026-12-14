//! Quiets the rest of the machine while Dixi listens: mutes the speakers so music and video do not
//! leak into the microphone, pauses the music players we can address, and puts everything back
//! when the dictation ends. Only what we changed is undone: speakers that were already muted stay
//! muted, and a player that was not playing is left alone.
//!
//! The work runs on its own threads so the dictation loop never waits on it: `osascript` can take
//! a second, and the first time it addresses another app macOS holds it until the user answers the
//! Automation prompt. The mute waits a moment first, so the start cue is still heard.

use std::thread::JoinHandle;
use std::time::Duration;

/// What `hush` changed, for `restore` to undo.
#[derive(Default, Debug)]
struct Undo {
    unmute: bool,
    resume: Vec<&'static str>,
}

#[derive(Default)]
pub struct Quiet {
    /// The hush in flight (or done), not restored yet.
    pending: Option<JoinHandle<Undo>>,
    /// The last restore; the next hush waits for it, so it never reads a state about to change.
    restoring: Option<JoinHandle<()>>,
}

impl Quiet {
    /// Mutes and pauses in the background. Call once per dictation.
    pub fn hush(&mut self) {
        self.restore();
        let before = self.restoring.take();
        self.pending = Some(std::thread::spawn(move || {
            if let Some(r) = before {
                let _ = r.join();
            }
            std::thread::sleep(Duration::from_millis(150));
            platform::hush()
        }));
    }

    /// Undoes the hush in the background: unmutes as soon as the hush is done (at once when it
    /// already is, so the stop cue is audible) and resumes the players a moment later.
    pub fn restore(&mut self) {
        let Some(handle) = self.pending.take() else { return };
        self.restoring = Some(std::thread::spawn(move || {
            let Ok(undo) = handle.join() else { return };
            if undo.unmute {
                platform::unmute();
            }
            if !undo.resume.is_empty() {
                std::thread::sleep(Duration::from_millis(250));
                platform::resume(&undo.resume);
            }
        }));
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Undo;
    use std::process::Command;

    const PLAYERS: [&str; 2] = ["Music", "Spotify"];

    fn osa(script: &str) -> Option<String> {
        let out = Command::new("osascript").arg("-e").arg(script).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn hush() -> Undo {
        let mut undo = Undo::default();
        for app in PLAYERS {
            // Asking the app directly would launch it; System Events only reports.
            let running = osa(&format!("tell application \"System Events\" to (name of processes) contains \"{app}\""));
            if running.as_deref() != Some("true") {
                continue;
            }
            let state = osa(&format!("tell application \"{app}\" to (player state as text)")).unwrap_or_default();
            if state.contains("playing") {
                osa(&format!("tell application \"{app}\" to pause"));
                undo.resume.push(app);
            }
        }
        if osa("output muted of (get volume settings)").as_deref() == Some("false") {
            osa("set volume output muted true");
            undo.unmute = true;
        }
        log::debug!("quiet: {undo:?}");
        undo
    }

    pub fn unmute() {
        osa("set volume output muted false");
    }

    pub fn resume(apps: &[&'static str]) {
        for app in apps {
            osa(&format!("tell application \"{app}\" to play"));
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::Undo;
    use std::process::Command;

    fn run(cmd: &str, args: &[&str]) -> Option<String> {
        let out = Command::new(cmd).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn hush() -> Undo {
        let mut undo = Undo::default();
        // playerctl speaks MPRIS, which covers most desktop players and browsers.
        if run("playerctl", &["status"]).as_deref() == Some("Playing") {
            run("playerctl", &["pause"]);
            undo.resume.push("mpris");
        }
        if run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]).as_deref() == Some("Mute: no") {
            run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "1"]);
            undo.unmute = true;
        }
        undo
    }

    pub fn unmute() {
        run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]);
    }

    pub fn resume(_apps: &[&'static str]) {
        run("playerctl", &["play"]);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::Undo;

    pub fn hush() -> Undo {
        log::debug!("quiet: not implemented on this platform");
        Undo::default()
    }
    pub fn unmute() {}
    pub fn resume(_apps: &[&'static str]) {}
}
