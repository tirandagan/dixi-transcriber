//! End-to-end check of the engine: `cargo run --release --example engine_cli -- [file.wav] [--eval]`
//! (default file ~/voice-dictate/warmup.wav, 16 kHz mono 16-bit). Uses the models in ~/voice-dictate/models.

use std::sync::mpsc::channel;
use std::time::Instant;

use dixi_lib::audio::Job;
use dixi_lib::engine::{start_engine, EngineEvent, EngineMsg};
use dixi_lib::models::ModelStatus;
use dixi_lib::settings::Settings;
use dixi_lib::store::Store;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = Store::default_dir();
    let wav = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| data_dir.join("warmup.wav").display().to_string());
    let mut reader = hound::WavReader::open(&wav).map_err(|e| format!("{wav}: {e}"))?;
    let spec = reader.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 {
        return Err(format!("{wav}: need 16 kHz mono, got {} Hz x{}", spec.sample_rate, spec.channels));
    }
    let pcm: Vec<f32> = reader.samples::<i16>().map(|s| s.unwrap_or(0) as f32 / 32768.0).collect();
    let seconds = pcm.len() as f32 / 16_000.0;
    println!("audio: {wav} ({seconds:.2} s)");

    let t = Instant::now();
    let (status_tx, status_rx) = channel();
    let engine = start_engine(data_dir, Settings::default(), status_tx);
    let (mut asr_done, mut llm_done) = (false, false);
    while !(asr_done && llm_done) {
        let ev = status_rx.recv().map_err(|_| "engine stopped")?;
        println!("  {:>6.2} s  {ev:?}", t.elapsed().as_secs_f32());
        let done = |s: &ModelStatus| !matches!(s, ModelStatus::Loading | ModelStatus::Present);
        match &ev {
            EngineEvent::Asr(s) => asr_done = done(s),
            EngineEvent::Llm(s) => llm_done = done(s),
            EngineEvent::Backend(..) => {}
        }
    }

    for run in 0..3 {
        let job = Job { pcm16k: pcm.clone(), raw_only: false, seconds, test: false };
        let t = Instant::now();
        let out = engine.transcribe(job)?;
        println!(
            "run {run}: asr {} ms, cleanup {} ms, total {} ms{}\n  raw : {}\n  text: {}\n  changes: {:?}",
            out.asr_ms,
            out.clean_ms,
            t.elapsed().as_millis(),
            out.fallback.as_deref().map(|f| format!(" [fallback: {f}]")).unwrap_or_default(),
            out.raw,
            out.text,
            out.changes
        );
    }

    if args.iter().any(|a| a == "--eval") {
        let (reply, rx) = oneshot::channel();
        let (progress, prog_rx) = channel();
        engine.send(EngineMsg::Eval { reply, progress });
        for case in prog_rx {
            let tag = case.fallback.as_deref().map(|f| format!(" [fell back: {f}]")).unwrap_or_default();
            println!("IN : {}\nOUT ({} ms){tag}:\n{}\n{}", case.input, case.ms, case.output, "-".repeat(60));
        }
        rx.recv().map_err(|_| "engine stopped")??;
    }
    engine.shutdown();
    Ok(())
}
