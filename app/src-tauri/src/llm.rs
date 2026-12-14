//! The cleanup model: Qwen3-4B-Instruct via llama-cpp-2, with the ChatML system block decoded once
//! into the KV cache and reused for every dictation (only the user turn and the output cost time).

use std::num::NonZeroU32;
use std::path::Path;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;

use crate::cleanup::{apply_corrections, implausible, is_filler_only, sanitize, wrap_transcript};

const N_CTX: u32 = 4096;

/// Backend + weights. Owned by the engine thread; `Cleaner` borrows it.
pub struct LlmModel {
    backend: LlamaBackend,
    model: LlamaModel,
}

impl LlmModel {
    pub fn load(path: &Path) -> Result<LlmModel, String> {
        let mut backend = LlamaBackend::init().map_err(|e| format!("llama backend: {e}"))?;
        backend.void_logs();
        let params = LlamaModelParams::default().with_n_gpu_layers(1000);
        let model = LlamaModel::load_from_file(&backend, path, &params).map_err(|e| format!("LLM model: {e}"))?;
        Ok(LlmModel { backend, model })
    }
}

pub struct Cleaner<'m> {
    model: &'m LlamaModel,
    ctx: LlamaContext<'m>,
    batch: LlamaBatch<'static>,
    prefix_len: i32,
    corrections: Vec<(String, String)>,
}

pub struct Cleaned {
    pub text: String,
    pub fallback: Option<String>,
    pub ms: u32,
}

impl<'m> Cleaner<'m> {
    pub fn new(m: &'m LlmModel, system_prompt: &str, corrections: Vec<(String, String)>) -> Result<Cleaner<'m>, String> {
        let params = LlamaContextParams::default().with_n_ctx(NonZeroU32::new(N_CTX)).with_n_batch(N_CTX);
        let ctx = m.model.new_context(&m.backend, params).map_err(|e| format!("LLM context: {e}"))?;
        let mut c = Cleaner { model: &m.model, ctx, batch: LlamaBatch::new(N_CTX as usize, 1), prefix_len: 0, corrections };
        c.rebuild(system_prompt, None)?;
        Ok(c)
    }

    pub fn prefix_tokens(&self) -> i32 {
        self.prefix_len
    }

    /// Recompute the cached system prefix in place (no model reload).
    pub fn rebuild(&mut self, system_prompt: &str, corrections: Option<Vec<(String, String)>>) -> Result<(), String> {
        if let Some(c) = corrections {
            self.corrections = c;
        }
        let prefix = format!("<|im_start|>system\n{}<|im_end|>\n", system_prompt.trim());
        let toks = self.model.vocab().tokenize(prefix.as_bytes(), false, true);
        if toks.len() as u32 >= N_CTX / 2 {
            return Err(format!("system prompt is {} tokens; keep it under {}", toks.len(), N_CTX / 2));
        }
        self.ctx.clear_kv_cache();
        self.batch.clear();
        for (i, tok) in toks.iter().enumerate() {
            self.batch.add(*tok, i as i32, &[0], false).map_err(|e| e.to_string())?;
        }
        self.ctx.decode(&mut self.batch).map_err(|e| format!("prefix decode: {e}"))?;
        self.prefix_len = toks.len() as i32;
        Ok(())
    }

    /// Greedy generation after the cached prefix. Returns (text, truncated).
    fn generate(&mut self, raw: &str) -> Result<(String, bool), String> {
        let model = self.model;
        self.ctx
            .clear_kv_cache_seq(Some(0), Some(self.prefix_len as u32), None)
            .map_err(|e| format!("kv cache: {e}"))?;
        let user = format!("<|im_start|>user\n{}<|im_end|>\n<|im_start|>assistant\n", wrap_transcript(raw));
        let toks = model.vocab().tokenize(user.as_bytes(), false, true);
        let max_tokens = 512.max(2 * model.vocab().tokenize(raw.as_bytes(), false, false).len() + 64) as i32;
        let mut n_cur = self.prefix_len + toks.len() as i32;
        if n_cur + 8 >= N_CTX as i32 {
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
            if n_cur + 1 >= N_CTX as i32 {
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
