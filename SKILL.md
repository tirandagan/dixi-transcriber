---
name: voice-dictate
description: Install, verify and repair local push-to-talk voice dictation for Claude Code on a Mac (hold fn, speak, release; text is pasted and left on the clipboard). Runs Cohere Transcribe 2 Nano for speech-to-text and a local Qwen3 4B model that fixes punctuation, turns spoken lists into numbered lists, applies self-corrections and honours a custom dictionary, all on-device via Hammerspoon + sox + MLX. Use whenever the user wants to talk to Claude Code or dictate instead of typing, mentions Wispr Flow, OpenWhispr, voice input, speech to text, a microphone hotkey, the fn/Globe key, Hammerspoon dictation, or says dictation is broken, pastes nothing, hears no sound, mangles words, or the fn key opens the emoji picker. Also use to tune the cleanup prompt, add words to the dictionary, change the hotkey, sounds or hold/toggle mode, read the dictation history, or move the setup to another Mac.
---

# voice-dictate

Push-to-talk dictation that runs entirely on the user's Mac. Hold **fn**, speak, release: the
transcript is pasted into the focused window (normally the terminal running Claude Code) and stays
on the clipboard. Two local models do the work: Cohere Transcribe 2 Nano (speech-to-text, ~0.1 s)
and Qwen3-4B via MLX (cleanup, 0.1 to 0.5 s) driven by `cleanup_prompt.txt` plus `dictionary.txt`.
The cleanup never answers what was dictated, and anything implausible it produces (empty, runaway,
duplicated, truncated) is replaced by the raw transcript, so a dictation is never lost.

Pieces this skill owns (sources under `assets/`):

| Installed at | Role | Managed? |
|---|---|---|
| `~/voice-dictate/server.py`, `dictate_llm.py` | HTTP server on 127.0.0.1:8765 holding both models; `/transcribe`, `/transcribe?raw=1`, `/health` | yes |
| `~/voice-dictate/cleanup_prompt.txt` | the cleanup rules | no, user's |
| `~/voice-dictate/dictionary.txt` | one term per line, spelled as wanted; appended to the prompt | no, user's |
| `~/voice-dictate/eval_cleanup.py` | 13 regression cases for the prompt, with timings | yes |
| `~/voice-dictate/history.jsonl` | every dictation: raw, cleaned, fallback reason, timing | generated |
| `~/Library/LaunchAgents/com.voice-dictate.server.plist` | starts the server at login, restarts it on crash | yes |
| `~/.hammerspoon/voice-dictate.lua` | fn listener (hold or toggle), sox recording, Tink/Pop cues, menu bar 🎙, paste | yes |
| `~/.hammerspoon/init.lua` | only gets a `require("voice-dictate")` line | no |

"Managed" files are compared byte-for-byte with the skill's copy by the doctor and refreshed by
`install.sh --update` (previous copy kept as `.bak`). The user's files are copied only when missing.

## Workflow

Always start with the doctor; it changes nothing and tells you exactly where things stand, so you
never redo work that is already done or guess at what is broken.

0. **Welcome, once:** `bash ~/.claude/skills/voice-dictate/scripts/banner.sh`
   The first time the skill is used on a machine it prints ASCII art and the author credit; after
   that it prints nothing. The user cannot see tool output, so when it prints something, reproduce
   it verbatim at the top of your reply inside a fenced code block, art and credit line included,
   before anything else. When it prints nothing, say nothing about it. `--always` reprints it on
   request.
1. **Diagnose:** `bash ~/.claude/skills/voice-dictate/scripts/doctor.sh`
   - Exit 2: not macOS. Explain that this setup needs Hammerspoon, launchd and MLX, so it is
     Mac-only. Do not attempt a Linux or Windows port unless asked; if asked, the server half is
     portable (plain Python + HTTP) and only the hotkey/paste half would need replacing.
   - Exit 0: everything works. Tell the user so in two lines and stop. Do not reinstall anything.
   - Exit 1: read the `PROBLEM` and `warn` lines. They name the fix for each item.
2. **Install or repair:** `bash ~/.claude/skills/voice-dictate/scripts/install.sh`
   - Idempotent: each step checks first and prints `=` for already-done, `+` for done now.
   - Fresh install downloads ~3.5 GB of models and a few hundred MB of Python packages; warn the user
     it takes several minutes, and run it in the background if the session allows.
   - It never overwrites a managed file that differs from the skill's copy. If the doctor said a
     file "differs", ask the user whether their edits matter before running `install.sh --update`.
   - It sets the macOS "Press 🌐 key to" setting to Do Nothing, because otherwise fn also opens the
     emoji picker or Apple's own dictation. Mention this; pass `--keep-fn` if the user objects.
