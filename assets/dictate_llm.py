"""Cleanup model shared by server.py and eval_cleanup.py: prompt assembly, cached prefix, validation,
corrections and learning.

Design notes (several borrowed from OpenWhispr's cleanup pipeline):
- The transcript is the user turn, wrapped in <transcript> tags with a one-line re-anchor after it,
  so the model treats dictated questions as text to clean rather than questions to answer.
- The system prompt (rules + dictionary + known mishearings) never changes between dictations, so
  its attention cache is computed once and copied per request: prompt length costs nothing per
  dictation, only output length does. rebuild() recomputes it after the user teaches a correction.
- The output is validated against the input. Anything implausible (empty, runaway, duplicated,
  truncated) falls back to the raw transcript, so a bad cleanup can never lose a dictation.
- corrections.txt holds "wrong -> right" pairs learned from the user's fixes. They are applied as
  exact, case-insensitive replacements to the transcript before the model and to its output after,
  and also listed in the prompt so the model generalizes from them.
"""

import copy
import difflib
import os
import re
from typing import Optional

import mlx.core as mx
from mlx_lm import load, stream_generate
from mlx_lm.models.cache import make_prompt_cache
from mlx_lm.sample_utils import make_sampler

DEFAULT_LLM = "mlx-community/Qwen3-4B-Instruct-2507-4bit"
FILLERS = {"um", "uh", "er", "erm", "ah", "hmm", "mm", "mhm", "like", "so", "yeah", "okay", "ok", "well", "right", "oh"}
MAX_PAIRS_IN_PROMPT = 80


# --- user files -----------------------------------------------------------------------------------
def _lines(path: Optional[str]) -> list[str]:
    if not path or not os.path.exists(path):
        return []
    out: list[str] = []
    for line in open(path, encoding="utf-8"):
        line = line.split("#", 1)[0].strip()
        if line:
            out.append(line)
    return out


def read_dictionary(path: Optional[str]) -> list[str]:
    """One term per line."""
    terms: list[str] = []
    for t in _lines(path):
        if t not in terms:
            terms.append(t)
    return terms


def read_corrections(path: Optional[str]) -> list[tuple[str, str]]:
    """One 'wrong -> right' pair per line."""
    pairs: list[tuple[str, str]] = []
    for line in _lines(path):
        if "->" not in line:
            continue
        wrong, right = (s.strip() for s in line.split("->", 1))
        if wrong and right and (wrong, right) not in pairs:
            pairs.append((wrong, right))
    return pairs


def append_unique(path: str, lines: list[str]) -> list[str]:
    """Append lines not already present (comments ignored). Returns what was added."""
    existing = set(_lines(path))
    new = [l for l in lines if l not in existing]
    if new:
        with open(path, "a", encoding="utf-8") as f:
            if os.path.getsize(path) and not open(path, encoding="utf-8").read().endswith("\n"):
                f.write("\n")
            f.write("\n".join(new) + "\n")
    return new


def apply_corrections(text: str, pairs: list[tuple[str, str]]) -> str:
    for wrong, right in pairs:
        pattern = r"(?<!\w)" + r"\s+".join(re.escape(w) for w in wrong.split()) + r"(?!\w)"
        text = re.sub(pattern, lambda _m, r=right: r, text, flags=re.IGNORECASE)
    return text


def build_system_prompt(prompt_path: str, dictionary_path: Optional[str] = None, language: str = "en",
                        corrections_path: Optional[str] = None) -> str:
    prompt = open(prompt_path, encoding="utf-8").read().strip()
    terms = read_dictionary(dictionary_path)
    if terms:
        prompt += "\n\nCustom dictionary (use these exact spellings when they appear in the text): " + ", ".join(terms)
    pairs = read_corrections(corrections_path)[-MAX_PAIRS_IN_PROMPT:]
    if pairs:
        prompt += "\n\nKnown mishearings of this speaker, fix them when they appear: " + "; ".join(f'"{w}" -> "{r}"' for w, r in pairs)
    if language == "auto":
        prompt += "\n\nWrite the output in the same language as the transcript."
    return prompt


def wrap_transcript(text: str) -> str:
    return f"<transcript>\n{text}\n</transcript>\n\nOutput only the cleaned transcript."


# --- learning from a user's fix -----------------------------------------------------------------
def _strip(token: str) -> str:
    """Remove surrounding punctuation but keep inner dots and @ ("tiran@example.com." -> "tiran@example.com")."""
    return re.sub(r"^[^\w@]+|[^\w@]+$", "", token)


def _norm(token: str) -> str:
    return _strip(token).lower()


