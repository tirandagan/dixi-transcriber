# Dixi

<a href="https://github.com/tirandagan/dixi-transcriber"><img src="./docs/cover.webp" width="600" alt="Dixi: hold fn, speak, release. Talk to Claude Code with local models, no subscription." /></a>

https://github.com/user-attachments/assets/07f79d1d-e835-4d65-8811-9fcfd643ec5b

*Twenty seconds of Dixi, with sound.*

Dixi is push-to-talk dictation for people who talk to Claude Code. Hold **fn**, speak, let go:
your words land in the terminal, cleaned up and ready to send.

A dictation app became very popular with coders who talk to AI assistants. Speaking is faster
than typing, and the app cleaned the words up nicely: fillers gone, punctuation in, a rambling
sentence turned into a tidy request. It was a subscription, and the audio and the text were sent
to a server, where they were stored and used.

Dixi does the same job with nothing leaving the machine. The speech model and the cleanup model
run on your own GPU. There is no account, no server and no subscription, and it works on a plane.
Speech takes 30 to 50 ms per utterance and cleanup 0.15 to 0.45 s on an M-series Mac, so the text
appears about when you expect it.

The models are Cohere Transcribe 2 Nano (450M parameters, Apache 2.0) for speech and
Qwen3-4B-Instruct-2507 (Q4_K_M GGUF) for cleanup, both run through llama.cpp-family runtimes.
Dixi learns names from your corrections, and the cleanup rules are a Markdown file you can edit.
It is written in Rust with Tauri and released under MIT.

## One minute, start to finish

First run walks you through permissions, the model download and the hotkey; then you add your own
words and teach it a correction from the Board. Narrated, with sound: press play.

https://github.com/user-attachments/assets/267e9ede-6b8d-4169-b56a-f4fd38179c4a

## Install

Open Claude Code (any folder) and say:

> Set up voice dictation from https://github.com/tirandagan/dixi-transcriber

That is the whole install. Claude fetches this repo, puts the skill in `~/.claude/skills/dixi-transcriber`,
checks what is already on your machine, installs the **Dixi** app from the latest release and
about 3 GB of models, runs a test, and tells you the two permissions macOS makes you grant by hand:
Accessibility and Microphone for Dixi. Runs on macOS with Apple silicon; Linux (X11) and
Windows builds are on the releases page, and what changed in each version is in
[CHANGELOG.md](./CHANGELOG.md). First install takes a few minutes, mostly the model download.

### Which build do I download?

Claude picks for you, and so does `scripts/install.sh` on Linux. By hand, from the releases page:

| Your machine | Download |
|---|---|
| Mac with Apple silicon | `Dixi_<version>_aarch64.dmg` (always uses the GPU, through Metal) |
| Windows, NVIDIA card with 6 GB or more | `Dixi_<version>_x64-cuda-setup.exe` |
| Windows, another GPU (AMD, Intel, a smaller NVIDIA card) | `Dixi_<version>_x64-vulkan-setup.exe` |
| Windows, no GPU | `Dixi_<version>_x64-setup.exe` |
| Linux, NVIDIA card with 6 GB or more | `Dixi_<version>_amd64-cuda.AppImage` |
| Linux, another GPU | `Dixi_<version>_amd64-vulkan.AppImage` |
| Linux, no GPU | `Dixi_<version>_amd64.AppImage`, or the `.deb` |

Not sure what you have? On Windows, open PowerShell and run `nvidia-smi` (it lists an NVIDIA card
and its memory) and `Get-CimInstance Win32_VideoController | Select-Object Name` (it lists every
display adapter; "Microsoft Basic Display Adapter" means no GPU driver). On Linux, `nvidia-smi` and
`vulkaninfo --summary`. A GPU build that cannot use the GPU still works: it runs on the CPU and
says why in About. On Linux, `scripts/install.sh --gpu cuda|vulkan|cpu` picks a build by hand and
`--update` keeps it.

Users of the earlier Hammerspoon version run `scripts/install.sh --migrate`; the dictionary,
corrections, history and cleanup prompt carry over.

<details>
<summary>Instructions for Claude (and for installing by hand)</summary>

