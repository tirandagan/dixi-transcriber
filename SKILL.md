---
name: dixi-transcriber
description: Install, verify and repair Dixi, a desktop app for local push-to-talk voice dictation into Claude Code (hold fn, speak, release; text is pasted and left on the clipboard). Dixi (macOS Apple silicon first, also Linux X11 and Windows) runs Cohere Transcribe 2 Nano for speech-to-text and a local Qwen3 4B model that fixes punctuation, turns spoken lists into numbered lists, applies self-corrections and honours a custom dictionary, all on-device, and migrates from the old Hammerspoon version. Use whenever the user wants to talk to Claude Code or dictate instead of typing, mentions another dictation app, voice input, speech to text, a microphone hotkey, the fn/Globe key, or says dictation is broken, pastes nothing, hears no sound, mangles words, or the fn key opens the emoji picker. Also use to tune the cleanup prompt, add words to the dictionary, change the hotkey, sounds or hold/toggle mode, read the dictation history, or move the setup to another machine.
---

# dixi-transcriber

Push-to-talk dictation that runs entirely on the user's machine. Hold **fn** (Right Ctrl on Linux
and Windows), speak, release: the transcript is pasted into the focused window (normally the
terminal running Claude Code) and stays on the clipboard. Two local models do the work: Cohere
Transcribe 2 Nano (speech-to-text, ~0.04 s on Metal) and Qwen3-4B (cleanup, 0.1 to 0.5 s) driven by
`cleanup_prompt.md` plus `dictionary.txt` and `corrections.txt`. The cleanup never answers what was
dictated, and anything implausible it produces (empty, runaway, duplicated, truncated) is replaced
by the raw transcript, so a dictation is never lost.

## Where things are

| | |
|---|---|
| The app | `/Applications/Dixi.app` (macOS), `~/.local/bin/dixi` AppImage (Linux) |
| Where it shows | tray icon in the menu bar, a small pill at the bottom of the screen while recording |
| Data | `~/voice-dictate/`: `settings.toml`, `cleanup_prompt.md`, `dictionary.txt`, `corrections.txt`, `history.jsonl`, `app.log` |
| Models | `~/voice-dictate/models/*.gguf` (528 MB + 2.50 GB) |
| Sources in this skill | `app/` (Tauri 2 + Svelte 5), built by `.github/workflows/release.yml` |

## Workflow

Always start with the doctor; it changes nothing and tells you exactly where things stand, so you
never redo work that is already done or guess at what is broken.

0. **Welcome, once:** `bash ~/.claude/skills/dixi-transcriber/scripts/banner.sh`
   The first time the skill is used on a machine it prints ASCII art and the author credit; after
   that it prints nothing. The user cannot see tool output, so when it prints something, reproduce
   it verbatim at the top of your reply inside a fenced code block, art and credit line included,
   before anything else. When it prints nothing, say nothing about it. `--always` reprints it on
   request.
1. **Diagnose:** `bash ~/.claude/skills/dixi-transcriber/scripts/doctor.sh`
   - Exit 2: an OS the scripts do not manage. On Windows tell the user to run
     `Dixi_<version>_x64-setup.exe` from the latest GitHub release by hand (it installs to
     `%LOCALAPPDATA%\Programs\Dixi`; data in `%USERPROFILE%\voice-dictate`).
   - Exit 0: everything works. Tell the user so in two lines and stop. Do not reinstall anything.
   - Exit 1: read the `PROBLEM` and `warn` lines. They name the fix for each item.
   What it checks with the app: installed and version, running, the data folder (settings.toml and
   whether onboarding finished, cleanup_prompt.md, dictionary, corrections, history), both model
   files at their exact sizes (partial downloads are named), start at login (LaunchAgent or login
   item on macOS, `~/.config/autostart` on Linux), the macOS fn key setting, Wayland on Linux, and
   one "legacy pieces found" line when the old Hammerspoon version is still on disk. macOS
   permissions cannot be read by a script; the doctor says so, and the app's tray status line shows
   "Accessibility needed" when one is missing.
