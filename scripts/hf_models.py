"""Check or download the two models. Run with the venv python:
  ~/voice-dictate/.venv/bin/python hf_models.py check    -> exit 0 if both are usable offline
  ~/voice-dictate/.venv/bin/python hf_models.py ensure   -> download what is missing
"""

import sys

from huggingface_hub import scan_cache_dir, snapshot_download

MODELS = [
    "CohereLabs/cohere-transcribe-2.0-nano",  # ~1 GB
    "mlx-community/Qwen3-4B-Instruct-2507-4bit",  # ~2.5 GB
]


def cached(repo: str) -> bool:
    """True when a cached revision holds a config and weights (from_pretrained only fetches those)."""
    try:
        for r in scan_cache_dir().repos:
            if r.repo_id != repo:
                continue
            for rev in r.revisions:
                names = {f.file_name for f in rev.files}
                if "config.json" in names and any(n.endswith(".safetensors") for n in names):
                    return True
    except Exception:
        pass
    return False


def main() -> int:
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    missing = [m for m in MODELS if not cached(m)]
    for m in MODELS:
        print(f"{'cached ' if m not in missing else 'MISSING'} {m}")
    if cmd == "ensure":
        for m in missing:
            print(f"downloading {m} ...", flush=True)
            snapshot_download(m, allow_patterns=["*.json", "*.safetensors", "*.txt", "*.model", "*.tiktoken", "*.jinja"])
        missing = [m for m in MODELS if not cached(m)]
    return 0 if not missing else 1


if __name__ == "__main__":
    sys.exit(main())
