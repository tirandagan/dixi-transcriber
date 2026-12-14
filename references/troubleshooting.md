# voice-dictate troubleshooting

Run `scripts/doctor.sh` first; it names the failing piece and the fix. This guide covers what the
doctor cannot see, mostly things that happen only when a person actually holds fn and speaks.

## How the pieces connect

```
fn down ──> Hammerspoon (voice-dictate.lua) ──> sox `rec` writes ~/voice-dictate/last.wav   [Tink]
fn up   ──> SIGINT to rec                                                                      [Pop]
        ──> POST http://127.0.0.1:8765/transcribe  (server.py, launchd agent com.voice-dictate.server)
               Cohere Transcribe 2 Nano (torch, MPS)  ──>  Qwen3-4B via MLX with cleanup_prompt.txt
        <── text ──> clipboard ──> Cmd+V into the focused window (stays on the clipboard)
```

Useful commands:

| Action | Command |
|---|---|
| Server log | `tail -50 ~/voice-dictate/server.log` |
| Restart server | `launchctl kickstart -k gui/$(id -u)/com.voice-dictate.server` |
| Reload Hammerspoon | `hs -c 'hs.reload()'` or 🎙 menu > Reload config |
| Hammerspoon errors | Hammerspoon menu bar icon > Console |
| Last recording | `ls -l ~/voice-dictate/last.wav` (should be tens of KB per second spoken) |
| Transcribe a file by hand | `curl -X POST --data "$HOME/voice-dictate/last.wav" http://127.0.0.1:8765/transcribe` |

## Symptom → cause → fix

### Holding fn does nothing, no sound, icon stays 🎙
- **Accessibility not granted.** Hammerspoon cannot see key events without it. System Settings >
  Privacy & Security > Accessibility > enable Hammerspoon, then Reload config. After a macOS update or
  a Hammerspoon reinstall this permission can silently reset: re-tick it.
- **Module not loaded.** Hammerspoon console shows a Lua error. Usually a bad edit to
  `~/.hammerspoon/voice-dictate.lua` or `init.lua`; `install.sh --update` restores the skill's copy.
- **Wispr Flow (or another fn tool) is running** and grabs the key first. Quit it.
- **External keyboard without a Globe/fn key.** Change `KEYCODE` in voice-dictate.lua, e.g. 61 for
  right Option, and change `e:getFlags().fn` to `.alt`.

### Holding fn is tiring for long dictations
- Set `TOGGLE_MODE = true` in `~/.hammerspoon/voice-dictate.lua` and Reload config: tap fn to start,
  tap again to stop, Escape to cancel. In toggle mode typing while recording does not cancel it.

### fn opens the emoji picker or Apple's dictation as well
- System Settings > Keyboard > "Press 🌐 key to" must be **Do Nothing**. `install.sh` writes
  `defaults write com.apple.HIToolbox AppleFnUsageType -int 0`; log out and in if it did not apply.

### Tink and Pop play, but nothing is pasted
- **Microphone permission.** `ls -l ~/voice-dictate/last.wav` shows a file of ~44 bytes or a few KB.
  System Settings > Privacy & Security > Microphone > enable Hammerspoon (the mic is used by `rec`,
  which Hammerspoon spawns, so the permission belongs to Hammerspoon).
- **Held too briefly.** Holds under 0.35 s are ignored on purpose (`MIN_SECS`).
- **Another key was pressed while fn was down.** That cancels the recording so fn-shortcuts keep working.
- **Transcript was empty** (silence, or the mic picked nothing up). Check the input device in System
  Settings > Sound > Input.

### Alert "Dictation failed (0)" or "(500)"
- `(0)` = server not reachable. `scripts/doctor.sh`, then `launchctl kickstart -k ...`. The server
  needs ~15 s after login or restart to load both models; the 🎙 menu's Server status tells you when.
- `(500)` = the server threw. `tail -50 ~/voice-dictate/server.log`. Common causes: the models are not
  in the cache while the agent runs with `HF_HUB_OFFLINE=1` (run
  `~/voice-dictate/.venv/bin/python <skill>/scripts/hf_models.py ensure`); a corrupt WAV because `rec`
  was killed instead of interrupted; out of memory (close heavy apps or set `DICTATE_CLEANUP=0`).

