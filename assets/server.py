"""Local dictation server: Cohere Transcribe 2 Nano (speech-to-text) + Qwen3 4B via MLX (cleanup).

POST /transcribe        body: absolute path to a 16 kHz mono WAV  ->  cleaned transcript
POST /transcribe?raw=1  same, but skip the LLM cleanup
POST /learn             body: JSON {"pasted": "...", "corrected": "..."} -> learns the differences
POST /reload            re-read cleanup_prompt.txt, dictionary.txt and corrections.txt
GET  /health            -> "ok" once the models are loaded

Files next to this script: cleanup_prompt.txt (rules), dictionary.txt (your spellings),
corrections.txt ("wrong -> right" pairs, learned or hand-written), history.jsonl (every dictation).
"""

import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock
from urllib.parse import parse_qs, urlparse

import torch
from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from dictate_llm import (  # noqa: E402
    DEFAULT_LLM, Cleaner, append_unique, apply_corrections, build_system_prompt, learn_pairs, learn_terms, read_corrections,
)

ASR_ID = "CohereLabs/cohere-transcribe-2.0-nano"
LLM_ID = os.environ.get("DICTATE_LLM", DEFAULT_LLM)
PORT = int(os.environ.get("DICTATE_PORT", "8765"))
LANGUAGE = os.environ.get("DICTATE_LANGUAGE", "en")  # "auto" -> detect
MODE = os.environ.get("DICTATE_MODE", "clean")  # "clean" drops "uh", repeats
CLEANUP = os.environ.get("DICTATE_CLEANUP", "1") == "1"
PROMPT_FILE = os.path.join(HERE, "cleanup_prompt.txt")
DICTIONARY = os.path.join(HERE, "dictionary.txt")
CORRECTIONS = os.path.join(HERE, "corrections.txt")
HISTORY = os.path.join(HERE, "history.jsonl")

lock = Lock()
for f in (DICTIONARY, CORRECTIONS):
    if not os.path.exists(f):
        open(f, "a", encoding="utf-8").close()

# --- speech to text -------------------------------------------------------------------------
device = "mps" if torch.backends.mps.is_available() else "cpu"
print(f"Loading {ASR_ID} on {device}...", flush=True)
processor = AutoProcessor.from_pretrained(ASR_ID)
asr = AutoModelForSpeechSeq2Seq.from_pretrained(ASR_ID, dtype=torch.float16 if device == "mps" else torch.float32).to(device)
asr.eval()


def transcribe(path: str) -> str:
    language = None if LANGUAGE == "auto" else LANGUAGE
    with torch.inference_mode():
        inputs = processor.apply_transcription_request(path, language=language, transcript_mode=MODE)
        inputs = inputs.to(asr.device, dtype=asr.dtype)
        outputs = asr.generate(**inputs)
        return processor.decode(outputs, skip_special_tokens=True, audio_chunk_index=inputs["audio_chunk_index"])[0].strip()


# --- cleanup LLM ----------------------------------------------------------------------------
cleaner = None
corrections = read_corrections(CORRECTIONS)


def system_prompt() -> str:
    return build_system_prompt(PROMPT_FILE, DICTIONARY, LANGUAGE, CORRECTIONS)


def reload_prompt() -> dict:
    global corrections
    corrections = read_corrections(CORRECTIONS)
    if cleaner:
        cleaner.rebuild(system_prompt(), corrections)
    return {"prompt_tokens": len(cleaner.sys_tokens) if cleaner else 0, "corrections": len(corrections)}


if CLEANUP:
    print(f"Loading {LLM_ID}...", flush=True)
    cleaner = Cleaner(system_prompt(), LLM_ID, corrections)
    print(f"cleanup prompt: {len(cleaner.sys_tokens)} tokens, cached; {len(corrections)} corrections", flush=True)


def process(path: str, raw_only: bool) -> dict:
    start = time.time()
    with lock:
        raw = transcribe(path)
        asr_secs = time.time() - start
        text, fallback = apply_corrections(raw, corrections), None
        if raw and cleaner and not raw_only:
            try:
                text, fallback = cleaner.clean(raw)
            except Exception as exc:  # keep the dictation: paste the raw transcript instead
                print(f"cleanup error: {exc}", file=sys.stderr, flush=True)
                fallback = f"error: {exc}"
    return {"ts": time.strftime("%Y-%m-%dT%H:%M:%S"), "raw": raw, "text": text, "mode": "raw" if raw_only else "clean",
            "fallback": fallback, "asr_secs": round(asr_secs, 2), "total_secs": round(time.time() - start, 2)}


def learn(pasted: str, corrected: str) -> dict:
    """Store what the user's fix teaches: exact mishearings as corrections, new names as dictionary terms."""
    pairs = learn_pairs(pasted, corrected)
    terms = learn_terms(pasted, corrected)
    with lock:
        added_pairs = append_unique(CORRECTIONS, [f"{w} -> {r}" for w, r in pairs])
        added_terms = append_unique(DICTIONARY, terms)
        info = reload_prompt() if (added_pairs or added_terms) else {}
    record({"ts": time.strftime("%Y-%m-%dT%H:%M:%S"), "mode": "learn", "pasted": pasted, "corrected": corrected,
            "corrections": added_pairs, "terms": added_terms})
    return {"corrections": added_pairs, "terms": added_terms, **info}


def record(entry: dict) -> None:
    try:
        with open(HISTORY, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    except OSError as exc:
        print(f"history write failed: {exc}", file=sys.stderr, flush=True)


warmup = os.path.join(HERE, "warmup.wav")
if os.path.exists(warmup):
    process(warmup, raw_only=False)
print(f"Ready on http://127.0.0.1:{PORT}  (cleanup {'on' if cleaner else 'off'})", flush=True)


class Handler(BaseHTTPRequestHandler):
    def _send(self, code: int, text: str) -> None:
        body = text.encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:
        self._send(200 if self.path == "/health" else 404, "ok" if self.path == "/health" else "not found")

    def do_POST(self) -> None:
        url = urlparse(self.path)
        body = self.rfile.read(int(self.headers.get("Content-Length", "0"))).decode().strip()
        try:
            if url.path == "/transcribe":
                raw_only = parse_qs(url.query).get("raw", ["0"])[0] == "1"
                if not os.path.isfile(body):
                    return self._send(400, f"no such file: {body}")
                entry = process(body, raw_only)
                record(entry)
                note = f" (fallback: {entry['fallback']})" if entry["fallback"] else ""
                print(f"{entry['total_secs']}s {entry['mode']}{note} {entry['text']!r}", flush=True)
                return self._send(200, entry["text"])
            if url.path == "/learn":
                data = json.loads(body)
                result = learn(str(data.get("pasted", "")), str(data.get("corrected", "")))
                print(f"learned {result}", flush=True)
                return self._send(200, json.dumps(result, ensure_ascii=False))
            if url.path == "/reload":
                with lock:
                    result = reload_prompt()
                print(f"reloaded {result}", flush=True)
                return self._send(200, json.dumps(result))
            return self._send(404, "not found")
        except Exception as exc:  # report to the caller instead of killing the server
            print(f"error: {exc}", file=sys.stderr, flush=True)
            return self._send(500, str(exc))

    def log_message(self, *args: object) -> None:
        pass


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
