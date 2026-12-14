//! The cleanup model: Qwen3-4B-Instruct via llama-cpp-2, with the ChatML system block decoded once
//! into the KV cache and reused for every dictation (only the user turn and the output cost time).
//!
//! The KV cache is sized to real use, not to the model's window: the system prefix plus
//! `TRANSCRIPT_BUDGET` tokens (a 440-character dictation, the longest in a month of history, is about
//! 110 tokens in and as many out), stored as q8_0. A dictation that would not fit grows the context
//! up to `MAX_CTX` before it is cleaned, so nothing is cut short that fitted before.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use crate::cleanup::{apply_corrections, cut_repeat, implausible, is_filler_only, repeats_context, sanitize, wrap_continuation, wrap_transcript};
use crate::engine::{Backend, Placement};

/// The largest context ever allocated (the size every dictation used to get).
pub const MAX_CTX: u32 = 4096;
/// Room after the system prefix for the user turn and the answer.
pub const TRANSCRIPT_BUDGET: u32 = 1536;
const CTX_STEP: u32 = 256;

/// Most tokens the model may write for a transcript of `raw_tokens` tokens. Cleanup shortens text,
/// so twice the input plus room for punctuation and a list's line breaks is plenty; a model that
/// loops stops here instead of running on (a one-word dictation used to allow 512 tokens).
pub fn max_new_tokens(raw_tokens: usize) -> usize {
    2 * raw_tokens + 64
}

/// Why generation stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The model ended its turn.
    Done,
    /// Out of tokens (budget or context).
    Tokens,
    /// Past the deadline.
    Time,
}

/// Context size for a prefix of `prefix` tokens and a job needing `need` tokens after it: at least
/// the standing budget, rounded up to a step, never above `MAX_CTX`.
pub fn ctx_size(prefix: u32, need: u32) -> u32 {
    (prefix + need.max(TRANSCRIPT_BUDGET)).div_ceil(CTX_STEP).saturating_mul(CTX_STEP).min(MAX_CTX)
}

/// How the KV cache is stored. `F16` with `fixed: Some(4096)` is the layout before sizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KvType { F16, Q8_0 }

#[derive(Clone, Copy, Debug)]
pub struct CtxPolicy {
    /// A fixed context size instead of one sized from the prefix.
    pub fixed: Option<u32>,
    pub kv: KvType,
}

impl Default for CtxPolicy {
    fn default() -> Self {
        CtxPolicy { fixed: None, kv: KvType::Q8_0 }
    }
}

