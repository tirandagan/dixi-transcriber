# voice-dictate

Push-to-talk dictation for [Claude Code](https://claude.com/claude-code) (or any Mac app) that runs
entirely on your machine. Hold **fn**, speak, release: your words are transcribed, cleaned up, pasted
into the focused window and left on the clipboard.

- **Speech-to-text:** [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano)
  (450M params, Apache 2.0) on the Apple GPU through PyTorch MPS, about 0.1 s per utterance.
- **Cleanup:** a local Qwen3 4B model through [MLX](https://github.com/ml-explore/mlx-lm) that fixes
  punctuation, turns "first... two... three" into a numbered list, applies self-corrections
  ("three, no I meant two" → "two"), honours a custom dictionary and never answers what you dictated.
  0.1 to 0.5 s; the system prompt's attention cache is computed once so prompt length is free.
- **Glue:** [Hammerspoon](https://www.hammerspoon.org) listens for fn, records with sox, pastes with
  Cmd+V and plays Tink/Pop cues. A launchd agent keeps the Python server alive at login.

This folder is a **Claude Code skill**. Put it at `~/.claude/skills/voice-dictate` and ask Claude to
"set up voice dictation"; it runs the doctor, installs only what is missing, verifies with a test clip
and tells you the two permissions macOS makes you grant by hand. Without Claude, the scripts work on
their own:

```bash
bash scripts/doctor.sh     # what is installed, what is missing, how to fix it (changes nothing)
bash scripts/install.sh    # idempotent install or repair; --update refreshes managed files
bash scripts/test.sh       # end-to-end check; --full also runs the cleanup regression cases
```

Requirements: macOS on Apple silicon, Homebrew. First install downloads about 3.5 GB of models.

## Layout

| Path | Purpose |
|---|---|
| `SKILL.md` | the instructions Claude follows |
| `scripts/doctor.sh`, `install.sh`, `test.sh`, `hf_models.py` | check, install, verify, model cache |
| `scripts/banner.sh` | one-time welcome art and credits (marker in `~/voice-dictate/.welcomed`) |
| `assets/server.py`, `dictate_llm.py` | HTTP server on 127.0.0.1:8765 holding both models |
| `assets/cleanup_prompt.txt`, `dictionary.txt`, `eval_cleanup.py` | the cleanup rules, your spellings, 13 regression cases |
| `assets/voice-dictate.lua` | Hammerspoon module: fn listener, recording, menu bar 🎙, paste |
| `assets/com.voice-dictate.server.plist` | launchd agent template |
| `references/troubleshooting.md` | symptom → cause → fix |

Installed copies live in `~/voice-dictate/`, `~/.hammerspoon/voice-dictate.lua` and
`~/Library/LaunchAgents/`. `cleanup_prompt.txt` and `dictionary.txt` are yours to edit and are never
overwritten; the rest is managed and refreshed by `install.sh --update` (previous copy kept as `.bak`).

## Learning from mistakes

Pick 🎙 > **Correct last dictation...**, fix the text, press Learn. The server diffs your version
against what it pasted, stores the exact `wrong -> right` pairs in `corrections.txt` (applied to every
future dictation before and after the model, and shown to the model as known mishearings), adds new
names and emails to `dictionary.txt`, and rebuilds its prompt on the spot. From the terminal:
`scripts/teach.sh "what it wrote" "what you meant"`.

## Menu bar

🎙 idle · 🔴 recording · ⏳ transcribing. The menu toggles AI cleanup, shows server status, opens the
history log and the dictionary, and restarts the server after you edit the prompt or dictionary.

## License and author

MIT. Made by **Tiran Dagan** <tiran@tirandagan.com>.

## Acknowledgements

The cleanup prompt's framing ("the speaker is never talking to you", `<transcript>` wrapper,
output validators that fall back to the raw transcript) follows patterns from
[OpenWhispr](https://github.com/OpenWhispr/openwhispr) (MIT).