### Text is pasted into the wrong place
- Paste goes to whatever window has keyboard focus when fn is released. Click into the Claude Code
  terminal first. The text is still on the clipboard: Cmd+V where you meant it.

### It wrote X when I said Y
- `tail -3 ~/voice-dictate/history.jsonl`. Each line has `raw` (what the speech model heard) and
  `text` (what the cleanup produced). If `raw` is already wrong, the speech model misheard: speak a
  little slower, or use raw mode to see it unfiltered. If `raw` is right and `text` is wrong, fix the
  cleanup: add the term to `dictionary.txt` (spelling) or adjust `cleanup_prompt.txt` (behaviour), then
  🎙 menu > Restart server.
- `fallback` in that line is non-null when the cleanup's output was rejected (empty, runaway,
  duplicated, truncated) and the raw transcript was pasted instead. Occasional is normal; frequent
  means the prompt confuses the model on your kind of input.

### It keeps misspelling a name or email
- Teach it once: 🎙 > Correct last dictation..., fix the text, Learn. Or
  `bash <skill>/scripts/teach.sh "Tyrone the Gun" "Tiran Dagan"`. The pair goes to
  `~/voice-dictate/corrections.txt` and is applied to every future dictation; the right spelling goes
  to `dictionary.txt`. Check with `tail -1 ~/voice-dictate/history.jsonl` (a `"mode": "learn"` line).
- A correction is exact: it fixes a mishearing that repeats. If the name comes out differently each
  time, say it slower or spell it ("Dagan, D-A-G-A-N"), then teach the spelled form too.
- Emails: the prompt turns "name at domain dot com" into name@domain.com. If the domain itself is
  misheard, teach the domain ("tyrandagun.com" -> "tirandagan.com").

### The cleanup mangles what I said
- It dropped words it should have kept: tighten rule 1 of `~/voice-dictate/cleanup_prompt.txt`, restart
  the server, and run `~/voice-dictate/.venv/bin/python ~/voice-dictate/eval_cleanup.py` to see the six
  regression cases. Add the sentence that failed to `CASES` in eval_cleanup.py so it stays fixed.
- Technical names come out wrong (e.g. "drizzle" as "drizzel"): the speech model has no custom vocabulary.
  Say the term slowly, spell it, or paste it after. The cleanup prompt can be told to prefer specific
  spellings (add a line: `Spell these as written: Drizzle, BeAware, Supabase.`), at a small latency cost.
- Want the raw transcript: untick 🎙 menu > Clean up with AI (per session) or set `DICTATE_CLEANUP=0`
  in the plist (permanent, also frees ~2.5 GB of memory).

### First dictation after login is slow or fails
- Model loading takes ~15 s after launchd starts the server. The LaunchAgent has `RunAtLoad`, so this
  normally finishes before you need it. `warmup.wav` exists so the first real request is already warm.

### Memory or battery
- The server holds ~3.5 GB (both models) while idle on the GPU. If that matters, set `DICTATE_CLEANUP=0`
  (~1 GB) in `~/Library/LaunchAgents/com.voice-dictate.server.plist`, then
  `launchctl bootout gui/$(id -u)/com.voice-dictate.server; launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.voice-dictate.server.plist`.

### `hs` command not found or "can't access Hammerspoon message port"
- The CLI comes with the Homebrew cask at `/opt/homebrew/bin/hs`. The message-port error means
  Hammerspoon is running but `require("hs.ipc")` did not run: open the Hammerspoon console, fix the Lua
  error it shows, Reload config. It also appears for one second during a reload; retry.

### Uninstall
```
launchctl bootout gui/$(id -u)/com.voice-dictate.server
rm ~/Library/LaunchAgents/com.voice-dictate.server.plist ~/.hammerspoon/voice-dictate.lua
# remove the require("voice-dictate") line from ~/.hammerspoon/init.lua
rm -rf ~/voice-dictate
# models: ~/.cache/huggingface/hub/models--CohereLabs--cohere-transcribe-2.0-nano and models--mlx-community--Qwen3-4B-Instruct-2507-4bit
```