/// The llama backend is process-wide and may be initialised only once; it lives until exit so the
/// weights can be dropped and loaded again (Light mode).
fn backend() -> Result<&'static LlamaBackend, String> {
    static BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
    BACKEND
        .get_or_init(|| {
            let mut b = LlamaBackend::init().map_err(|e| format!("llama backend: {e}"))?;
            b.void_logs();
            Ok(b)
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// The weights. `Cleaner` borrows them.
pub struct LlmModel {
    model: LlamaModel,
}

/// Layers to offload: all of them on a GPU backend (Qwen3-4B has 36; more is clamped), none on the
/// processor.
pub fn n_gpu_layers(on: Backend) -> u32 {
    match on {
        Backend::Cpu => 0,
        Backend::Metal | Backend::Cuda | Backend::Vulkan => 1000,
    }
}

impl LlmModel {
    /// The weights on this build's GPU (or the processor in a CPU build).
    pub fn load(path: &Path) -> Result<LlmModel, String> {
        LlmModel::load_on(path, Backend::built().unwrap_or(Backend::Cpu)).map(|(m, _)| m)
    }

    /// The weights on `on`, and where they actually went: a GPU build whose GPU did not register a
    /// device (no driver, no card) loads on the processor without an error, and that is reported.
    pub fn load_on(path: &Path, on: Backend) -> Result<(LlmModel, Placement), String> {
        let be = backend()?;
        let params = LlamaModelParams::default().with_n_gpu_layers(n_gpu_layers(on));
        let model = LlamaModel::load_from_file(be, path, &params).map_err(|e| format!("LLM model: {e}"))?;
        Ok((LlmModel { model }, placement(on)))
    }
}

/// Where llama put the weights when `on` was asked for: the first GPU device ggml registered, or the
/// processor (with the reason when a GPU was asked for).
fn placement(on: Backend) -> Placement {
    use llama_cpp_2::{list_llama_ggml_backend_devices, LlamaBackendDeviceType as T};
    let devices = list_llama_ggml_backend_devices();
    let cpu = || devices.iter().find(|d| d.device_type == T::Cpu).map_or("CPU".to_string(), |d| d.description.clone());
    if on == Backend::Cpu {
        return Placement { backend: Backend::Cpu, device: cpu(), fallback: None };
    }
    match devices.iter().find(|d| matches!(d.device_type, T::Gpu | T::IntegratedGpu)) {
        Some(d) => Placement { backend: on, device: d.description.clone(), fallback: None },
        None => Placement { backend: Backend::Cpu, device: cpu(), fallback: Some(format!("no {} device found", on.label())) },
    }
}

pub struct Cleaner<'m> {
    model: &'m LlamaModel,
    ctx: LlamaContext<'m>,
    batch: LlamaBatch<'static>,
    policy: CtxPolicy,
    prefix: Vec<LlamaToken>,
    prefix_len: i32,
    corrections: Vec<(String, String)>,
}

pub struct Cleaned {
    pub text: String,
    pub fallback: Option<String>,
    pub ms: u32,
}

fn new_ctx<'m>(model: &'m LlamaModel, n_ctx: u32, kv: KvType) -> Result<LlamaContext<'m>, String> {
    let params = LlamaContextParams::default().with_n_ctx(NonZeroU32::new(n_ctx)).with_n_batch(n_ctx);
    let params = match kv {
        KvType::F16 => params,
        KvType::Q8_0 => params.with_type_k(KvCacheType::Q8_0).with_type_v(KvCacheType::Q8_0),
    };
    model.new_context(backend()?, params).map_err(|e| format!("LLM context: {e}"))
}