2. **Install or repair:** `bash ~/.claude/skills/dixi-transcriber/scripts/install.sh`
   - Idempotent: each step checks first and prints `=` for already done, `+` for done now, `?` for
     something it left alone on purpose.
   - Downloads the app from the latest GitHub release (`gh` when signed in, else curl), copies it to
     `/Applications` (macOS) or `~/.local/bin` (Linux), writes the starter data files when missing,
     downloads both models (~3 GB, resumable; `--no-models` leaves it to the app's tray menu), sets the
     macOS "Press 🌐 key to" setting to Do Nothing (pass `--keep-fn` if the user objects), and starts
     the app. First launch opens the setup window. Warn the user that the download takes several
     minutes; run it in the background if the session allows.
   - `--update` replaces the app when the release is newer. `--version 0.2.0` picks a release.
   - On macOS every install or update first removes the old app, its login item and its permission
     entries (grants are tied to the build's signature, and a stale entry looks on but does nothing),
     so after an update the user grants Accessibility and Microphone again. Say so before running it.
   - `--from-source` builds from `app/` instead (needs Rust and Node 20; ~250 MB of node_modules,
     ~4 GB of build output, 10 to 20 minutes the first time). Use it on Intel Macs, ARM Linux, or
     before the first release exists.
   - **Coming from the old Hammerspoon version:** `install.sh --migrate` stops and removes its
     `com.voice-dictate.server` launchd agent, moves `~/.hammerspoon/voice-dictate.lua` to `.bak`,
     removes the `require("voice-dictate")` line from init.lua, leaves Hammerspoon installed, copies
     `cleanup_prompt.txt` to `cleanup_prompt.md`, and keeps dictionary, corrections and history.
     `--purge-legacy` also deletes the old Python env, server files and Hugging Face model copies
     (~5 GB). Without `--migrate` the app is not started while the old module is loaded (both would
     answer fn). Ask before migrating.
3. **Verify:** `bash ~/.claude/skills/dixi-transcriber/scripts/test.sh` (add `--full` for the 13
   cleanup regression cases). With the app it checks the app is running, the data files and both
   models, and transcribes a test clip through the app's `--selftest` command when the build has
   one. Builds without it cannot be driven by a script: run `test.sh --wait-dictation`, ask the user
   to dictate one sentence while it waits, and it shows what was heard and what was pasted.
4. **Hand over the manual steps.** A script cannot grant permissions, so say them plainly:
   - macOS: System Settings > Privacy & Security > **Accessibility**: turn on Dixi (some
     versions also list it under Input Monitoring). The setup window has a button that opens the
     right pane. Without it the hotkey is invisible and nothing can be pasted.
   - Microphone: macOS asks on the first dictation; allow it.
   - Quit any other dictation tool that listens for fn.
   - Linux on Wayland: hotkey and auto-paste are best effort; an X11 session is reliable.
   Then ask the user to hold fn, say a sentence, and release: a start tone, the pill at the bottom
   of the screen shows the level, a stop tone, text appears.

## The app, briefly

- **Tray menu** (menu bar icon; 🎙 ready, 🔴 recording, ⏳ transcribing on macOS): status line,
  the last dictation, *Correct last dictation…*, *Paste again*, *Clean up with AI*, *Hold to talk* /
  *Tap to toggle*, *Pause dictation*, *Open Dixi*, *Words & corrections*, *Rules*,
  *Settings*, and *Download models…* or *Grant Accessibility…* when needed.
- **Windows:** Board (every dictation: what was heard, what was pasted, what changed, with a teach
  panel), Words & corrections (dictionary and learned pairs), Rules (edit `cleanup_prompt.md` and run
  the regression cases), Settings (hotkey, hold or toggle, cues, language, cleanup on/off, clean or
  verbatim, paste or clipboard only, pill, start at login), Onboarding (first launch: permissions,
  model download, a test recording). The pill is the small floating window while recording.
- **Settings live in** `~/voice-dictate/settings.toml`. Prefer the Settings window; hand edits apply
  after restarting the app. Keys: `hotkey.key` (`fn`, `right_ctrl`, `right_alt`, `f13`...), `mode`
  (`Hold`/`Toggle`), `cues`, `language` (`en`, `auto`, or one of 14 codes), `cleanup`,
  `transcript_style` (`Clean`/`Verbatim`), `paste`, `pill`, `autostart`, `onboarded`.
- Log: `~/voice-dictate/app.log`.

## When the user says something is wrong

Run the doctor, then open `references/troubleshooting.md` and find the symptom (no tray icon, no
sound, pill never appears, sounds but no paste, emoji picker opens, text mangled, wrong window,
Wayland). Each entry gives the cause and the exact fix. The most common: Accessibility reset after a
macOS update, Microphone never granted, or the app not running.
For "it wrote X when I said Y", read the last lines of `~/voice-dictate/history.jsonl`: `raw` shows
what the speech model heard and `text` what the cleanup made of it, so you can tell which one to fix
(dictionary or prompt for the cleanup; speaking slower or raw mode for the speech model).

## Teaching it (names, emails, jargon it keeps getting wrong)

Nothing can watch the user edit text inside a terminal, so learning is one explicit step, and it
should be offered the moment the user complains about a misspelling:

- **From chat:** the user says what it wrote and what they meant. Run
  `bash ~/.claude/skills/dixi-transcriber/scripts/teach.sh "what it wrote" "what it should be"`
  (or `teach.sh --last "the whole corrected text"` to fix the most recent dictation). If they only
  say "it got my name wrong", read the last `text` in `~/voice-dictate/history.jsonl` to find the
  wrong spelling, confirm the right one, then teach. Report the JSON it prints: `corrections` are the
  exact `wrong -> right` pairs stored, `terms` the names and emails added to the dictionary.
- **From the app:** tray > *Correct last dictation…* opens the Board with the teach panel; the user
  edits the text and presses Learn.

What happens next: the pairs land in `~/voice-dictate/corrections.txt` and are applied as exact,
case-insensitive replacements to every future transcript before and after the model; the model also
sees them in its prompt as "known mishearings" so it generalizes; new names go to `dictionary.txt`.
teach.sh writes the files directly (Python 3 standard library) and asks the app to reload when the
build has a `--reload` command; otherwise it says so, and the user picks Rules > Reload or restarts
the app.

Speech models hear what they hear: a name that is misheard the same way every time is exactly what
corrections fix; one that is misheard differently every time needs the speaker to say it more
slowly or spell it. For emails, the prompt already converts "tiran at example dot com" to
tiran@example.com; a correction pair fixes the domain spelling.

## Customizing

| Want to change | Where |
|---|---|
| Hotkey, hold vs toggle, cues, paste, pill | Settings window (or `settings.toml`, then restart) |
| Spelling of names and jargon | Words & corrections, or `dictionary.txt` |
| Cleanup behaviour | Rules window (edits `cleanup_prompt.md`, runs the cases) |
| Language, verbatim vs clean, cleanup on/off | Settings window |

Prompt and dictionary length cost nothing per dictation: the prompt's attention state is cached once,
so only output length affects latency. When changing the prompt, run the regression cases (Rules >
Run eval, or `test.sh --full`) and make sure the "must not be answered" cases still pass. The default
prompt shipped to new installs is `assets/cleanup_prompt.txt` in this skill.

## Reporting back

Say what the doctor found, what the installer did (its `+` lines), what the test showed
(transcript and timings, or that it waited for a real dictation), and the manual steps still
pending. Plain words, no log dumps.