1. `git clone https://github.com/tirandagan/dixi-transcriber ~/.claude/skills/dixi-transcriber`
   (if the folder exists, `git -C ~/.claude/skills/dixi-transcriber pull` instead).
2. Read `~/.claude/skills/dixi-transcriber/SKILL.md` and follow its workflow: `scripts/banner.sh`,
   `scripts/doctor.sh`, then `scripts/install.sh` for whatever the doctor reports missing (add
   `--migrate` when it reports legacy pieces), then `scripts/test.sh`. Relay the manual
   permission steps to the user.
3. From the next session on, the skill is registered and "set up voice dictation", "fix my
   dictation" or "add X to my dictation dictionary" trigger it directly.
</details>

## How it works

The Board: every dictation with what was heard, what was pasted and what the cleanup changed.

<img src="./docs/screens/board-1x.png" width="100%" alt="The Dixi Board: a table of dictations with time, heard, pasted, took and state columns, and a side panel for the selected dictation showing the changes the cleanup made and a Teach a correction button." />

Settings: hotkey, dictation options, the two models and the permissions in one place.

<img src="./docs/screens/settings-1x.png" width="100%" alt="The Dixi Settings page: the fn hotkey with hold or toggle mode, dictation switches for cleanup, transcript style, language, paste, sound cues, floating pill and start at login, and panels for the microphone test, the two loaded models and the granted permissions." />

## Minimum requirements for decent performance

| Platform | Needs | Notes |
|---|---|---|
| macOS | Apple silicon (M1 or later), 16 GB unified memory, macOS 13 or later | Speech and cleanup both run on the GPU through Metal. The timings in this README were measured on this setup. |
| Windows 11 x64 | 16 GB RAM | Pick the build for your GPU (rows below). |
| Linux x86_64 | 16 GB RAM, an X11 session (Wayland is best effort) | Pick the build for your GPU (rows below). Wayland limits global hotkeys and synthetic paste. The text is always on the clipboard. |
| Windows or Linux, NVIDIA GPU with 6 GB or more video memory | The **CUDA** build, and an NVIDIA driver from version 525 on | Both models run on the GPU. |
| Windows or Linux, any other GPU (AMD, Intel, NVIDIA under 6 GB) | The **Vulkan** build, and a Vulkan driver (on Linux: `libvulkan1` and `mesa-vulkan-drivers`) | Both models run on the GPU. Integrated graphics help less than a separate card. |
| Windows or Linux, no GPU | The **CPU** build | Speech is still quick but cleanup takes a few seconds. You may prefer cleanup off; the raw transcript is pasted instead. |

Allow about 4 GB of free disk for the two models and the app. While Dixi runs, the models take
about 3 GB of memory. On an 8 GB machine speech works, but cleanup is tight: the cleanup model
competes with everything else you have open. Below 16 GB Dixi starts with Memory set to Light, which
frees the cleanup model after 10 idle minutes; turning cleanup off is also a reasonable choice.

## Features

