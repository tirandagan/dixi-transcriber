#!/usr/bin/env python3
"""Learn from a correction without the app running: standard library only. Used by teach.sh.
Same rules as the app's app/src-tauri/src/cleanup.rs (learn_pairs, learn_terms).
  learn.py DATA_DIR PASTED CORRECTED   -> appends to corrections.txt / dictionary.txt, prints JSON
  learn.py DATA_DIR --last             -> prints the text of the most recent dictation in history.jsonl
"""
import difflib
import json
import os
import re
import sys
import time


def _lines(path):
    if not os.path.exists(path):
        return []
    out = []
    for line in open(path, encoding="utf-8"):
        line = line.split("#", 1)[0].strip()
        if line:
            out.append(line)
    return out


def append_unique(path, lines):
    existing = set(_lines(path))
    new = [l for l in lines if l not in existing]
    if new:
        needs_nl = os.path.exists(path) and os.path.getsize(path) and not open(path, encoding="utf-8").read().endswith("\n")
        with open(path, "a", encoding="utf-8") as f:
            if needs_nl:
                f.write("\n")
            f.write("\n".join(new) + "\n")
    return new


def _strip(token):
    return re.sub(r"^[^\w@]+|[^\w@]+$", "", token)


def _norm(token):
    return _strip(token).lower()


def learn_pairs(pasted, corrected):
    a, b = pasted.split(), corrected.split()
    if not a or not b:
        return []
    sm = difflib.SequenceMatcher(a=[_norm(t) for t in a], b=[_norm(t) for t in b], autojunk=False)
    pairs, changed = [], 0
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op != "replace" or i2 - i1 > 6 or j2 - j1 > 6:
            continue
        changed += i2 - i1
        wrong, right = _strip(" ".join(a[i1:i2])), _strip(" ".join(b[j1:j2]))
        if wrong and right and wrong.lower() != right.lower():
            pairs.append((wrong, right))
    if len(a) > 6 and changed > len(a) / 2:
        return []
    return pairs


def learn_terms(pasted, corrected):
    had = {_strip(t) for t in pasted.split()}
    terms = []
    for tok in corrected.split():
        clean = _strip(tok)
        if not clean or clean in had or clean in terms:
            continue
        if "@" in clean or re.search(r"\w\.\w{2,}$", clean) or (clean[0].isupper() and len(clean) > 2 and not clean.isupper()):
            terms.append(clean)
    return terms


def last_text(data):
    last = None
    path = os.path.join(data, "history.jsonl")
    if os.path.exists(path):
        for line in open(path, encoding="utf-8"):
            try:
                e = json.loads(line)
            except ValueError:
                continue
            if e.get("mode") in ("clean", "raw"):
                last = e.get("text")
    return last


def main():
    data = sys.argv[1]
    if sys.argv[2:] == ["--last"]:
        text = last_text(data)
        if not text:
            sys.exit(1)
        print(text)
        return
    pasted, corrected = sys.argv[2], sys.argv[3]
    pairs = learn_pairs(pasted, corrected)
    # A two-argument teach ("wrong" "right") is itself the pair, even when it is a full rewrite.
    if not pairs and len(pasted.split()) <= 6 and pasted.strip().lower() != corrected.strip().lower():
        pairs = [(_strip(pasted.strip()), _strip(corrected.strip()))]
    corrections = append_unique(os.path.join(data, "corrections.txt"), [f"{w} -> {r}" for w, r in pairs])
    terms = append_unique(os.path.join(data, "dictionary.txt"), learn_terms(pasted, corrected))
    with open(os.path.join(data, "history.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps({"ts": time.strftime("%Y-%m-%dT%H:%M:%S"), "mode": "learn", "pasted": pasted, "corrected": corrected,
                            "corrections": corrections, "terms": terms}, ensure_ascii=False) + "\n")
    print(json.dumps({"corrections": corrections, "terms": terms}))


if __name__ == "__main__":
    main()