3. **Verify:** `bash ~/.claude/skills/voice-dictate/scripts/test.sh` (add `--full` to run the
   cleanup regression cases). It transcribes the bundled test clip raw and cleaned and checks
   Hammerspoon's state.
4. **Hand over the manual steps.** macOS does not let a script grant these, so say them plainly:
   - Accessibility for Hammerspoon (System Settings > Privacy & Security > Accessibility), then 🎙
     menu > Reload config. Without it fn is invisible to Hammerspoon and nothing can be pasted.
   - Microphone: macOS asks on the first dictation; allow it for Hammerspoon.
   - Quit Wispr Flow or any other tool that listens for fn.
   Then ask the user to hold fn, say a sentence, and release: Tink, Pop, text appears.

## When the user says something is wrong

Run the doctor, then open `references/troubleshooting.md` and find the symptom (no sound, sounds but
no paste, "Dictation failed (0/500)", emoji picker opens, text mangled, wrong window). Each entry
gives the cause and the exact fix. The two most common: Accessibility reset after a macOS update,
and Microphone permission never granted (visible as a tiny `~/voice-dictate/last.wav`).
For "it wrote X when I said Y", read the last lines of `~/voice-dictate/history.jsonl`: `raw` shows
what the speech model heard and `text` what the cleanup made of it, so you can tell which one to fix
(dictionary or prompt for the cleanup; speaking slower or raw mode for the speech model).

## Teaching it (names, emails, jargon it keeps getting wrong)

Nothing can watch the user edit text inside a terminal, so learning is one explicit step, and it
should be offered the moment the user complains about a misspelling:

- **From chat:** the user says what it wrote and what they meant. Run
  `bash ~/.claude/skills/voice-dictate/scripts/teach.sh "what it wrote" "what it should be"`
  (or `teach.sh --last "the whole corrected text"` to fix the most recent dictation). If they only
  say "it got my name wrong", read the last `text` in `~/voice-dictate/history.jsonl` to find the
  wrong spelling, confirm the right one, then teach. Report the JSON it prints: `corrections` are the
  exact `wrong -> right` pairs stored, `terms` the names and emails added to the dictionary.
- **From the menu:** 🎙 > Correct last dictation... shows the pasted text; the user edits it and
  presses Learn. The server diffs both versions and stores the same things.

What happens next: the pairs land in `~/voice-dictate/corrections.txt` and are applied as exact,
case-insensitive replacements to every future transcript before and after the model; the model also
sees them in its prompt as "known mishearings" so it generalizes; new names go to `dictionary.txt`.
The server rebuilds its cached prompt immediately, no restart. Hand edits to either file apply after
🎙 > Reload dictionary & prompt (or `curl -X POST http://127.0.0.1:8765/reload`).

Speech models hear what they hear: a name that is misheard the same way every time is exactly what
corrections fix; one that is misheard differently every time needs the speaker to say it more
slowly or spell it. For emails, the prompt already converts "tiran at example dot com" to
tiran@example.com; a correction pair fixes the domain spelling.

## Customizing

| Want to change | Where | Apply with |
|---|---|---|
| Hotkey, sounds, hold vs toggle (`TOGGLE_MODE`), auto-Return, cleanup default | constants at the top of `~/.hammerspoon/voice-dictate.lua` | 🎙 menu > Reload config |
| Spelling of names and jargon | `~/voice-dictate/dictionary.txt`, one per line | 🎙 menu > Restart server |
| Cleanup behaviour | `~/voice-dictate/cleanup_prompt.txt` | 🎙 menu > Restart server, then run `eval_cleanup.py` |
| Language (`en`, `auto`, 14 codes), verbatim vs clean, cleanup on/off | `EnvironmentVariables` in the plist | `launchctl bootout` + `bootstrap` the agent |

Prompt and dictionary length cost nothing per dictation: the server caches the prompt's attention
state once at startup, so only output length affects latency. When changing the prompt, add the
sentence that motivated the change to `CASES` in `eval_cleanup.py` so the behaviour stays fixed, and
run it to make sure the other cases still pass (especially the "must not be answered" ones).

To make a change permanent across machines, edit the copy in this skill's `assets/` and run
`install.sh --update`; the doctor will otherwise report the installed file as differing.

## Reporting back

Say what state the doctor found, what the installer did (its `+` lines), what the test showed
(transcript and timings), and the manual steps still pending. Plain words, no log dumps.
