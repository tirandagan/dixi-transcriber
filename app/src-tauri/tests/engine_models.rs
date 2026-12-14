//! Needs the real models in ~/voice-dictate/models:  cargo test --release --test engine_models -- --ignored --nocapture

use std::sync::mpsc::channel;

use dixi_lib::cleanup::EVAL_CASES;
use dixi_lib::engine::{start_engine, EngineMsg};
use dixi_lib::settings::Settings;
use dixi_lib::store::Store;

#[test]
#[ignore]
fn eval_cases_clean_with_the_real_model() {
    let (status_tx, _status_rx) = channel();
    let engine = start_engine(Store::default_dir(), Settings::default(), status_tx);
    let (reply, rx) = oneshot::channel();
    let (progress, prog_rx) = channel();
    engine.send(EngineMsg::Eval { reply, progress });
    let cases = rx.recv().expect("engine alive").expect("eval ran");
    assert_eq!(prog_rx.try_iter().count(), EVAL_CASES.len(), "one progress event per case");
    assert_eq!(cases.len(), EVAL_CASES.len());
    for c in &cases {
        println!("{} ms  {:?} -> {:?} {:?}", c.ms, c.input, c.output, c.fallback);
        assert!(c.fallback.is_none(), "fell back on {:?}", c.input);
    }
    let out = |input: &str| cases.iter().find(|c| c.input == input).unwrap().output.clone();
    assert_eq!(out("um uh"), "", "filler-only dictation pastes nothing");
    assert!(!out("what's the capital of france").to_lowercase().contains("paris"), "questions are cleaned, not answered");
    engine.shutdown();
    assert!(out("I wanted to take three of them no I meant two of them").contains("two"));
}
