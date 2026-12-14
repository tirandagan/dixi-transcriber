# Dixi launch artwork

Use the PNGs for posting. Each SVG contains the original Dixi logo and outlined type so it renders offline without installed fonts. All sizes are in pixels.

| PNG | SVG source | Size | Use |
| --- | --- | --- | --- |
| [x-launch-1600x900.png](x-launch-1600x900.png) | [x-launch-1600x900.svg](x-launch-1600x900.svg) | 1600 × 900 | X launch post |
| [x-speed-1600x900.png](x-speed-1600x900.png) | [x-speed-1600x900.svg](x-speed-1600x900.svg) | 1600 × 900 | X post on transcription time before cleanup |
| [x-names-1600x900.png](x-names-1600x900.png) | [x-names-1600x900.svg](x-names-1600x900.svg) | 1600 × 900 | X post on learning names |
| [x-rules-1600x900.png](x-rules-1600x900.png) | [x-rules-1600x900.svg](x-rules-1600x900.svg) | 1600 × 900 | X post on editing Markdown cleanup rules |
| [x-files-1600x900.png](x-files-1600x900.png) | [x-files-1600x900.svg](x-files-1600x900.svg) | 1600 × 900 | X post on local storage |
| [linkedin-1200x627.png](linkedin-1200x627.png) | [linkedin-1200x627.svg](linkedin-1200x627.svg) | 1200 × 627 | LinkedIn launch post |
| [facebook-1200x630.png](facebook-1200x630.png) | [facebook-1200x630.svg](facebook-1200x630.svg) | 1200 × 630 | Facebook launch post |
| [reddit-1280x720.png](reddit-1280x720.png) | [reddit-1280x720.svg](reddit-1280x720.svg) | 1280 × 720 | Reddit launch post with platforms and license |
| [og-1200x630.png](og-1200x630.png) | [og-1200x630.svg](og-1200x630.svg) | 1200 × 630 | Open Graph link preview |

## Suggested alt text

- **x-launch-1600x900** — Dixi · Hold fn. Speak. Release. Dictation for Claude Code that never leaves your machine. The terminal shows “Why did the build fail?”
- **x-speed-1600x900** — Dixi · Speech to text takes 30 to 50 ms on an M-series Mac, on-device.
- **x-names-1600x900** — Dixi learns names from your fixes. Tehran and Turan become Tiran. Dagon becomes Dagan.
- **x-rules-1600x900** — Dixi · The editable cleanup_prompt.md file shows three sample rules. Drop filler words. Fix punctuation. Keep file names as spoken.
- **x-files-1600x900** — Dixi · The ~/voice-dictate folder contains settings.toml, cleanup_prompt.md, dictionary.txt, corrections.txt, history.jsonl and models/.
- **linkedin-1200x627** — Dixi · Hold fn. Speak. Release. Dictation for Claude Code that never leaves your machine. The terminal shows “Why did the build fail?”
- **facebook-1200x630** — Dixi · Hold fn. Speak. Release. Talk, let go, and the words appear. Nothing leaves your computer. The pasted message reads “See you at noon.”
- **reddit-1280x720** — Dixi · Hold fn. Speak. Release. Local dictation for Claude Code on macOS, Linux and Windows. Free under the MIT license.
- **og-1200x630** — Dixi · Push-to-talk dictation. Hold fn. Speak. Release. 100% on-device.

## Export

Run this command in the artwork directory to rebuild all nine PNGs with librsvg.

```sh
for source in *.svg
do
  rsvg-convert "$source" -o "${source%.svg}.png"
done
```
