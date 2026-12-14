# Dixi setup narration

**Talia Warm Guide** is the voice in [the narrated video](configure-narrated.mp4). Her five sentence breaks last 0.70, 0.78, 0.89, 0.80 and 0.77 seconds. Each is longer than any pause inside a sentence. That gives the instructions a clear rhythm, with a modest 2.5 LU loudness range. She also gets to the hotkey and dictation steps earliest. [The selected take](audio/narration/take.mp3) is a byte-for-byte copy of `talia-warm-guide.mp3`.

The finished video runs **30.750 seconds** at **−16.0 LUFS integrated** and **−1.5 dBTP**. The picture uses `setpts=1.25*PTS`. The voice plays at its original speed.

## Take comparison

All four [candidates](audio/narration/candidates/) read the same 90 words. Rates include pauses and file tails. FFmpeg `silencedetect` counted interior gaps of at least 0.20 seconds below −40 dBFS. The final column gives the median length of those gaps.

| Take | Duration (s) | Words/s | Gaps | Total pause (s) | Median (s) |
|---|---:|---:|---:|---:|---:|
| Talia Warm Guide | 29.44 | 3.06 | 13 | 7.08 | 0.45 |
| Patrick Audiobook v3 | 31.04 | 2.90 | 13 | 6.75 | 0.37 |
| Thomas Ricardo Baker | 33.62 | 2.68 | 0 | 0.00 | — |
| Wyatt Seasoned Mentor | 38.13 | 2.36 | 20 | 10.33 | 0.41 |

| Take | Integrated (LUFS) | Range (LU) | True peak (dBTP) | RMS (dBFS) | Centroid (Hz) | Rolloff (Hz) |
|---|---:|---:|---:|---:|---:|---:|
| Talia | −24.7 | 2.5 | −3.1 | −25.2 | 2,683 | 6,589 |
| Patrick | −15.8 | 2.0 | −0.6 | −16.1 | 1,521 | 2,627 |
| Thomas | −23.1 | 6.5 | −1.9 | −24.4 | 3,412 | 7,730 |
| Wyatt | −28.1 | 2.6 | −5.7 | −28.6 | 2,536 | 5,782 |

Measurements use the original mono files. `ebur128=peak=true` measured loudness, range and true peak. `astats` measured RMS. The spectral columns show median `aspectralstats` values for frames within 15 dB of the file RMS or louder, excluding quiet tails and most gaps.

- **Patrick** has the steadiest level and darkest balance. His 1.15-second pause after “machine” and 1.01-second pause after “let go” push the next instructions further behind the picture.
- **Thomas** has the widest level swings and the most high-frequency energy by spectral centroid. The detector found no gaps at −40 dBFS. Raising the threshold to −34 dBFS exposed 12 gaps totaling 4.52 seconds, so the zero count reflects sound between phrases.
- **Wyatt** has an even level and the slowest pace. His 20 pauses include a 1.27-second break before the hotkey. The last word would arrive over seven seconds after the slowed picture stopped moving.

The choice is based on timing, signal measurements and local transcription. These checks cannot establish how human a voice sounds to a listener.

## Narration and picture

| Speech start (s) | Script |
|---:|---|
| 0.60 | Setting up Dixi takes about a minute. |
| 2.82 | First, your Mac asks for three permissions, so that Dixi can hear you and paste what you say. |
| 7.91 | Then the two models download, just once, and from then on, nothing you say ever leaves this machine. |
| 15.08 | Pick the key you'd like to hold, have a look through the settings, and add any names it should spell your way. |
| 21.05 | After that, it's simple: hold the key, talk, and let go. |
| 25.62 | And if it ever gets a word wrong, fix it once, and Dixi remembers. |

The [silent original](configure.mp4) contains 734 frames at 30 fps. At 1.25× the original timestamps, all 734 frames play at 24 fps in 30.583 seconds. `tpad=stop_mode=clone:stop=4` holds the last frame for another 0.167 seconds. The last word ends at 29.75 seconds in the mix, measured at −55 dBFS. The MP3 already contains 0.29 seconds of trailing silence, included in the one-second hold after speech.

The screens follow the script in order. With a single slowdown factor, some actions lead the voice. The largest gap is the hotkey change at 8.50 seconds, while “Pick the key” begins at 15.08. Settings opens at 12.875 seconds and the voice mentions it around 17 seconds. The Words screen remains visible as the names instruction begins. The correction appears during the last sentence. The effects follow the visible actions throughout.

## Sound cues

Times are seconds from the first frame. Each original timestamp is multiplied by 1.25. Effect levels are relative to a 0 dBFS peak before mastering. The paste tick retains its original −14 dB setting.

| Original | Output | Action and sound | Level |
|---|---|---|---:|
| 0.5, 1.0, 1.6 | 0.625, 1.250, 2.000 | Open the three permission settings, clicks | −30 dB |
| 2.8 | 3.500 | Continue, click | −30 dB |
| 3.3 | 4.125 | Download models, click | −30 dB |
| 5.8 | 7.250 | Continue, click | −30 dB |
| 6.8 | 8.500 | Change hotkey, click | −30 dB |
| 8.8 | 11.000 | Continue, click | −30 dB |
| 9.8 | 12.250 | Done, click | −30 dB |
| 10.3 | 12.875 | Settings, click | −30 dB |
| 11.8 | 14.750 | Words, click | −30 dB |
| 12.7 | 15.875 | Term field, click | −30 dB |
| 12.8–13.6 | 16.000–17.000 | Type “Tauri” | −26 dB |
| 13.7 | 17.125 | Add, click | −30 dB |
| 14.4 | 18.000 | Save dictionary, click | −30 dB |
| 15.3 | 19.125 | Board, click | −30 dB |
| 16.2 | 20.250 | Start cue, 880 then 1320 Hz | −16 dB |
| 16.9 | 21.125 | Stop cue, 1320 then 880 Hz | −16 dB |
| 17.8 | 22.250 | New dictation row, click | −30 dB |
| 18.5 | 23.125 | Teach a correction, click | −30 dB |
| 19.1 | 23.875 | Correction editor, click | −30 dB |
| 19.3–20.5 | 24.125–25.625 | Type “Trigger.dev” | −26 dB |
| 20.8 | 26.000 | Learn this correction, click | −30 dB |
| 21.3 | 26.625 | Learned, paste tick | −14 dB |

## Mix and verification

The centered voice starts at 0.600 seconds with 7.5 dB of gain. The [music bed](audio/bed.mp3) runs at −26 dB with half-second fades and a 0.974 tempo factor to cover the ending. The voice ducks the bed through `sidechaincompress` with a 0.03 threshold, 6:1 ratio, 20 ms attack and 350 ms release.

An oversampled limiter catches transients before two-pass `loudnorm` targeting −16 LUFS and −1.5 dBTP. A final −0.11 dB trim accounts for AAC encoding. The finished file decoded without errors. A local Whisper transcription recovered all six sentences, spelling Dixi phonetically as “Dixie.”

| Check | Result on the exported MP4 |
|---|---|
| ffprobe | Two streams, both 30.750 s |
| Picture | H.264, 1440 × 900, 24 fps, 738 frames |
| Sound | AAC stereo, 48 kHz, 160 kb/s target, 161.7 kb/s measured |
| ebur128 | −16.0 LUFS integrated, 2.3 LU range, −1.5 dBTP true peak |
