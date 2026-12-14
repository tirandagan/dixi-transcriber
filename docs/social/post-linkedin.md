<!-- Image to attach: docs/cover.webp -->
<!-- Alt text: A dark boarding-pass card that reads "Push-to-talk dictation. Dixi. Hold fn, speak, release. 100% on-device", with an orange speech-bubble mark on the stub. -->
<!-- First comment: https://github.com/tirandagan/dixi-transcriber -->

I built a dictation app for Claude Code that never sends your voice anywhere. Free, MIT, and the models live on your Mac.

Hold fn, speak, release. The words land in the terminal, cleaned up: fillers gone, punctuation in, a rambling sentence turned into a tidy request. Press Return to send.

Two small models do the work on your own GPU. Speech takes 30 to 50 ms per utterance and cleanup 0.15 to 0.45 s, measured on an M-series Mac. No account, no server, no subscription. It works on a plane.

It learns your names from your own corrections. Fix the last dictation once and the fix is a line in a text file you can read. The cleanup rules are a Markdown file you can edit, with 13 test cases to check a change.

Not done yet: Windows and Linux builds are in progress. Hotkey chords just landed.

Install: open Claude Code and say "Set up voice dictation from" followed by the repo link. Link in the first comment.
