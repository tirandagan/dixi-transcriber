# Setup video: narration and sound

Source: `docs/configure.mp4` (24.47 s, silent). Output: `docs/configure-narrated.mp4` (same video
stream, AAC audio added). Voice: ElevenLabs "River - Relaxed, Neutral, Informative"
(`eleven_multilingual_v2`, stability 0.7). Clips are in `audio/narration/`.

## Script

| Start (s) | On screen | Line | Clip length (s) |
|---|---|---|---|
| 0.2 | Permissions page, each Open settings clicked, all three turn Granted | Three permissions first. This is macOS asking, not Dixi. | 3.53 |
| 3.9 | Models page, both models download and turn Ready | Two models download once. Nothing leaves this machine. | 3.07 |
| 7.2 | Hotkey page, Change, the key capture, Right Ctrl appears | The hotkey is yours to pick. | 1.49 |
| 10.5 | Settings page | Every setting, on one page. | 1.63 |
| 12.4 | Words page, "Tauri" typed and added to the dictionary | Add a name once, spelled your way. | 1.95 |
| 14.6 | Board, just before a dictation | Hold the key and speak. | 1.39 |
| 17.1 | Board, the new dictation row appears | Two soft tones mark start and stop. | 2.14 |
| 19.4 | Teach a correction: "trigger" fixed to "Trigger.dev", Learn | Fix a word once, and Dixi remembers it. | 2.18 |

Total speech 17.4 s; the last line ends at 21.6 s, about 2.9 s before the video ends.

## Sound effects

| Time (s) | Sound | Level |
|---|---|---|
| 0.5, 1.0, 1.6 | Click: Open settings (Accessibility, Input Monitoring, Microphone) | -16 dB |
| 2.8 | Click: Continue | -16 dB |
| 3.3 | Click: Download models | -16 dB |
| 5.8 | Click: Continue | -16 dB |
| 6.8 | Click: Change (hotkey) | -16 dB |
| 8.8 | Click: Continue | -16 dB |
| 9.8 | Click: Done, open the Board | -16 dB |
| 10.3 | Click: Settings tab | -16 dB |
| 11.8 | Click: Words tab | -16 dB |
| 12.7 | Click: Add a term field | -16 dB |
| 12.8 to 13.6 | Typing "Tauri" | -14 dB |
| 13.7 | Click: Add | -16 dB |
| 14.4 | Click: Save dictionary | -16 dB |
| 15.3 | Click: Board tab | -16 dB |
| 16.2 | Dixi start cue (880 Hz then 1320 Hz, 70 ms each, 0.2 amplitude): status shows Listening | as in the app |
| 16.9 | Dixi stop cue (1320 Hz then 880 Hz): status shows Transcribing | as in the app |
| 17.8 | Click: the new 04:22 row | -16 dB |
| 18.5 | Click: Teach a correction | -16 dB |
| 19.1 | Click: into the correction editor | -16 dB |
| 19.3 to 20.5 | Typing the correction | -14 dB |
| 20.8 | Click: Learn this correction | -16 dB |
| 21.3 | Paste tick: the row relights as Learned | -14 dB |

Levels are relative to each effect normalized to 0 dBFS peak, before the final loudness pass.

## Mix

- Bed: `audio/bed.mp3` (ElevenLabs music, 30 s instrumental), -22 dB, 0.5 s fade in and out,
  ducked under speech with `sidechaincompress` (threshold 0.03, ratio 6, attack 20 ms, release 350 ms).
- Two-pass `loudnorm` to -16 LUFS target, then a limiter at -1.4 dBFS.
- Measured on the output: -16.6 LUFS integrated, -1.4 dBTP true peak, sample peak -1.44 dBFS, no clipping.
