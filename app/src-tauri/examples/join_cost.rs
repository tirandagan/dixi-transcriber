//! What the continuation context costs the cleanup, measured in this process (nothing is written
//! under ~/voice-dictate; the model and rule files are only read):
//! `cargo run --release --example join_cost -- [rounds]`.
//!
//! Cleans every continuation eval case, and every pair of real dictations in history.jsonl made
//! within the join window, once on its own and once with the previous dictation as context,
//! alternating, `rounds` times (default 5). `JOIN_COST_DEFAULT=1` uses the shipped prompt. Prints each output and the median clean_ms of both.

use std::time::Instant;

use dixi_lib::cleanup::{build_system_prompt, parse_corrections, parse_dictionary, CONTINUATION_CASES, DEFAULT_PROMPT};
use dixi_lib::llm::Llm;
use dixi_lib::models::{model_path, ModelKind};
use dixi_lib::settings::JOIN_SECONDS;
use dixi_lib::store::Store;

fn median(v: &mut [u32]) -> u32 {
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

fn main() -> Result<(), String> {
    let rounds: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    let dir = Store::default_dir();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
    // JOIN_COST_DEFAULT=1: the shipped prompt instead of the user's cleanup_prompt.md
    let own = if std::env::var_os("JOIN_COST_DEFAULT").is_some() { String::new() } else { read("cleanup_prompt.md") };
    let prompt = Some(own).filter(|p| !p.trim().is_empty()).unwrap_or_else(|| DEFAULT_PROMPT.to_string());
    let corrections = parse_corrections(&read("corrections.txt"));
    let system = build_system_prompt(&prompt, &parse_dictionary(&read("dictionary.txt")), &corrections, "en");

    // (previous cleaned text, raw transcript) of dictations made within the window of the last one
    let lines: Vec<serde_json::Value> = read("history.jsonl")
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["mode"] != "learn")
        .collect();
    let at = |v: &serde_json::Value| v["ts"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
    let mut pairs: Vec<(String, String)> = Vec::new();
    for w in lines.windows(2) {
        let (Some(a), Some(b)) = (at(&w[0]), at(&w[1])) else { continue };
        let (Some(prev), Some(raw)) = (w[0]["text"].as_str(), w[1]["raw"].as_str()) else { continue };
        // ts is written when a dictation is pasted, so the gap is pause + the next recording
        let gap = (b - a).num_seconds();
        if (0..=JOIN_SECONDS as i64).contains(&gap) && !prev.trim().is_empty() && !raw.trim().is_empty() {
            pairs.push((prev.to_string(), raw.to_string()));
        }
    }
    let mut cases: Vec<(String, String, &str)> =
        CONTINUATION_CASES.iter().filter_map(|(p, r)| p.map(|p| (p.to_string(), r.to_string(), "eval"))).collect();
    cases.extend(pairs.into_iter().map(|(p, r)| (p, r, "history")));

    let t = Instant::now();
    let mut llm = Llm::load(&model_path(&dir, ModelKind::Llm), &system, corrections)?;
    llm.warm_up();
    println!("model ready in {} ms; {} cases ({} eval), {rounds} rounds", t.elapsed().as_millis(), cases.len(), cases.iter().filter(|c| c.2 == "eval").count());

    let (mut alone_all, mut joined_all) = (Vec::new(), Vec::new());
    let (mut alone_eval, mut joined_eval) = (Vec::new(), Vec::new());
    for (prev, raw, kind) in &cases {
        let (mut alone, mut joined) = (Vec::new(), Vec::new());
        let (mut out_alone, mut out_joined) = (String::new(), String::new());
        for _ in 0..rounds {
            let a = llm.clean_after(raw, None, None)?;
            let j = llm.clean_after(raw, Some(prev), None)?;
            alone.push(a.ms);
            joined.push(j.ms);
            out_alone = format!("{}{}", a.text, a.fallback.map(|f| format!("  [fallback: {f}]")).unwrap_or_default());
            out_joined = format!("{}{}", j.text, j.fallback.map(|f| format!("  [fallback: {f}]")).unwrap_or_default());
        }
        let (ma, mj) = (median(&mut alone), median(&mut joined));
        println!("\n[{kind}] previous: {prev:?}\n  raw:    {raw:?}\n  alone:  {ma:>4} ms  {out_alone:?}\n  joined: {mj:>4} ms  {out_joined:?}");
        alone_all.push(ma);
        joined_all.push(mj);
        if *kind == "eval" {
            alone_eval.push(ma);
            joined_eval.push(mj);
        }
    }
    let delta = |a: &mut Vec<u32>, j: &mut Vec<u32>| {
        let d: Vec<i64> = a.iter().zip(j.iter()).map(|(a, j)| *j as i64 - *a as i64).collect();
        let mean = if d.is_empty() { 0 } else { d.iter().sum::<i64>() / d.len() as i64 };
        format!("median alone {} ms, joined {} ms, mean added {mean} ms", median(a), median(j))
    };
    println!("\neval cases: {}", delta(&mut alone_eval, &mut joined_eval));
    println!("all cases:  {}", delta(&mut alone_all, &mut joined_all));
    Ok(())
}