impl<'m> Cleaner<'m> {
    pub fn new(m: &'m LlmModel, system_prompt: &str, corrections: Vec<(String, String)>) -> Result<Cleaner<'m>, String> {
        Cleaner::with_policy(m, system_prompt, corrections, CtxPolicy::default())
    }

    pub fn with_policy(m: &'m LlmModel, system_prompt: &str, corrections: Vec<(String, String)>, policy: CtxPolicy) -> Result<Cleaner<'m>, String> {
        let prefix = tokenize_prefix(&m.model, system_prompt)?;
        let n_ctx = policy.fixed.unwrap_or_else(|| ctx_size(prefix.len() as u32, 0));
        let ctx = match new_ctx(&m.model, n_ctx, policy.kv) {
            Ok(ctx) => ctx,
            // a backend without quantized-cache support: keep working at full precision
            Err(e) if policy.kv != KvType::F16 => {
                log::warn!("llm: {e} with a q8_0 cache; using f16");
                new_ctx(&m.model, n_ctx, KvType::F16)?
            }
            Err(e) => return Err(e),
        };
        let mut c = Cleaner {
            model: &m.model,
            ctx,
            batch: LlamaBatch::new(n_ctx as usize, 1),
            policy,
            prefix,
            prefix_len: 0,
            corrections,
        };
        c.decode_prefix()?;
        Ok(c)
    }

    pub fn prefix_tokens(&self) -> i32 {
        self.prefix_len
    }

    pub fn n_ctx(&self) -> u32 {
        self.ctx.n_ctx()
    }

    /// Recompute the cached system prefix in place (no model reload); a prefix that has outgrown
    /// the context gets a larger one.
    pub fn rebuild(&mut self, system_prompt: &str, corrections: Option<Vec<(String, String)>>) -> Result<(), String> {
        if let Some(c) = corrections {
            self.corrections = c;
        }
        self.prefix = tokenize_prefix(self.model, system_prompt)?;
        let want = ctx_size(self.prefix.len() as u32, 0);
        if self.policy.fixed.is_none() && want > self.n_ctx() {
            self.resize(want)?;
        }
        self.decode_prefix()
    }

    /// A new, larger context. The caller decodes the prefix into it.
    fn resize(&mut self, n_ctx: u32) -> Result<(), String> {
        self.ctx = match new_ctx(self.model, n_ctx, self.policy.kv) {
            Ok(ctx) => ctx,
            Err(_) if self.policy.kv != KvType::F16 => new_ctx(self.model, n_ctx, KvType::F16)?,
            Err(e) => return Err(e),
        };
        self.batch = LlamaBatch::new(n_ctx as usize, 1);
        log::info!("llm: context grown to {n_ctx} tokens");
        Ok(())
    }

    fn decode_prefix(&mut self) -> Result<(), String> {
        self.ctx.clear_kv_cache();
        self.batch.clear();
        for (i, tok) in self.prefix.iter().enumerate() {
            self.batch.add(*tok, i as i32, &[0], false).map_err(|e| e.to_string())?;
        }
        self.ctx.decode(&mut self.batch).map_err(|e| format!("prefix decode: {e}"))?;
        self.prefix_len = self.prefix.len() as i32;
        Ok(())
    }

    /// Greedy generation after the cached prefix, until the model ends its turn, the token budget
    /// runs out or `deadline` passes (checked before every token).
    /// `previous`: the dictation this one continues; it goes in the user turn, after the cached
    /// prefix, so the prefix stays valid.
    fn generate(&mut self, raw: &str, previous: Option<&str>, deadline: Option<Instant>) -> Result<(String, Stop), String> {
        let model = self.model;
        let turn = match previous {
            Some(prev) => wrap_continuation(raw, prev),
            None => wrap_transcript(raw),
        };
        let user = format!("<|im_start|>user\n{turn}<|im_end|>\n<|im_start|>assistant\n");
        let toks = model.vocab().tokenize(user.as_bytes(), false, true);
        let max_tokens = max_new_tokens(model.vocab().tokenize(raw.as_bytes(), false, false).len());
        let need = (toks.len() + max_tokens) as u32;
        if self.policy.fixed.is_none() && self.prefix_len as u32 + need > self.n_ctx() && self.n_ctx() < MAX_CTX {
            self.resize(ctx_size(self.prefix_len as u32, need))?;
            self.decode_prefix()?;
        }
        let n_ctx = self.n_ctx() as i32;
        self.ctx
            .clear_kv_cache_seq(Some(0), Some(self.prefix_len as u32), None)
            .map_err(|e| format!("kv cache: {e}"))?;
        let mut n_cur = self.prefix_len + toks.len() as i32;
        if n_cur + 8 >= n_ctx {
            return Ok((String::new(), Stop::Tokens));
        }
        self.batch.clear();
        let last = toks.len() - 1;
        for (i, tok) in toks.iter().enumerate() {
            self.batch.add(*tok, self.prefix_len + i as i32, &[0], i == last).map_err(|e| e.to_string())?;
        }
        self.ctx.decode(&mut self.batch).map_err(|e| format!("decode: {e}"))?;
        let mut sampler = LlamaSampler::greedy();
        let mut out: Vec<u8> = Vec::new();
        let text = |out: &[u8]| String::from_utf8_lossy(out).into_owned();
        for _ in 0..max_tokens {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok((text(&out), Stop::Time));
            }
            let token = sampler.sample(&self.ctx, self.batch.n_tokens() - 1);
            sampler.accept(token);
            if model.vocab().is_eog(token) {
                return Ok((text(&out), Stop::Done));
            }
            out.extend(model.vocab().token_to_piece(token, true, None));
            // writing the previous text out again: stop now, `clean_after` keeps what came first
            if previous.is_some_and(|p| repeats_context(p, raw, &text(&out))) {
                return Ok((text(&out), Stop::Done));
            }
            if n_cur + 1 >= n_ctx {
                break;
            }
            self.batch.clear();
            self.batch.add(token, n_cur, &[0], true).map_err(|e| e.to_string())?;
            n_cur += 1;
            self.ctx.decode(&mut self.batch).map_err(|e| format!("decode: {e}"))?;
        }
        Ok((text(&out), Stop::Tokens))
    }

    /// Port of `Cleaner.clean`: corrections before, validate, fall back to the corrected raw text
    /// when the output is implausible, corrections after. No time limit.
    pub fn clean(&mut self, raw: &str) -> Result<Cleaned, String> {
        self.clean_by(raw, None)
    }

    /// `clean` with a deadline: past it, the corrected raw text comes back with fallback "slow".
    pub fn clean_by(&mut self, raw: &str, deadline: Option<Instant>) -> Result<Cleaned, String> {
        self.clean_after(raw, None, deadline)
    }

    /// `clean_by` for a dictation that continues `previous` (see `cleanup::wrap_continuation`).
    /// An output that writes the previous text out again falls back with "repeated-context".
    pub fn clean_after(&mut self, raw: &str, previous: Option<&str>, deadline: Option<Instant>) -> Result<Cleaned, String> {
        let t = Instant::now();
        let raw = apply_corrections(raw, &self.corrections);
        let (out, stop) = self.generate(&raw, previous, deadline)?;
        let ms = || t.elapsed().as_millis() as u32;
        let text = sanitize(&out);
        match stop {
            Stop::Done => {}
            Stop::Tokens => return Ok(Cleaned { text: raw, fallback: Some("truncated".into()), ms: ms() }),
            Stop::Time => return Ok(Cleaned { text: raw, fallback: Some("slow".into()), ms: ms() }),
        }
        let text = match previous {
            Some(p) if repeats_context(p, &raw, &text) => match cut_repeat(p, &raw, &text) {
                Some(kept) => kept,
                None => return Ok(Cleaned { text: raw, fallback: Some("repeated-context".into()), ms: ms() }),
            },
            _ => text,
        };
        let reason = implausible(&raw, &text);
        if reason == Some("empty") && is_filler_only(&raw) {
            return Ok(Cleaned { text: String::new(), fallback: None, ms: ms() }); // filler-only dictation
        }
        if let Some(r) = reason {
            return Ok(Cleaned { text: raw, fallback: Some(r.into()), ms: ms() });
        }
        Ok(Cleaned { text: apply_corrections(&text, &self.corrections), fallback: None, ms: ms() })
    }
}

fn tokenize_prefix(model: &LlamaModel, system_prompt: &str) -> Result<Vec<LlamaToken>, String> {
    let prefix = format!("<|im_start|>system\n{}<|im_end|>\n", system_prompt.trim());
    let toks = model.vocab().tokenize(prefix.as_bytes(), false, true);
    if toks.len() as u32 >= MAX_CTX / 2 {
        return Err(format!("system prompt is {} tokens; keep it under {}", toks.len(), MAX_CTX / 2));
    }
    Ok(toks)
}

/// Weights and a ready cleaner as one value, so the pair can be built on a loader thread and handed
/// to the engine (Light mode's prewarm) and dropped as one when idle.
pub struct Llm {
    /// Borrows `_model`; declared first so it is dropped first.
    cleaner: Cleaner<'static>,
    _model: Box<LlmModel>,
}

// SAFETY: a llama context has no thread affinity; it is only ever used by one thread at a time
// (built on the loader thread, then moved whole to the engine thread, which alone uses it).
unsafe impl Send for Llm {}

impl Llm {
    pub fn load(path: &Path, system_prompt: &str, corrections: Vec<(String, String)>) -> Result<Llm, String> {
        Llm::load_with(path, system_prompt, corrections, CtxPolicy::default())
    }

