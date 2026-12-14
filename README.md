# voice-dictate

<a href="https://github.com/tirandagan/voice-dictate"><img src="./docs/cover.webp" width="600" alt="Voice Dictate: hold fn, speak, release. Talk to Claude Code with local models, no subscription." /></a>

Talk to Claude Code instead of typing. Hold **fn**, speak, let go: your words appear in the terminal,
cleaned up and ready to send.

## Why

- **No subscription.** Does what Wispr Flow and similar tools charge $10 to $15 a month for, free.
- **Everything stays on your Mac.** Speech recognition and cleanup run on the Apple GPU. Nothing you
  say leaves the machine, and it works offline.
- **Fast.** About 0.1 s to transcribe, under half a second more to clean up.
- **You own the cleanup.** The system prompt that turns rambling speech into a tidy message is a text
  file. Change it and the tool behaves the way you want.
- **It learns your words.** Names, emails and jargon it gets wrong once, it gets right afterwards.

## Install

Open Claude Code (any folder) and say:

> Set up voice dictation from https://github.com/tirandagan/voice-dictate

That is the whole install. Claude fetches this repo, puts the skill in `~/.claude/skills/voice-dictate`,
checks what is already on your Mac, installs only what is missing (Hammerspoon, sox, a Python
environment and about 3.5 GB of models), runs a test, and tells you the two permissions macOS makes
you grant by hand: Accessibility and Microphone for Hammerspoon. Requires macOS on Apple silicon and
[Homebrew](https://brew.sh). First install takes a few minutes.

<details>
<summary>Instructions for Claude (and for installing by hand)</summary>

1. `git clone https://github.com/tirandagan/voice-dictate ~/.claude/skills/voice-dictate`
   (if the folder exists, `git -C ~/.claude/skills/voice-dictate pull` instead).
2. Read `~/.claude/skills/voice-dictate/SKILL.md` and follow its workflow: `scripts/banner.sh`,
   `scripts/doctor.sh`, then `scripts/install.sh` for whatever the doctor reports missing, then
   `scripts/test.sh`. Relay the manual permission steps to the user.
3. From the next session on, the skill is registered and "set up voice dictation", "fix my
   dictation" or "add X to my dictation dictionary" trigger it directly.
</details>

## Features

| Feature | How to use it |
|---|---|
| **Push to talk** | Hold fn, speak, release. You hear a tick when recording starts and a pop when it stops. The text is pasted where your cursor is and stays on the clipboard. Press Return to send it to Claude. |
| **Cleanup** | Fillers go, punctuation comes, "first... second... third" becomes a numbered list, and "take three, no I meant two" becomes "take two". It never answers a question you dictated; it only writes it down. |
| **Raw mode** | 🎙 menu > untick *Clean up with AI* to paste exactly what was heard. |
| **Custom dictionary** | 🎙 menu > *Edit dictionary*: one name or term per line, spelled your way. Then *Reload dictionary & prompt*. |
| **Learn from a mistake** | 🎙 menu > *Correct last dictation...*, fix the text, press *Learn*. The fix applies to every future dictation. Or tell Claude: "dictation wrote Tyrone, I meant Tiran". |
| **Your own cleanup rules** | 🎙 menu > *Edit cleanup prompt*, then *Reload dictionary & prompt*. Tell it to write British English, keep every "um", or never make lists. |
| **Toggle mode** | For long dictations: set `TOGGLE_MODE = true` in `~/.hammerspoon/voice-dictate.lua`, *Reload config*. Tap fn to start, tap to stop, Escape to cancel. |
| **History** | 🎙 menu > *Open history*: every dictation with what was heard and what was pasted. |
| **Other languages** | 14 languages, or auto-detect: set `DICTATE_LANGUAGE` in `~/Library/LaunchAgents/com.voice-dictate.server.plist` (or ask Claude). |
| **Spoken punctuation** | "new paragraph", "period", "comma", and emails as "name at domain dot com". |

Menu bar icon: 🎙 ready · 🔴 recording · ⏳ transcribing.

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
- "Move my dictation setup to this new Mac"

## Troubleshooting

Ask Claude first; the skill has a doctor that finds the broken piece and names the fix. The usual ones:

| Symptom | Fix |
|---|---|
| Holding fn does nothing, no sound | System Settings > Privacy & Security > **Accessibility** > turn on Hammerspoon, then 🎙 menu > *Reload config*. This permission resets after some macOS updates. |
| fn also opens the emoji picker or Apple dictation | System Settings > Keyboard > *Press 🌐 key to* > **Do Nothing**. The installer sets this; log out and in if it did not stick. |
| Tick and pop, but nothing pasted | System Settings > Privacy & Security > **Microphone** > turn on Hammerspoon. Also quit Wispr Flow or any other tool listening for fn. |
| "Dictation failed (0)" | The server is starting (about 15 s after login) or down. 🎙 menu > *Server status*, then *Restart server*. |
| ⏳ stays on | 🎙 menu > *Reload config*. |
| Text lands in the wrong window | It pastes where the keyboard focus is. Click the terminal first; the text is still on the clipboard. |
| It keeps misspelling a name | 🎙 menu > *Correct last dictation...* once, or ask Claude to teach it. |

Run the checks yourself:

```bash
bash ~/.claude/skills/voice-dictate/scripts/doctor.sh    # what is wrong and how to fix it
bash ~/.claude/skills/voice-dictate/scripts/test.sh      # end-to-end check with a test clip
```

## Under the hood

Speech: [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano).
Cleanup: Qwen3 4B through [MLX](https://github.com/ml-explore/mlx-lm). Hotkey and paste:
[Hammerspoon](https://www.hammerspoon.org). The cleanup prompt borrows its "the speaker is never
talking to you" framing from [OpenWhispr](https://github.com/OpenWhispr/openwhispr).

MIT. Made by Tiran Dagan <tiran@tirandagan.com>.
