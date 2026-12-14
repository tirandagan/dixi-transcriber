# Dixi setup video

[Watch the narrated video](configure-narrated.mp4) · [Listen to the voice alone](audio/narration/take.mp3)

The owner chose **Patrick Audiobook v3** (ElevenLabs `eleven_v3`). His continuous read
keeps the pauses between instructions, especially the short beats between “hold the key,”
“talk,” and “let go.” The [original candidate](audio/narration/candidates/patrick-audiobook-v3.mp3)
and `take.mp3` are byte-for-byte identical.

## Script

> Setting up Dixi takes about a minute. First, your Mac asks for three permissions, so that Dixi can hear you and paste what you say. Then the two models download, just once, and from then on, nothing you say ever leaves this machine. Pick the key you'd like to hold, have a look through the settings, and add any names it should spell your way. After that, it's simple: hold the key, talk, and let go. And if it ever gets a word wrong, fix it once, and Dixi remembers.

## Voice measurements

`ffprobe` measured **31.040 s** of mono MP3 at 44.1 kHz. On the original mono take,
`ebur128=peak=true` measured **−15.8 LUFS** integrated, **2.0 LU** loudness range
and **−0.6 dBTP** true peak.

`silencedetect=noise=-40dB:d=0.15` found 15 pauses. Times are in seconds from the
start of the MP3. Add 0.600 s for the video timeline. Each value is rounded independently.

| Start | End | Pause |
|---:|---:|---:|
| 1.866 | 2.503 | 0.637 |
| 7.809 | 8.503 | 0.693 |
| 10.920 | 11.286 | 0.365 |
| 12.103 | 12.258 | 0.154 |
| 14.639 | 15.785 | 1.146 |
| 17.237 | 17.525 | 0.288 |
| 18.715 | 18.980 | 0.265 |
| 21.338 | 22.166 | 0.828 |
| 22.642 | 22.868 | 0.226 |
| 23.350 | 23.802 | 0.452 |
| 24.444 | 24.792 | 0.348 |
| 25.190 | 25.476 | 0.287 |
| 26.020 | 27.032 | 1.013 |
| 28.609 | 28.810 | 0.202 |
| 29.708 | 29.897 | 0.189 |

## Picture and timing

The voice starts at **0.600 s** and finishes at **31.640 s** at its recorded speed.
The picture ends at **32.640 s**, one second later. Applying `setpts=1.25*(PTS-STARTPTS)`
to the [silent source](configure.mp4) stretches 24.467 s to about 30.58 s.
At 25 fps, `tpad` holds the final frame for about 2.06 s.

The 1.25× limit keeps the screens in order but leaves some actions ahead of the
corresponding words. For example, the model download click lands at 4.125 s and
Patrick introduces the models around 9.10 s. The final correction remains visible
through “Dixi remembers.”

## Sound effects

Each effect follows the original screen action at 1.25× its source timestamp.
Levels are relative to each effect normalized to 0 dBFS peak before the master gain.
The paste tick retains the previous cue sheet’s −14 dB setting.

| Source (s) | Video (s) | Sound and action | Level |
|---:|---:|---|---:|
| 0.5, 1.0, 1.6 | 0.625, 1.250, 2.000 | Open Accessibility, Input Monitoring and Microphone settings | −30 dB |
| 2.8 | 3.500 | Continue to Models | −30 dB |
| 3.3 | 4.125 | Download models | −30 dB |
| 5.8 | 7.250 | Continue to Hotkey | −30 dB |
| 6.8 | 8.500 | Change hotkey | −30 dB |
| 8.8 | 11.000 | Continue | −30 dB |
| 9.8 | 12.250 | Done | −30 dB |
| 10.3 | 12.875 | Settings tab | −30 dB |
| 11.8 | 14.750 | Words tab | −30 dB |
| 12.7 | 15.875 | Add a term field | −30 dB |
| 12.8–13.6 | 16.000–17.000 | Type “Tauri” | −26 dB |
| 13.7 | 17.125 | Add | −30 dB |
| 14.4 | 18.000 | Save dictionary | −30 dB |
| 15.3 | 19.125 | Board tab | −30 dB |
| 16.2 | 20.250 | Dixi start tone, Listening | −16 dB |
| 16.9 | 21.125 | Dixi stop tone, Transcribing | −16 dB |
| 17.8 | 22.250 | Select new dictation | −30 dB |
| 18.5 | 23.125 | Teach a correction | −30 dB |
| 19.1 | 23.875 | Open correction editor | −30 dB |
| 19.3–20.5 | 24.125–25.625 | Type the correction | −26 dB |
| 20.8 | 26.000 | Learn this correction | −30 dB |
| 21.3 | 26.625 | Paste tick as the row shows Learned | −14 dB |

## Mix and delivery checks

The [music bed](audio/bed.mp3) runs at 0.918× tempo to cover the full video,
with 0.5 s fades at both ends and −26 dB gain. The voice ducks the music through
`sidechaincompress` with a 0.03 threshold, 6:1 ratio, 20 ms attack and 350 ms release.
Two-pass `loudnorm` targeted −16 LUFS with a −1.5 dBTP ceiling. A final −0.10 dB
gain adjustment brought the decoded AAC to target.

| Check | Measured on `configure-narrated.mp4` |
|---|---|
| `ffprobe` container | 32.640 s, two streams |
| Video | H.264, 1440 × 900, 25 fps, 816 frames, 32.640 s |
| Audio | AAC stereo, 48 kHz, 160 kb/s target, 161 kb/s measured, 32.640 s |
| `ebur128` integrated loudness | −16.0 LUFS |
| Loudness range | 2.0 LU |
| True peak | −3.8 dBTP, 2.3 dB below the ceiling |