    pub fn load_with(path: &Path, system_prompt: &str, corrections: Vec<(String, String)>, policy: CtxPolicy) -> Result<Llm, String> {
        Llm::load_on(path, system_prompt, corrections, policy, Backend::built().unwrap_or(Backend::Cpu)).map(|(l, _)| l)
    }

    /// Weights, context and cached prefix on `on`. Building the context and decoding the prefix is
    /// the first real work on the device, so a GPU that cannot hold the model fails here, not on the
    /// first dictation.
    pub fn load_on(path: &Path, system_prompt: &str, corrections: Vec<(String, String)>, policy: CtxPolicy, on: Backend) -> Result<(Llm, Placement), String> {
        let (model, placement) = LlmModel::load_on(path, on)?;
        let model = Box::new(model);
        // SAFETY: the box gives the weights a stable address that moving `Llm` does not change, and
        // field order drops `cleaner` (the sole borrower) before `model`.
        let weights: &'static LlmModel = unsafe { &*(model.as_ref() as *const LlmModel) };
        let cleaner = Cleaner::with_policy(weights, system_prompt, corrections, policy)?;
        Ok((Llm { cleaner, _model: model }, placement))
    }

    /// One throwaway cleanup: the first Metal run compiles shaders, so pay that now.
    pub fn warm_up(&mut self) {
        let _ = self.cleaner.clean("Okay, warm up.");
    }

