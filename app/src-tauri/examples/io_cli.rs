//! Desktop I/O smoke test: permissions, hotkey, recording, cues, WAV, clipboard + paste.
//!
//!   cargo run -p app --example io_cli [-- --key right_ctrl | --key "meta+shift+b"] [-- --no-paste]
//!
//! Hold the key (fn on macOS), speak, release. Writes /tmp/vd-io.wav (16 kHz mono i16) and
//! pastes "hello from io_cli" into the focused window. Esc or Ctrl+C to quit.
//! `--simulate` posts a 2 s hold of the key and then Esc from inside the process (for testing
//! without a person at the keyboard; use a real key such as `--key f13`, not fn).

use std::sync::mpsc;
use std::time::{Duration, Instant};

use dixi_lib::audio::Recorder;
use dixi_lib::cues::Cues;
use dixi_lib::hotkey::{key_label, parse_hotkey, start_hotkey_listener, KeyEvent};
use dixi_lib::{paste, permissions};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let key = args
        .iter()
        .position(|a| a == "--key")
        .and_then(|i| args.get(i + 1).cloned())
        .map(|k| parse_hotkey(&k).unwrap_or_else(|| panic!("--key: cannot parse {k:?}")))
        .unwrap_or_default();
    let do_paste = !args.iter().any(|a| a == "--no-paste");
    let simulate = args.iter().any(|a| a == "--simulate");

    println!("permissions: {:?}", permissions::check());
    println!("inputs: {:?}", dixi_lib::audio::list_inputs());

    let cues = Cues::new();
    let mut rec = Recorder::new();
    let (tx, rx) = mpsc::channel();
    let _handle = start_hotkey_listener(key.clone(), tx);
    println!("hold {} to record, release to stop (Esc quits)", key_label(&key));
    if simulate {
        use rdev::{simulate, EventType, Key};
        let main = match key.key.as_str() {
            "f13" => Key::Unknown(105),
            "f14" => Key::Unknown(107),
            "f15" => Key::Unknown(113),
            "key_b" => Key::KeyB,
            other => panic!("--simulate supports f13..f15 and key_b, not {other}"),
        };
        let mods: Vec<Key> = key
            .modifiers
            .iter()
            .map(|m| match m.as_str() {
                "ctrl" => Key::ControlLeft,
                "alt" => Key::Alt,
                "shift" => Key::ShiftLeft,
                _ => Key::MetaLeft,
            })
            .collect();
        std::thread::spawn(move || {
            let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
            pause(1000);
            for m in &mods {
                let _ = simulate(&EventType::KeyPress(*m));
                pause(30);
            }
            let _ = simulate(&EventType::KeyPress(main));
            pause(2000);
            let _ = simulate(&EventType::KeyRelease(main));
            for m in mods.iter().rev() {
                pause(30);
                let _ = simulate(&EventType::KeyRelease(*m));
            }
            pause(1500);
            let _ = simulate(&EventType::KeyPress(Key::Escape));
            let _ = simulate(&EventType::KeyRelease(Key::Escape));
        });
    }

    let mut since: Option<Instant> = None;
    loop {
        let ev = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => ev,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if since.is_some() {
                    eprint!("\rlevel {:5.3}", rec.level());
                }
                continue;
            }
            Err(_) => break,
        };
        match ev {
            KeyEvent::Down if since.is_none() => match rec.start() {
                Ok(()) => {
                    cues.start();
                    since = Some(Instant::now());
                    println!("recording…");
                }
                Err(e) => {
                    cues.error();
                    println!("start failed: {e}");
                }
            },
            KeyEvent::Up if since.is_some() => {
                let held = since.take().unwrap().elapsed();
                let job = rec.stop();
                cues.stop();
                let peak = job.pcm16k.iter().fold(0f32, |m, s| m.max(s.abs()));
                println!("\nheld {:.2}s, got {:.2}s of 16 kHz audio, peak {:.3}", held.as_secs_f32(), job.seconds, peak);
                write_wav("/tmp/vd-io.wav", &job.pcm16k);
                println!("wrote /tmp/vd-io.wav");
                match paste::paste_text("hello from io_cli", do_paste) {
                    Ok(()) => println!("clipboard set{}", if do_paste { " and pasted" } else { "" }),
                    Err(e) => println!("paste: {e}"),
                }
            }
            KeyEvent::Escape => break,
            other => {
                if since.is_some() {
                    println!("\n(other key: {other:?})");
                }
            }
        }
    }
    // Let a pending cue finish before exit.
    std::thread::sleep(Duration::from_millis(250));
}

fn write_wav(path: &str, pcm: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).expect("create wav");
    for s in pcm {
        w.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).unwrap();
    }
    w.finalize().unwrap();
}
