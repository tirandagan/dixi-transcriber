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

use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use crate::cleanup::{apply_corrections, implausible, is_filler_only, sanitize, wrap_transcript};

/// The largest context ever allocated (the size every dictation used to get).
pub const MAX_CTX: u32 = 4096;
/// Room after the system prefix for the user turn and the answer.
pub const TRANSCRIPT_BUDGET: u32 = 1536;
const CTX_STEP: u32 = 256;

/// Context size for a prefix of `prefix` tokens and a job needing `need` tokens after it: at least
/// the standing budget, rounded up to a step, never above `MAX_CTX`.
pub fn ctx_size(prefix: u32, need: u32) -> u32 {
    (prefix + need.max(TRANSCRIPT_BUDGET)).div_ceil(CTX_STEP).saturating_mul(CTX_STEP).min(MAX_CTX)
}

/// Tokens a cleanup of `raw_tokens` may write: room for a full rewrite plus slack, at least 512.
fn max_output(raw_tokens: usize) -> usize {
    512.max(2 * raw_tokens + 64)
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

impl LlmModel {
    pub fn load(path: &Path) -> Result<LlmModel, String> {
        let params = LlamaModelParams::default().with_n_gpu_layers(1000);
        let model = LlamaModel::load_from_file(backend()?, path, &params).map_err(|e| format!("LLM model: {e}"))?;
        Ok(LlmModel { model })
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

    /// Greedy generation after the cached prefix. Returns (text, truncated).
    fn generate(&mut self, raw: &str) -> Result<(String, bool), String> {
        let model = self.model;
        let user = format!("<|im_start|>user\n{}<|im_end|>\n<|im_start|>assistant\n", wrap_transcript(raw));
        let toks = model.vocab().tokenize(user.as_bytes(), false, true);
        let max_tokens = max_output(model.vocab().tokenize(raw.as_bytes(), false, false).len());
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
            return Ok((String::new(), true));
        }
        self.batch.clear();
        let last = toks.len() - 1;
        for (i, tok) in toks.iter().enumerate() {
            self.batch.add(*tok, self.prefix_len + i as i32, &[0], i == last).map_err(|e| e.to_string())?;
        }
        self.ctx.decode(&mut self.batch).map_err(|e| format!("decode: {e}"))?;
        let mut sampler = LlamaSampler::greedy();
        let mut out: Vec<u8> = Vec::new();
        for _ in 0..max_tokens {
            let token = sampler.sample(&self.ctx, self.batch.n_tokens() - 1);
            sampler.accept(token);
            if model.vocab().is_eog(token) {
                return Ok((String::from_utf8_lossy(&out).into_owned(), false));
            }
            out.extend(model.vocab().token_to_piece(token, true, None));
            if n_cur + 1 >= n_ctx {
                break;
            }
            self.batch.clear();
            self.batch.add(token, n_cur, &[0], true).map_err(|e| e.to_string())?;
            n_cur += 1;
            self.ctx.decode(&mut self.batch).map_err(|e| format!("decode: {e}"))?;
        }
        Ok((String::from_utf8_lossy(&out).into_owned(), true))
    }

    /// Port of `Cleaner.clean`: corrections before, validate, fall back to the corrected raw text
    /// when the output is implausible, corrections after.
    pub fn clean(&mut self, raw: &str) -> Result<Cleaned, String> {
        let t = std::time::Instant::now();
        let raw = apply_corrections(raw, &self.corrections);
        let (out, truncated) = self.generate(&raw)?;
        let ms = || t.elapsed().as_millis() as u32;
        let text = sanitize(&out);
        if truncated {
            return Ok(Cleaned { text: raw, fallback: Some("truncated".into()), ms: ms() });
        }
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
        let model = Box::new(LlmModel::load(path)?);
        // SAFETY: the box gives the weights a stable address that moving `Llm` does not change, and
        // field order drops `cleaner` (the sole borrower) before `model`.
        let weights: &'static LlmModel = unsafe { &*(model.as_ref() as *const LlmModel) };
        let cleaner = Cleaner::with_policy(weights, system_prompt, corrections, policy)?;
        Ok(Llm { cleaner, _model: model })
    }

    /// One throwaway cleanup: the first Metal run compiles shaders, so pay that now.
    pub fn warm_up(&mut self) {
        let _ = self.cleaner.clean("Okay, warm up.");
    }

    pub fn clean(&mut self, raw: &str) -> Result<Cleaned, String> {
        self.cleaner.clean(raw)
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
    fn context_is_sized_from_the_prefix() {
        // a 458-token prompt (the default) gets prefix + budget, rounded up to 256
        assert_eq!(ctx_size(458, 0), 2048);
        // the longest dictation in history fits in the standing budget
        assert_eq!(ctx_size(458, 110 + 20 + max_output(110) as u32), 2048);
        // a prompt grown by learned words and corrections gets more room
        assert_eq!(ctx_size(900, 0), 2560);
        // a long dictation grows the context, never past the old size
        assert_eq!(ctx_size(458, 2000), 2560);
        assert_eq!(ctx_size(1500, 4000), MAX_CTX);
        // exact multiples are not rounded up
        assert_eq!(ctx_size(512, 0), 2048);
    }

    #[test]
    fn output_room_scales_with_the_input() {
        assert_eq!(max_output(10), 512);
        assert_eq!(max_output(400), 864);
    }
}