    pub fn clean(&mut self, raw: &str) -> Result<Cleaned, String> {
        self.cleaner.clean(raw)
    }

    pub fn clean_by(&mut self, raw: &str, deadline: Option<Instant>) -> Result<Cleaned, String> {
        self.cleaner.clean_by(raw, deadline)
    }

    pub fn clean_after(&mut self, raw: &str, previous: Option<&str>, deadline: Option<Instant>) -> Result<Cleaned, String> {
        self.cleaner.clean_after(raw, previous, deadline)
    }

    pub fn rebuild(&mut self, system_prompt: &str, corrections: Option<Vec<(String, String)>>) -> Result<(), String> {
        self.cleaner.rebuild(system_prompt, corrections)
    }

    pub fn prefix_tokens(&self) -> i32 {
        self.cleaner.prefix_tokens()
    }

    pub fn n_ctx(&self) -> u32 {
        self.cleaner.n_ctx()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_goes_to_a_gpu_and_none_to_the_processor() {
        assert_eq!(n_gpu_layers(Backend::Cpu), 0);
        for gpu in [Backend::Metal, Backend::Cuda, Backend::Vulkan] {
            assert!(n_gpu_layers(gpu) >= 37, "{gpu:?} keeps a layer on the processor");
        }
    }

    #[test]
    fn token_budget_follows_the_input() {
        // "Yeah." no longer gets 512 tokens to loop in.
        assert_eq!(max_new_tokens(2), 68);
        assert_eq!(max_new_tokens(100), 264);
        assert!(max_new_tokens(0) > 0);
    }

    #[test]
    fn context_is_sized_from_the_prefix() {
        // a 458-token prompt (the default) gets prefix + budget, rounded up to 256
        assert_eq!(ctx_size(458, 0), 2048);
        // the longest dictation in history fits in the standing budget
        assert_eq!(ctx_size(458, 110 + 20 + max_new_tokens(110) as u32), 2048);
        // a prompt grown by learned words and corrections gets more room
        assert_eq!(ctx_size(900, 0), 2560);
        // a long dictation grows the context, never past the old size
        assert_eq!(ctx_size(458, 2000), 2560);
        assert_eq!(ctx_size(1500, 4000), MAX_CTX);
        // exact multiples are not rounded up
        assert_eq!(ctx_size(512, 0), 2048);
    }
}
