# Release notes

What changed in each Dixi release, newest first. The release workflow copies a version's section
into the GitHub release, so every user-visible change goes here in the same commit that makes it,
under **Unreleased** until it ships. Plain words, for the people who use the app.

## Unreleased

## 0.2.0 · 2026-12-14

- Board: drag the header edges to resize the Time, Heard, Took and State columns (within limits);
  the widths are remembered on this machine.

- About opens in its own small window (no title bar, a big X to close, scrollable), from the tray
  and from the "?" in the app's header.
- Board: times show AM and PM; Select… lets you delete chosen dictations, Clear all… empties the
  history, both with a confirmation on the page.

- Tray: "Last heard" is a flyout with the text wrapped on short lines, Fix a word, Paste again and
  Paste as spoken; the status line is gone, and the top row appears only when the models or a
  permission are missing.
- Paragraph breaks: a spoken "new paragraph" becomes a blank line (shipped cleanup prompt), and
  when pasting, Dixi presses a key chord between paragraphs (Settings > Paragraph breaks: paste as is by
  default, since a paste keeps its blank lines in Claude Code; or ⇧ Return, ⌥ Return, Control J, ⌘ Return) so the app in front gets a line
  break rather than a sent message.

- Tray menu reorganized: status and any action needed at the top; the last dictation with Fix / Paste
  again / Paste as spoken; one Settings flyout for hold or tap, cleanup, quiet audio, Words, Rules and All settings;
  About and Quit at the bottom.

Never miss a press
- Press the key again while the last dictation is still being transcribed and Dixi starts listening
  at once. Dictations paste in the order you spoke them, and the pill says how many are still in
  progress.
- The microphone stays ready between dictations and keeps the moment just before you press, so the
  first word is no longer clipped. It is released while Dixi is paused and is never held open on a
  Bluetooth headset (that would drop it to call quality).
- A cleanup that takes too long no longer holds your words back: Dixi pastes what it heard instead.
  If the speech engine stops answering it is restarted and your recordings are transcribed again.
- While the models load, the pill says so and your words are kept until they are ready.
- On macOS the hotkey keeps working after the system pauses the key listener.

The pill says what happened
- When a dictation does not paste, the pill says why: too short, nothing heard, the microphone sent
  silence, only filler words, cancelled, paste blocked (your words are on the clipboard), or pasted
  without cleanup. Each comes with what to do about it.
- While you speak, the pill shows live level bars and how long you have been recording.

Dictate in pieces
- A dictation started within 20 seconds of the last one carries it on: it is pasted with the right
  space or line break, and the cleanup keeps its "and" or "or" and its list numbers. Settings >
  "Dictate in pieces" sets the window (Off, 10 s, 20 s or 1 min).

Paragraph breaks
- Say "new paragraph" and the text gets a blank line. When pasting, Dixi presses a key between
  paragraphs so the app in front starts a new line instead of sending the message: Settings >
  "Paragraph breaks" (⌘ Return on a Mac, ⇧ Return elsewhere, or ⌥ Return, Control J, or paste as
  is).

Keep my words
- The Board and the pill show how many edits each dictation got, and every edit names the rule that
  made it. "That edit was wrong" takes it back (with Undo): it removes the correction pair behind it,
  or tells Dixi to keep those words as spoken from now on.
- "Paste as spoken" (tray > Last heard, and on the Board) replaces the last paste with what you
  actually said, without the cleanup.
- Removing a saved pair in Words takes effect at once, with Undo, and Words lists the edits you
  asked Dixi to keep as spoken.

A shorter tray menu
- "Last heard" opens the last dictation, wrapped on short lines, with Fix a word in it, Paste it
  again and Paste it as spoken.
- One Settings flyout holds hold or tap, cleanup, quiet audio, Words, Rules and All settings. The
  top of the menu is used only when the models or Accessibility are missing.

Memory and battery
- New setting, Memory: Keep ready, or Light. Light frees the cleanup model after 10 idle minutes and
  loads it again the moment you press the key; a dictation that beats it is pasted as heard. Macs
  with less than 16 GB of RAM start in Light.
- Dixi uses about half the memory it did with both models ready, and no longer wakes up while idle.
- About shows how much memory Dixi is using on this machine.

Runs on your GPU on Windows and Linux
- Windows and Linux releases now come in three builds: CUDA for NVIDIA cards with 6 GB or more,
  Vulkan for any other GPU, and CPU. Speech and cleanup both run on the GPU in the GPU builds.
- The installer picks the build for your machine on Linux and keeps it when it updates;
  `install.sh --gpu cuda|vulkan|cpu` chooses another. The README says which file to download by hand.
- About shows where the models run, for example "CUDA · NVIDIA GeForce RTX 4070". A GPU build that
  cannot start the GPU (a driver that is too old, no Vulkan driver) runs on the CPU and says why.
- In a GPU build, Settings > "Use the graphics card" > Off keeps both models on the processor.
- The doctor names the installed build and where the models run, and warns, with the reason, when a
  GPU build is running on the CPU.

Setup
- The permission rows refresh the moment you come back from System Settings and say "then come
  back" while waiting; Input Monitoring is marked optional.

## 0.1.1 · 2026-12-14

Hotkey
- The first fn press after switching apps (full-screen apps included) is no longer ignored. The key
  library read "pressed" or "released" from whether the whole modifier state grew or shrank; it now
  reads the key's own bit.
- Opening the tray menu no longer swallows the next press, and a press that lands while the previous
  dictation is still being cleaned up is no longer cancelled as a short tap.
- `~/voice-dictate/app.log` records every hotkey edge and state change, and `scripts/hotkey-stress.py`
  drives the app with synthetic presses to check them.

Corrections and names
- Correction pairs are applied to what the cleanup model sees and again to what it writes. Before,
  they only reached the text pasted when the model was off.
- A name the speech model spells a different way each time (Tehran, Turan for Tiran) is mapped to the
  dictionary spelling when it sounds like exactly one dictionary name and is not a common word.
  Adding a real word to Words protects it.
- The model no longer stretches a multi-word pair onto a lone word ("Tyrone" stays "Tiran", not the
  full name).
- `dixi --clean "text"` runs any sentence through the text pipeline.

App
- Quiet other audio while dictating: mutes the speakers and pauses Music or Spotify while you talk,
  restores both afterwards. Off lets a video or a call be transcribed.
- About: author, license, models, engines and every library with its license.
- The microphone test shows a progress bar.
- The pill and the board follow the dictation state again (a naming mismatch had kept them on
  "Ready"), and the pill shows over full-screen apps.
- The tray menu stays open while the status refreshes.

Install and build
- The installer removes the old app, its login item and its permission entries before placing a new
  version, so a stale grant never looks on while doing nothing. Permissions are asked again.
- Linux (AppImage, deb) and Windows (installer) builds: transcribe.cpp is built as a shared library so
  one ggml ships per image. CI builds all three platforms.

## 0.1.0 · 2026-12-14

- First release: macOS on Apple silicon. Hold fn, speak, release; the text is pasted and stays on the
  clipboard. Cohere Transcribe 2 Nano for speech, Qwen3 4B for cleanup, both on-device.
- Tray menu, floating pill, Board (history), Words (dictionary and corrections), Rules (the cleanup
  prompt with its regression cases), Settings (hotkey and chords, hold or toggle, cues, language).
- Install through Claude Code with one sentence, or from the DMG.
