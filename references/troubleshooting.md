# Dixi troubleshooting

Run `scripts/doctor.sh` first; it names the failing piece and the fix. This guide covers what the
doctor cannot see, mostly things that happen only when a person actually holds fn and speaks.

## How the pieces connect

```
hotkey down ──> Dixi (rdev key listener) ──> start tone, pill appears, mic capture (cpal, 16 kHz)
hotkey up   ──> stop tone ──> engine thread:
                   Cohere Transcribe 2 Nano (models/cohere-transcribe-2.0-nano-Q8_0.gguf)
                   ──> corrections.txt replacements ──> Qwen3-4B (models/Qwen3-4B-Instruct-2507-Q4_K_M.gguf)
                       with cleanup_prompt.md + dictionary.txt + corrections ──> validators (fallback to raw)
            <── text ──> clipboard ──> Cmd+V / Ctrl+V into the focused window ──> history.jsonl
```

Useful commands and places:

| Action | How |
|---|---|
| Log | `tail -50 ~/voice-dictate/app.log` |
| Restart the app | tray > Quit, then `open -a Dixi` (Linux: `~/.local/bin/dixi &`) |
| Settings | Settings window, or `~/voice-dictate/settings.toml` (restart after hand edits) |
| Last dictations | Board window, or `tail -3 ~/voice-dictate/history.jsonl` |
| Reinstall | `scripts/install.sh --update` (keeps every file in ~/voice-dictate) |

## Symptom → cause → fix

### No tray icon
- **The app is not running.** `pgrep -f "Dixi.app"` prints nothing. Start it:
  `open -a Dixi`. If it quits right away, read the end of `~/voice-dictate/app.log`.
- **It is running but hidden.** On a notched Mac, macOS hides status items that do not fit, and new
  ones land nearest the notch. Hide other menu bar icons, or use a manager such as Ice or Bartender.
  Tray > *Open Dixi* is also reachable by opening the app again from Finder or Spotlight.
- **macOS refuses to open it** ("cannot be opened because the developer cannot be verified"): the
  build is not notarized. `install.sh` clears the quarantine flag; for a copy you downloaded by hand,
  `xattr -dr com.apple.quarantine /Applications/Dixi.app`, or right-click > Open once.

### Holding fn does nothing: no tone, the pill never appears
- **Accessibility not granted** (on some macOS versions Input Monitoring too). The tray menu starts
  with *Allow Accessibility…* (its tooltip says "Accessibility needed"). System Settings > Privacy &
  Security > Accessibility > enable Dixi; tray > *Allow Accessibility…* opens the pane. After a macOS update or an app reinstall
  the permission can silently reset; if the switch is already on, turn it off and on, then restart
  the app. A rebuilt or replaced app sometimes needs to be removed from the list (–) and added again.
- **Dictation is paused.** The tray menu shows *Resume listening for the key*; pick it.
- **Models are missing or still downloading.** The tray tooltip shows "Models downloading 41%".
  Wait, or tray > *Download the models…*; the doctor names a partial file.
- **Another dictation tool holds fn.** Quit it.
- **Pill turned off.** Settings > *Floating pill*. Dictation still works without it; listen for the tones.
- **External keyboard without a Globe/fn key.** Settings > Hotkey > press the new key (Right Option,
  Right Ctrl, F13...).

### fn opens the emoji picker or Apple's dictation as well
- System Settings > Keyboard > "Press 🌐 key to" must be **Do Nothing**. `install.sh` writes
  `defaults write com.apple.HIToolbox AppleFnUsageType -int 0`; log out and in if it did not apply.

### Tones and pill, but nothing is pasted
- **Microphone permission.** The pill's level bar stays flat. System Settings > Privacy & Security >
  Microphone > enable Dixi. Also check the input device in System Settings > Sound > Input.
- **Held too briefly.** Holds under 0.35 s are ignored on purpose.
- **Another key was pressed while fn was down.** That cancels the recording so fn shortcuts keep working.
- **Paste is off.** Settings > *Paste* unticked means clipboard only: Cmd+V yourself.
- **Accessibility missing** blocks the paste keystroke even when recording works. See above.

### Coming from the Hammerspoon version
- The old version's Hammerspoon module and server agent answer fn next to the app, so every
  dictation is pasted twice. The doctor reports "legacy pieces found"; run `scripts/install.sh --migrate`
  (add `--purge-legacy` to also delete its Python env and model copies, ~5 GB). Your dictionary,
  corrections, history and cleanup prompt stay.

### Text is pasted into the wrong place
- Paste goes to whatever window has keyboard focus when the key is released. Click into the Claude
  Code terminal first. The text is still on the clipboard; tray > *Paste again* also works.

### It wrote X when I said Y, or keeps misspelling a name
- The Board shows `heard` (speech model) and `pasted` (after cleanup) side by side. If heard is
  already wrong, the speech model misheard: teach a correction (tray > *Last heard* > *Fix a word in it…*, or
  `scripts/teach.sh "wrong" "right"`), or speak slower. If heard is right and pasted is wrong, fix the
  cleanup: add the term in Words and corrections, or adjust the rules in Cleanup rules and run the checks.

### Linux
- **Wayland:** global hotkeys and synthetic keystrokes are restricted, so the hotkey and auto-paste
  are best effort. The text always lands on the clipboard. For reliable use log in with an X11
  session ("Ubuntu on Xorg" at the login screen). The onboarding window warns when it detects Wayland.
- **AppImage does not start:** install FUSE 2 (`sudo apt install libfuse2`, on 24.04 `libfuse2t64`).
- **No tray icon on GNOME:** install the AppIndicator extension (`gnome-shell-extension-appindicator`).
- **Default hotkey** is Right Ctrl; change it in Settings.

### Uninstall the app
```
osascript -e 'quit app "Dixi"'; rm -rf /Applications/Dixi.app
rm -f ~/Library/LaunchAgents/com.tirandagan.dixi.plist ~/Library/LaunchAgents/Dixi.plist
rm -rf ~/voice-dictate        # your dictionary, corrections, history, prompt and the models
# Linux: rm ~/.local/bin/dixi ~/.config/autostart/*dixi*.desktop
```