| Feature | How to use it |
|---|---|
| **Push to talk** | Hold fn (Right Ctrl on Linux and Windows), speak, release. A tone when recording starts and stops, and a small pill at the bottom of the screen shows your level. The text is pasted where your cursor is and stays on the clipboard. Press Return to send it to Claude. |
| **Cleanup** | Fillers go, punctuation comes, "first... second... third" becomes a numbered list, and "take three, no I meant two" becomes "take two". It never answers a question you dictated; it only writes it down. |
| **Raw mode** | Tray > *Settings* > untick *Clean up the text* to paste exactly what was heard. *Last heard* > *Paste it as spoken* swaps the last paste for what you said. |
| **Board** | Every dictation: what was heard, what was pasted, and what the cleanup changed. Tray > *Open Dixi*. |
| **Learn from a mistake** | Tray > *Last heard* > *Fix a word in it…*, fix the text, press *Learn this correction*. The fix applies to every future dictation. Or tell Claude: "dictation wrote Tyrone, I meant Tiran". |
| **Custom dictionary** | Tray > *Settings* > *Words and corrections…*: one name or term per line, spelled your way. |
| **Your own cleanup rules** | Tray > *Settings* > *Cleanup rules…*: edit the prompt (`~/voice-dictate/cleanup_prompt.md`) and run the 17 checks against it. Tell it to write British English, keep every "um", or never make lists. |
| **Toggle mode** | For long dictations: tray > *Settings* > *Tap the key to start and stop*. Tap to start, tap to stop, Escape to cancel. |
| **Settings** | Hotkey, cues, language (14, or auto-detect), clean or verbatim, paste or clipboard only, paragraph breaks, dictate in pieces, quiet other audio, memory (Keep ready or Light), the graphics card, the pill, start at login. Tray > *Settings* > *All settings…*; stored in `~/voice-dictate/settings.toml`. |
| **Runs on your GPU** | Metal on a Mac, CUDA or Vulkan on Windows and Linux, CPU when there is no GPU. About shows which one is in use and the device (for example "CUDA · NVIDIA GeForce RTX 4070"). A GPU build that cannot start the GPU falls back to the CPU and says why. Settings > *Use the graphics card* > Off forces the CPU in a GPU build. |
| **Spoken punctuation** | "new paragraph", "period", "comma", and emails as "name at domain dot com". |
| **Paragraph breaks** | A new paragraph is pasted with a key press between the paragraphs, so a chat box starts a new line instead of sending. Settings > *Paragraph breaks*: ⌘ Return (the Mac default, which Claude Code takes in most terminals), ⇧ Return (the default elsewhere), ⌥ Return, Control J, or paste as is. |
| **Dictate in pieces** | Start the next dictation within 20 seconds and it carries on the last one: the right space or line break, and lists keep their numbers. Settings > *Dictate in pieces*: Off, 10 s, 20 s or 1 min. |

Tray icon: 🎙 ready · 🔴 recording · ⏳ transcribing.

## Things to say to Claude

- "Set up voice dictation"
- "Is my dictation working?"
- "Dictation isn't pasting anything"
- "The fn key opens the emoji picker when I dictate"
- "Dictation keeps writing *Dagon* instead of *Dagan*"
- "Add Supabase, Drizzle and Trigger.dev to my dictation dictionary"
- "Make the dictation cleanup keep my exact wording and only fix punctuation"
- "Switch dictation to toggle mode"
- "Set dictation to auto-detect the language"
- "Show me my last five dictations"
- "Move my dictation setup to this new machine"

## Troubleshooting

Ask Claude first; the skill has a doctor that finds the broken piece and names the fix. The usual ones, Mac first:

| Symptom | Fix |
|---|---|
| No tray icon | The app is not running: open Dixi (or `open -a Dixi`). On a notched Mac it may be hidden behind the notch; hide some other menu bar icons. |
| Holding fn does nothing, no tone, no pill | System Settings > Privacy & Security > **Accessibility** (and Input Monitoring, if listed) > turn on Dixi. This permission resets after some macOS updates. When it is missing the tray menu starts with *Allow Accessibility…*. |
| fn also opens the emoji picker or Apple dictation | System Settings > Keyboard > *Press 🌐 key to* > **Do Nothing**. The installer sets this; log out and in if it did not stick. |
| Tones and pill, but nothing pasted | System Settings > Privacy & Security > **Microphone** > turn on Dixi. Also quit any other dictation tool that listens for fn. |
| Every dictation pastes twice | The old version is still loaded. Ask Claude to migrate, or run `scripts/install.sh --migrate`. |
| Text lands in the wrong window | It pastes where the keyboard focus is. Click the terminal first; the text is still on the clipboard. |
| It keeps misspelling a name | Tray > *Last heard* > *Fix a word in it…* once, or ask Claude to teach it. |
| Windows or Linux on CPU: cleanup takes seconds | Expected without a GPU. Tray > *Settings* > untick *Clean up the text*, or install the CUDA or Vulkan build if you have a GPU (see "Which build do I download?"). |
| GPU build, but About says CPU | The GPU could not be started, and About gives the reason. The usual ones are the next two rows. Also check that Settings > *Use the graphics card* is not Off. |
| CUDA build: "driver too old" or "insufficient driver" | Update the NVIDIA driver to version 525 or later (`nvidia-smi` shows the version), then restart Dixi. Or install the Vulkan build instead. |
| Vulkan build: "Vulkan not found" or no device | Install the GPU's Vulkan driver. On Linux: `sudo apt install libvulkan1 mesa-vulkan-drivers` (NVIDIA cards use the NVIDIA driver), and `vulkaninfo --summary` should list your GPU. On Windows, install the latest driver from the GPU maker. Or install the CPU build. |
| Linux: hotkey or paste flaky | Wayland limits global hotkeys and synthetic keystrokes. Log in with an X11 session; the text is always on the clipboard. |

