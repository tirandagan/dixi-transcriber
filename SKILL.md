---
name: dixi-transcriber
description: Install, verify and repair Dixi, a desktop app for local push-to-talk voice dictation into Claude Code (hold fn, speak, release; text is pasted and left on the clipboard). Dixi (macOS Apple silicon first, also Linux X11 and Windows) runs Cohere Transcribe 2 Nano for speech-to-text and a local Qwen3 4B model that fixes punctuation, turns spoken lists into numbered lists, applies self-corrections and honours a custom dictionary, all on-device, and migrates from the old Hammerspoon version. Use whenever the user wants to talk to Claude Code or dictate instead of typing, mentions another dictation app, voice input, speech to text, a microphone hotkey, the fn/Globe key, or says dictation is broken, pastes nothing, hears no sound, mangles words, or the fn key opens the emoji picker. Also use to tune the cleanup prompt, add words to the dictionary, change the hotkey, sounds or hold/toggle mode, read the dictation history, move the setup to another machine, or pick the right build for a GPU (CUDA, Vulkan or CPU) on Linux or Windows.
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
| Build variant | macOS: Metal. Linux and Windows: `cpu`, `cuda` or `vulkan`; on Linux `install.sh` records it in `~/voice-dictate/installed-build.txt` |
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
   - Exit 2: an OS the scripts do not manage. On Windows the user installs by hand from the latest
     GitHub release (it installs to `%LOCALAPPDATA%\Programs\Dixi`; data in
     `%USERPROFILE%\voice-dictate`). Choose the build with them first, see "Choosing the GPU build".
   - Exit 0: everything works. Tell the user so in two lines and stop. Do not reinstall anything.
   - Exit 1: read the `PROBLEM` and `warn` lines. They name the fix for each item.
   What it checks with the app: installed and version, running, the data folder (settings.toml and
   whether onboarding finished, cleanup_prompt.md, dictionary, corrections, history), both model
   files at their exact sizes (partial downloads are named), start at login (LaunchAgent or login
   item on macOS, `~/.config/autostart` on Linux), the macOS fn key setting, Wayland on Linux, and
   one "legacy pieces found" line when the old Hammerspoon version is still on disk. It also names
   the installed build (Metal, cpu, cuda, vulkan) and runs the app's `--selftest` once to read the
   backend it really uses (5 to 20 s; `--quick` skips it). A GPU build running on the CPU is a
   `warn` with the app's reason. macOS
   permissions cannot be read by a script; the doctor says so. When Accessibility is missing the
   app's tray menu starts with *Allow Accessibility…* and its tooltip says "Accessibility needed".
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
   - On Linux it picks the GPU build (one `## GPU build` line says which and why) and `--update`
     keeps the one installed; `--gpu cuda|vulkan|cpu` overrides. See "Choosing the GPU build".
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
3. **Verify:** `bash ~/.claude/skills/dixi-transcriber/scripts/test.sh` (add `--full` for the 17
   cleanup regression checks). With the app it checks the app is running, the data files and both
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

## Choosing the GPU build

macOS builds always run on the GPU through Metal; there is nothing to choose. Linux and Windows
releases come in three builds: `cuda` (NVIDIA, 6 GB or more of video memory), `vulkan` (any other
GPU: AMD, Intel, a smaller NVIDIA card) and `cpu` (no GPU; suggest turning cleanup off, which takes
seconds on a CPU). Both models move to the GPU in the GPU builds.

- **Linux:** `install.sh` walks that ladder itself: `nvidia-smi` reports a card with 6 GB or more,
  then cuda; else `vulkaninfo --summary` (or `lspci` plus the `libvulkan.so.1` loader) shows a real
  GPU, then vulkan; else cpu. Pass `--gpu cuda|vulkan|cpu` when the user wants another one, for
  example `install.sh --update --gpu vulkan` after a CUDA driver problem. The choice is kept for
  later `--update` runs. The `.deb` is the CPU build only.
- **Windows** (no installer script): run the ladder by hand in PowerShell. `nvidia-smi
  --query-gpu=name,memory.total --format=csv` shows an NVIDIA card and its memory; 6 GB or more
  means `Dixi_<version>_x64-cuda-setup.exe`. Otherwise `Get-CimInstance Win32_VideoController |
  Select-Object Name` lists the adapters (its AdapterRAM stops at 4 GB, so do not use it for the
  memory); a real GPU means `Dixi_<version>_x64-vulkan-setup.exe`, and only "Microsoft Basic
  Display Adapter" means `Dixi_<version>_x64-setup.exe`. Switching builds is uninstall, then install.
- **Verify:** the doctor's `backend:` line, or About in the app ("CUDA · NVIDIA GeForce RTX 4070").
  `dixi --selftest <wav>` and `dixi --clean "text"` print `"backend"` in their JSON. A GPU build
  that could not start the GPU reports the CPU and the reason; it still dictates.

## The app, briefly

