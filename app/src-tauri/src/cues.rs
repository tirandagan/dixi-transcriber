//! Start/stop/error tones. A cues thread owns the output sink (it must stay alive for sound to
//! play); callers only send a message, so nothing here blocks the state loop.

use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use rodio::source::SineWave;
use rodio::{DeviceSinkBuilder, Player, Source};

#[derive(Clone, Copy)]
enum Cue {
    Start,
    Stop,
    Error,
}

#[derive(Clone)]
pub struct Cues {
    tx: Sender<Cue>,
}

impl Default for Cues {
    fn default() -> Self {
        Self::new()
    }
}

impl Cues {
    /// Create once; spawns the cues thread. If no output device exists, cues are silently off.
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Cue>();
        std::thread::Builder::new()
            .name("cues".into())
            .spawn(move || {
                let mut sink = match DeviceSinkBuilder::open_default_sink() {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("cues: no audio output ({e}); cues disabled");
                        while rx.recv().is_ok() {}
                        return;
                    }
                };
                sink.log_on_drop(false);
                while let Ok(cue) = rx.recv() {
                    let notes: &[(f32, u64)] = match cue {
                        Cue::Start => &[(880.0, 70), (1320.0, 70)],
                        Cue::Stop => &[(1320.0, 70), (880.0, 70)],
                        Cue::Error => &[(440.0, 180)],
                    };
                    let player = Player::connect_new(sink.mixer());
                    for &(freq, ms) in notes {
                        player.append(
                            SineWave::new(freq)
                                .take_duration(Duration::from_millis(ms))
                                .fade_in(Duration::from_millis(5))
                                .amplify(0.2),
                        );
                    }
                    player.detach();
                }
            })
            .expect("spawn cues thread");
        Cues { tx }
    }

    pub fn start(&self) {
        let _ = self.tx.send(Cue::Start);
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cue::Stop);
    }

    pub fn error(&self) {
        let _ = self.tx.send(Cue::Error);
    }
}
