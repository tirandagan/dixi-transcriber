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

## Picture and timing

Patrick’s unedited take starts at **0.300 s** and ends at **31.340 s**. The video
ends at **32.340 s**, leaving one second to read the learned correction.

I used Whisper’s English small model to identify the words and FFmpeg’s
`silencedetect=noise=-35dB:d=0.35` to measure the pauses between sentences.
A shorter pass at 0.12 s located the two clause breaks in S4. The first word
crosses −35 dB about 0.082 s into the take.

The table shows the frame visible at each spoken onset in the finished MP4.
The picture cuts on the frame containing the onset, at most 0.030 s early.
A 1.60× factor stretches one second of source motion to 1.60 seconds.

| Sentence or clause | MP3 start (s) | Video speech start (s) | Picture start (s) | Screen shown at speech start | Segment factor |
|---|---:|---:|---:|---|---|
| S1 · Setting up Dixi | 0.082 | 0.382 | 0.000 | Permissions, first frame | Freeze |
| S2 · First, your Mac asks | 2.503 | 2.803 | 2.800 | Accessibility, Input Monitoring and Microphone | 1.60× + hold |
| S3 · Then the two models download | 8.526 | 8.826 | 8.800 | Models, both downloads listed | 1.60× + hold |
| S4a · Pick the key | 15.795 | 16.095 | 16.067 | Hotkey, Fn changes to Right Ctrl | 1.00× |
| S4b · Have a look through the settings | 17.530 | 17.830 | 17.800 | Settings, Right Ctrl and dictation options | 1.00× |
| S4c · And add any names | 18.980 | 19.280 | 19.267 | Words, dictionary and corrections | 1.00× |
| S5 · After that, it’s simple | 22.169 | 22.469 | 22.467 | Board, Ready to dictate | 1.60× + holds, then 1.00× |
| S6 · And if it ever gets a word wrong | 27.037 | 27.337 | 27.333 | Teach a correction, editor open | 1.00× |

I sampled the [silent source](configure.mp4) twice per second, then checked the
transitions frame by frame. The source is 1440 × 900 at 30 fps. Models first
appears at 2.967 s, Hotkey at 6.033 s, Settings at 10.400 s, Words at 12.067 s,
the Board returns at 15.733 s and the correction editor opens at 18.933 s.

The edit holds the last Permissions and Models frames for about 1.25 s and
2.36 s respectively. S4 trims idle frames and skips the “Try it now” detour
so the key change, Settings and saved dictionary entry all fit at normal speed.
S5 holds Ready until “hold the key” and keeps Listening visible through “talk.”
It cuts 0.467 s of idle time after the paste. S6 trims the last 0.533 s of the
source, leaving the Learned row visible for 2.67 s.

## Sound effects

The effects follow the visible actions in each retimed segment. Levels are
relative to each effect’s normalized peak before master gain. Clicks on screen
changes fall at the end of any hold.

| Video time (s) | Sound and action | Level |
|---:|---|---:|
| 4.133, 4.667, 5.333 | Open Accessibility, Input Monitoring and Microphone settings | −30 dB |
| 8.800, 9.933 | Continue to Models, download both models | −30 dB |
| 16.067, 16.800 | Continue to Hotkey, change key | −30 dB |
| 17.800, 19.267 | Open Settings, then Words | −30 dB |
| 20.133 | Focus the term field | −30 dB |
| 20.267–20.734 | Type “Tauri” | −26 dB |
| 21.000, 21.867 | Add the term, save the dictionary | −30 dB |
| 22.467 | Return to the Board | −30 dB |
| 24.400 | Dixi start tone, first Listening frame | −16 dB |
| 25.800 | Dixi stop tone, first Transcribing frame | −16 dB |
| 26.533, 27.333, 27.800 | Select the dictation, open Teach a correction, select the word | −30 dB |
| 28.067–28.867 | Type “Trigger.dev” | −26 dB |
| 29.333 | Learn this correction | −30 dB |
| 29.667 | Paste tick as the Learned row appears | −14 dB |

## Mix and delivery checks

The [music bed](audio/bed.mp3) runs at 0.926× tempo with 0.5 s fades and
−26 dB gain. The voice ducks it through `sidechaincompress` with a 0.03
threshold, 6:1 ratio, 20 ms attack and 350 ms release. Two-pass `loudnorm`
targeted −16 LUFS with a −1.5 dBTP ceiling. A final −0.10 dB adjustment
brought the decoded AAC to target.

I checked all eight onset frames in the encoded file and compared the decoded
audio with the two original cue waveforms. Both tones start on the matching
status change, at frames 366 and 387 counting from zero.

| Check | Measured on `configure-narrated.mp4` |
|---|---|
| `ffprobe` container | 32.340 s, two streams |
| Video | H.264, 1440 × 900, 15 fps, 485 frames, 32.333 s |
| Audio | AAC stereo, 48 kHz, 160 kb/s target, 160.4 kb/s measured, 32.340 s |
| `ebur128=peak=true` integrated loudness | −16.0 LUFS |
| Loudness range | 2.0 LU |
| True peak | −3.8 dBTP, 2.3 dB below the ceiling |