- **Tray menu** (menu bar icon; 🎙 ready, 🔴 recording, ⏳ transcribing on macOS; the tooltip
  is the status): *Download the models…* or *Allow Accessibility…* at the top only when needed;
  *Last heard* (the last dictation, *Fix a word in it…*, *Paste it again*, *Paste it as spoken*);
  *Pause listening for the key*; *Open Dixi*; *Settings* (*Hold the key to talk* / *Tap the key to
  start and stop*, *Clean up the text*, *Quiet other audio while I talk*, *Words and
  corrections…*, *Cleanup rules…*, *All settings…*); *About Dixi*; *Quit Dixi*.
- **Windows:** Board (every dictation: what was heard, what was pasted, what changed, with a teach
  panel), Words & corrections (dictionary and learned pairs), Rules (edit `cleanup_prompt.md` and run
  the regression cases), Settings (hotkey, hold or toggle, cleanup on/off, clean or verbatim, paragraph
  breaks, language, paste or clipboard only, dictate in pieces, cues, quiet other audio, pill,
  memory, the graphics card in a GPU build, start at login), Onboarding (first launch: permissions,
  model download, a test recording). The pill is the small floating window while recording.
- **Settings live in** `~/voice-dictate/settings.toml`. Prefer the Settings window; hand edits apply
  after restarting the app. Keys: `hotkey.key` (`fn`, `right_ctrl`, `right_alt`, `f13`...), `mode`
  (`Hold`/`Toggle`), `cues`, `quiet_others`, `language` (`en`, `auto`, or one of 14 codes),
  `cleanup`, `transcript_style` (`Clean`/`Verbatim`), `paste`, `paragraph_key` (`CmdEnter`,
  `ShiftEnter`, `OptionEnter`, `CtrlJ`, `Plain`), `pill`, `autostart`, `onboarded`, `memory`
  (`Ready`/`Light`), `gpu` (`Auto`/`Off`), `join_seconds` (dictate in pieces; `0` = off).
- Log: `~/voice-dictate/app.log`.

## When the user says something is wrong

Run the doctor, then open `references/troubleshooting.md` and find the symptom (no tray icon, no
sound, pill never appears, sounds but no paste, emoji picker opens, text mangled, wrong window,
Wayland). Each entry gives the cause and the exact fix. The most common: Accessibility reset after a
macOS update, Microphone never granted, or the app not running.
GPU symptoms (Linux and Windows):

- **GPU build, but the doctor or About says CPU.** Read the reason in the doctor's `warn` line or in
  About. Check Settings > *Use the graphics card* is not Off (`gpu = "Off"` in settings.toml forces the CPU). Then the
  two cases below.
- **CUDA driver too old** (reason mentions the driver version or "insufficient driver"). The CUDA
  build needs NVIDIA driver 525 or later; `nvidia-smi` shows the installed one. Update the driver
  and restart Dixi, or switch to the Vulkan build (`install.sh --update --gpu vulkan`).
- **Vulkan not found** (no loader or no device). Linux: `sudo apt install libvulkan1
  mesa-vulkan-drivers` (NVIDIA cards need the NVIDIA driver), then `vulkaninfo --summary` must list
  the GPU, not only llvmpipe. Windows: install the GPU maker's current driver. Or switch to the CPU
  build (`install.sh --update --gpu cpu`) and suggest cleanup off.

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
- **From the app:** tray > *Last heard* > *Fix a word in it…* opens the Board with the teach panel;
  the user edits the text and presses *Learn this correction*.

What happens next: the pairs land in `~/voice-dictate/corrections.txt` and are applied as exact,
case-insensitive replacements to every future transcript before and after the model; the model also
sees them in its prompt as "known mishearings" so it generalizes; new names go to `dictionary.txt`.
teach.sh writes the files directly (Python 3 standard library) and asks the app to reload when the
build has a `--reload` command; otherwise it says so, and the user restarts the app.

Speech models hear what they hear: a name that is misheard the same way every time is exactly what
corrections fix; one that is misheard differently every time needs the speaker to say it more
slowly or spell it. For emails, the prompt already converts "tiran at example dot com" to
tiran@example.com; a correction pair fixes the domain spelling.

## Customizing

| Want to change | Where |
|---|---|
| Hotkey, hold vs toggle, cues, paste, paragraph breaks, pill | Settings window (or `settings.toml`, then restart) |
| Spelling of names and jargon | Words & corrections, or `dictionary.txt` |
| Cleanup behaviour | Rules window (edits `cleanup_prompt.md`, runs the cases) |
| Language, verbatim vs clean, cleanup on/off | Settings window |

Prompt and dictionary length cost nothing per dictation: the prompt's attention state is cached once,
so only output length affects latency. When changing the prompt, run the regression checks (Rules >
Run the 17 checks, or `test.sh --full`) and make sure the "must not be answered" cases still pass. The default
prompt shipped to new installs is `assets/cleanup_prompt.txt` in this skill.

## Reporting back

Say what the doctor found (including the build and the backend in use), what the installer did (its `+` lines), what the test showed
(transcript and timings, or that it waited for a real dictation), and the manual steps still
pending. Plain words, no log dumps.
