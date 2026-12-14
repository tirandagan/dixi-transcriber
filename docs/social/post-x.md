<!-- Image to attach: docs/cover.webp -->
<!-- Alt text: Dark boarding-pass card: "Push-to-talk dictation. Dixi. Hold fn, speak, release. 100% on-device." -->

## Single post

Dixi: push-to-talk dictation for Claude Code. Hold fn, speak, release. Speech and cleanup run on your Mac's GPU: 30 to 50 ms, then 0.15 to 0.45 s. No account, no server, no subscription. Rust + Tauri, MIT.
https://github.com/tirandagan/dixi-transcriber

## Optional thread (3 posts)

1/ Coders started talking to their AI assistants instead of typing. The popular app for that is a subscription, and your audio and text go to a server. I built Dixi to do the same job with nothing leaving the machine. Free, MIT.

2/ Two small models on your own GPU: Cohere Transcribe 2 Nano for speech (30 to 50 ms) and Qwen3 4B for cleanup (0.15 to 0.45 s), through llama.cpp. About 3 GB of memory. It learns your names from your own corrections, and the rules are a Markdown file.
<!-- Image: docs/screens/board.png. Alt: The Dixi Board window listing dictations with timings and one learned correction, Dagon to Dagan. -->

3/ Mac with Apple silicon today. Windows and Linux builds in progress. Hotkey chords just landed. Install: open Claude Code and say "Set up voice dictation from https://github.com/tirandagan/dixi-transcriber". That is the whole install.