Run the checks yourself:

```bash
bash ~/.claude/skills/dixi-transcriber/scripts/doctor.sh    # what is wrong and how to fix it
bash ~/.claude/skills/dixi-transcriber/scripts/test.sh      # end-to-end check with a test clip
```

## Under the hood

The app is [Tauri 2](https://tauri.app) with a Rust core and a Svelte 5 front end (`app/`). One
engine thread owns both models and serves each dictation as a job: audio in, raw transcript and
cleaned text out, with timings and the list of changes the cleanup made. The hotkey is a global
key listener, audio is captured and resampled to 16 kHz, and the result is put on the clipboard and
pasted with Cmd+V (Ctrl+V elsewhere). Anything implausible from the cleanup (empty, runaway,
duplicated, truncated) is replaced by the raw transcript, so a dictation is never lost.

Everything the app knows lives as plain files in `~/voice-dictate/`: `settings.toml`,
`cleanup_prompt.md`, `dictionary.txt`, `corrections.txt` (one `wrong -> right` per line),
`history.jsonl` and the two models under `models/`. The companion Claude Code skill reads the same
files to install, diagnose and repair. Releases are built by `.github/workflows/release.yml` on
every `v*` tag: a DMG for Apple silicon, and for Linux (AppImage, plus a `.deb` of the CPU build)
and Windows (installer) one CPU, one CUDA and one Vulkan build each.

## The models, and why they work well locally

[Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) does the
listening. It is a 450-million-parameter model, Apache 2.0, built as a FastConformer encoder with a
small Transformer decoder and trained on 14 languages. The Q8_0 GGUF is 528 MB and transcribes a
sentence in 30 to 50 ms on an M-series GPU. On the public ASR leaderboards its accuracy sits within
a point of models four times its size, so for dictation there is nothing to gain from a bigger one.

[Qwen3-4B-Instruct-2507](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507) does the cleanup. It
is a 4-billion-parameter instruction model in 4-bit GGUF, 2.5 GB on disk. It has one narrow,
deterministic job: turn one transcript into clean text under a fixed set of rules. A small model
with greedy decoding is enough for that, and faster than a large one. The rules prompt is computed
once at startup and kept in the model's cache, so each dictation pays only for the words you spoke.
It generates about 85 tokens a second on an M-series GPU, which is why cleanup takes a few tenths
of a second.

Local is possible now because both models are small enough to sit in a laptop's memory together,
about 3 GB, and because they run on the GPU through llama.cpp-family runtimes: transcribe.cpp for
speech and llama.cpp for text, with Metal on a Mac and CUDA or Vulkan elsewhere. The work is also
the easy kind: short bursts of a few seconds, not a long conversation with a growing context.

| Model | Size on disk | Memory | Time per dictation | License |
|---|---|---|---|---|
| Cohere Transcribe 2 Nano, Q8_0 GGUF | 528 MB | about 0.5 GB | 30 to 50 ms | Apache 2.0 |
| Qwen3-4B-Instruct-2507, Q4_K_M GGUF | 2.5 GB | about 2.5 GB | 0.15 to 0.45 s | Apache 2.0 |

Times are per utterance on an M-series Mac, measured with the engine's own command line on clips
of 3 to 11 seconds.

## License and author

MIT. Made by Tiran Dagan <tiran@tirandagan.com>.

## Acknowledgements

- [Cohere](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) for Transcribe 2 Nano,
  Apache 2.0, and [handy-computer](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf)
  for the GGUF conversion.
- The [Qwen team](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507) for Qwen3-4B-Instruct-2507,
  Apache 2.0, and [unsloth](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF) for the GGUF.
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and
  [llama.cpp](https://github.com/ggml-org/llama.cpp), the runtimes that make this run on a laptop
  GPU. Both MIT.
- [OpenWhispr](https://github.com/OpenWhispr/openwhispr), whose "the speaker is never talking to
  you" framing the cleanup prompt borrows.