def learn_pairs(pasted: str, corrected: str) -> list[tuple[str, str]]:
    """Word-level diff of what was pasted against what the user changed it to.
    Returns (wrong, right) phrase pairs whose letters differ; case-only edits are left to the dictionary."""
    a, b = pasted.split(), corrected.split()
    if not a or not b:
        return []
    sm = difflib.SequenceMatcher(a=[_norm(t) for t in a], b=[_norm(t) for t in b], autojunk=False)
    pairs: list[tuple[str, str]] = []
    changed = 0
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op != "replace" or i2 - i1 > 6 or j2 - j1 > 6:
            continue
        changed += i2 - i1
        wrong = _strip(" ".join(a[i1:i2]))
        right = _strip(" ".join(b[j1:j2]))
        if wrong and right and wrong.lower() != right.lower():
            pairs.append((wrong, right))
    if len(a) > 6 and changed > len(a) / 2:  # a rewrite, not a correction: nothing reliable to learn
        return []
    return pairs


def learn_terms(pasted: str, corrected: str) -> list[str]:
    """Dictionary candidates from the corrected text: emails, domains and capitalized words the
    pasted text did not already have in that spelling."""
    had = {_strip(t) for t in pasted.split()}
    terms: list[str] = []
    for tok in corrected.split():
        clean = _strip(tok)
        if not clean or clean in had or clean in terms:
            continue
        if "@" in clean or re.search(r"\w\.\w{2,}$", clean) or (clean[0].isupper() and len(clean) > 2 and not clean.isupper()):
            terms.append(clean)
    return terms


# --- output hygiene -------------------------------------------------------------------------------
def _words(text: str) -> list[str]:
    return re.findall(r"\w+", text.lower())


def sanitize(out: str) -> str:
    """Strip things a chat model adds around the text despite being told not to."""
    out = re.sub(r"<think>.*?</think>", "", out, flags=re.S)
    out = re.sub(r"</?transcript>", "", out)
    out = re.sub(r"^\s*\**(?:cleaned\s+)?(?:transcript|output)\**\s*:\s*", "", out, flags=re.I)
    fenced = re.match(r"^```[^\n]*\n(.*?)\n```$", out.strip(), flags=re.S)
    if fenced:
        out = fenced.group(1)
    out = re.sub(r"[ \t]+\n", "\n", out).strip()  # markdown's trailing double spaces
    if len(out) > 1 and out[0] == out[-1] and out[0] in "\"'“”":
        out = out[1:-1].strip()
    return out


def implausible(raw: str, out: str) -> Optional[str]:
    """Return a reason when the cleaned text cannot be a cleanup of the raw text."""
    rw, ow = _words(raw), _words(out)
    if not ow:
        return "empty"
    if len(rw) > 8 and len(ow) > 1.5 * len(rw) + 8:
        return "runaway"
    half = len(ow) // 2
    if len(ow) >= 12 and len(ow) % 2 == 0 and ow[:half] == ow[half:] and rw[:half] != rw[half:]:
        return "duplicated"
    return None


# --- the model ------------------------------------------------------------------------------------
class Cleaner:
    def __init__(self, system_prompt: str, model_id: str = DEFAULT_LLM, corrections: Optional[list[tuple[str, str]]] = None) -> None:
        self.model, self.tok = load(model_id)
        self.sampler = make_sampler(temp=0.0)
        self.corrections = corrections or []
        self.rebuild(system_prompt, self.corrections)

    def rebuild(self, system_prompt: str, corrections: Optional[list[tuple[str, str]]] = None) -> None:
        """Recompute the cached prompt prefix (about a second); used after the user teaches something."""
        self.system = system_prompt
        if corrections is not None:
            self.corrections = corrections
        probe = self._chat("x")
        head = probe.split("<|im_start|>user")[0] + "<|im_start|>user\n"
        self.sys_tokens = self.tok.encode(head)
        assert self.tok.encode(probe)[: len(self.sys_tokens)] == self.sys_tokens, "system prefix must tokenize as a prefix"
        self.cache = make_prompt_cache(self.model)
        self.model(mx.array(self.sys_tokens)[None], cache=self.cache)
        mx.eval([c.state for c in self.cache])

    def _chat(self, text: str) -> str:
        return self.tok.apply_chat_template(
            [{"role": "system", "content": self.system}, {"role": "user", "content": wrap_transcript(text)}],
            add_generation_prompt=True,
            tokenize=False,
        )

    def clean(self, raw: str) -> tuple[str, Optional[str]]:
        """Return (text, fallback_reason). fallback_reason is None when the cleanup was used."""
        raw = apply_corrections(raw, self.corrections)
        toks = self.tok.encode(self._chat(raw))[len(self.sys_tokens):]
        max_tokens = max(512, 2 * len(self.tok.encode(raw)) + 64)
        pieces: list[str] = []
        finish = None
        for r in stream_generate(self.model, self.tok, prompt=toks, max_tokens=max_tokens, sampler=self.sampler, prompt_cache=copy.deepcopy(self.cache)):
            pieces.append(r.text)
            finish = r.finish_reason
        text = sanitize("".join(pieces))
        if finish == "length":
            return raw, "truncated"
        reason = implausible(raw, text)
        if reason == "empty" and all(w in FILLERS for w in _words(raw)):
            return "", None  # filler-only dictation: nothing worth pasting
        if reason:
            return raw, reason
        return apply_corrections(text, self.corrections), None
