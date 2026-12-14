//! Memory and latency of the two models, measured in this process (nothing is written under
//! ~/voice-dictate; the models, rule files and history are only read):
//! `cargo run --release --example footprint -- [out.json]`; `FOOTPRINT_BASELINE=1` uses the layout
//! before sizing (a fixed 4096-token f16 cache) for comparison, `FOOTPRINT_F16=1` a sized f16 cache.
//! macOS only (reads the footprint with proc_pid_rusage).
//!
//! Prints the footprint (Activity Monitor's Memory column) after each stage, the time from a cold
//! cleanup model to a ready one, clean_ms over the real dictations in history.jsonl, and the
//! output of every eval case, so two builds can be diffed.

use std::time::Instant;

use dixi_lib::asr::Asr;
use dixi_lib::cleanup::{build_system_prompt, parse_corrections, parse_dictionary, DEFAULT_PROMPT, EVAL_CASES};
use dixi_lib::llm::{CtxPolicy, KvType, Llm};
use dixi_lib::models::{model_path, process_footprint, ModelKind};
use dixi_lib::settings::Style;
use dixi_lib::store::Store;

/// (footprint, resident) in MB. Resident also counts the mmapped weights' pages.
fn mb() -> (f64, f64) {
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    let ptr = &mut info as *mut libc::rusage_info_v2 as *mut libc::rusage_info_t;
    let resident = if unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, ptr) } == 0 { info.ri_resident_size } else { 0 };
    ((process_footprint().unwrap_or(0) as f64 / 1e6).round(), (resident as f64 / 1e6).round())
}

fn pct(v: &mut [u32], p: f64) -> u32 {
    v.sort_unstable();
    v.get(((v.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0)
}

fn main() -> Result<(), String> {
    let out = std::env::args().nth(1);
    let dir = Store::default_dir();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
    let prompt = Some(read("cleanup_prompt.md")).filter(|p| !p.trim().is_empty()).unwrap_or_else(|| DEFAULT_PROMPT.to_string());
    let dictionary = parse_dictionary(&read("dictionary.txt"));
    let corrections = parse_corrections(&read("corrections.txt"));
    let system = build_system_prompt(&prompt, &dictionary, &corrections, "en");
    let history: Vec<String> = read("history.jsonl")
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["mode"] != "learn")
        .filter_map(|v| v["raw"].as_str().map(str::to_string))
        .filter(|r| !r.trim().is_empty())
        .collect();

    let fp_start = mb();
    let mut asr = Asr::load(&model_path(&dir, ModelKind::Asr))?;
    let quiet: Vec<f32> = (0..16_000 * 4).map(|i| ((i * 7919 % 2003) as f32 / 2003.0 - 0.5) * 1e-3).collect();
    asr.transcribe(&quiet, Style::Clean, "en")?;
    let fp_asr = mb();

    let policy = if std::env::var_os("FOOTPRINT_BASELINE").is_some() {
        CtxPolicy { fixed: Some(4096), kv: KvType::F16 }
    } else if std::env::var_os("FOOTPRINT_F16").is_some() {
        CtxPolicy { fixed: None, kv: KvType::F16 }
    } else {
        CtxPolicy::default()
    };
    let llm_path = model_path(&dir, ModelKind::Llm);
    let t = Instant::now();
    let mut llm = Llm::load_with(&llm_path, &system, corrections.clone(), policy)?;
    let load_ms = t.elapsed().as_millis();
    llm.warm_up();
    let cold_ready_ms = t.elapsed().as_millis();
    let fp_ready = mb();
    let n_ctx = llm.n_ctx();
    let prefix = llm.prefix_tokens();

    let mut eval = Vec::new();
    for input in EVAL_CASES {
        let c = llm.clean(input)?;
        eval.push(serde_json::json!({ "input": input, "output": c.text, "ms": c.ms, "fallback": c.fallback }));
    }
    let mut clean_ms = Vec::new();
    let mut fallbacks = 0;
    for raw in &history {
        let c = llm.clean(raw)?;
        clean_ms.push(c.ms);
        fallbacks += c.fallback.is_some() as u32;
    }
    let fp_used = mb();

    drop(llm);
    let fp_light = mb();

    // Light mode's path: reload from the (warm) page cache, as the prewarm on key-down does.
    let mut reload = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let mut l = Llm::load_with(&llm_path, &system, corrections.clone(), policy)?;
        l.warm_up();
        let ready = t.elapsed().as_millis() as u32;
        let first = l.clean(&history[0])?.ms;
        reload.push((ready, first));
        drop(l);
    }
    // The same without the warm-up pass: is a reload's first cleanup slower?
    let mut bare = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let mut l = Llm::load_with(&llm_path, &system, corrections.clone(), policy)?;
        let ready = t.elapsed().as_millis() as u32;
        let first = l.clean(&history[0])?.ms;
        bare.push((ready, first));
    }
    let fp_after_cycles = mb();
    let mut ready: Vec<u32> = reload.iter().map(|r| r.0).collect();
    let mut first: Vec<u32> = reload.iter().map(|r| r.1).collect();

    let summary = serde_json::json!({
        "n_ctx": n_ctx, "prefix_tokens": prefix,
        "footprint_mb": { "start": fp_start, "asr_only": fp_asr, "ready": fp_ready, "after_use": fp_used,
                          "light_unloaded": fp_light, "after_5_reloads": fp_after_cycles },
        "first_load_ms": load_ms, "first_ready_ms": cold_ready_ms,
        "reload_ready_ms": { "p50": pct(&mut ready, 0.5), "max": pct(&mut ready, 1.0) },
        "first_clean_after_reload_ms": { "p50": pct(&mut first, 0.5), "max": pct(&mut first, 1.0) },
        "reload_no_warmup": { "ready_ms": bare.iter().map(|b| b.0).collect::<Vec<_>>(), "first_clean_ms": bare.iter().map(|b| b.1).collect::<Vec<_>>() },
        "history_clean_ms": { "n": clean_ms.len(), "fallbacks": fallbacks, "p50": pct(&mut clean_ms.clone(), 0.5),
                              "p90": pct(&mut clean_ms.clone(), 0.9), "max": pct(&mut clean_ms, 1.0) },
    });
    println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
    if let Some(path) = out {
        let all = serde_json::json!({ "summary": summary, "eval": eval });
        std::fs::write(&path, serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}
