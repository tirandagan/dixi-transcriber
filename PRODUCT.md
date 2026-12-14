# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(The screens render in a Tauri 2 webview inside a native desktop app on macOS, Windows and Linux. The design language is the app's own, not an imitation of each OS.)

## Stack

Tauri 2 (Rust core) with a Svelte 5 front end. User's choice, 2026-12-13.

## Users

People who dictate instead of typing on a Mac or PC: developers talking to Claude Code in a terminal, and anyone who used a paid dictation tool and wants a free, private one. They are mid-task in another application when they use it; the app's own windows are visited rarely, for first-run setup, to fix a misspelling, or to adjust a setting. Not only technical users: onboarding must carry a non-developer through operating-system permissions and model downloads without jargon.

## Product Purpose

Push-to-talk dictation that runs entirely on the user's computer. Hold a key, speak, release: the words are transcribed, cleaned into a well-formed message, pasted where the cursor is and left on the clipboard. Success is a dictation the user never has to touch: right words, right punctuation, lists where they spoke lists, their corrections applied, their names spelled their way.

## Positioning

Local and free where the popular dictation apps are cloud subscriptions: speech recognition (Cohere Transcribe 2 Nano) and cleanup (Qwen3 4B) both run on the machine's own GPU, nothing leaves it, it works offline. The cleanup rules are a document the user can read and edit, and the app learns from the user's own fixes (names, emails, jargon) through a visible, editable correction list rather than a hidden model.

## Operating Context

- The target app (Claude Code in a terminal, an email, a document) has focus when dictation happens; the dictation app lives in the menu bar / system tray and shows a small floating state pill while recording and transcribing.
- The app's windows: first-run onboarding (permissions, model download, hotkey), Settings, Dictionary & Corrections, History, Cleanup prompt editor with regression cases, and the floating pill.
- Operating-system permissions the app cannot grant itself: macOS Accessibility and Microphone (Windows and Linux: microphone, and on Wayland limited global hotkeys and synthetic paste).
- Models are downloaded once (about 0.5 GB speech + 2.5 GB cleanup) and cached.
- Today's data lives in `~/voice-dictate/` as cleanup_prompt.txt, dictionary.txt, corrections.txt (wrong -> right pairs) and history.jsonl; the new app may change the formats (Markdown for prompt and settings) but must import this content.
- A companion Claude Code skill installs, diagnoses and repairs the app; it reads the same files.

## Capabilities and Constraints

- Hotkey: fn on macOS by default, Right Ctrl on Windows and Linux, user-customizable. Hold-to-talk or tap-to-toggle; Escape cancels; short audio cues at start and stop.
- Cleanup pipeline preserved from the current product: rules prompt + dictionary + corrections, never answers what was dictated, implausible output falls back to the raw transcript. Cleanup can be switched off (raw transcript).
- Learning: "correct the last dictation" diffs the user's fix against what was pasted and stores exact pairs and new terms; the user can see and edit everything learned.
- History: every dictation with what was heard, what was pasted, fallback reason and timings; any entry can be used to teach.
- Prompt editor runs the regression cases so a rule change can be checked.
- Latency targets: about 0.1 s transcription, under 0.5 s cleanup on Apple silicon.
- Menu/tray is the main control; its structure is open to redesign ("smarter as an application").
- Undecided: exact menu structure; whether settings are Markdown or structured; Linux Wayland behaviour.

## Brand Commitments

- Name: Dixi (app); repo and Claude Code skill: dixi-transcriber (github.com/tirandagan/dixi-transcriber). Author: Tiran Dagan <tiran@tirandagan.com>. MIT.
- Binding visual constraint from the owner (2026-12-13): match the palette of the owner's GitHub project cards: navy grounds #0A0E1C and #111830, accents orange #FB923C and teal #2DD4BF; faces Space Grotesk, Inter, JetBrains Mono. Dark-first.
- Voice: plain, direct, no hype; says what is happening ("Hold fn to dictate").

## Evidence on Hand

- Working prior version (Hammerspoon + Python) with measured timings: transcription 0.1 to 0.2 s, cleanup 0.1 to 0.5 s on an M-series Mac.
- 13 regression cases for the cleanup prompt in `assets/eval_cleanup.py`; real history in `~/voice-dictate/history.jsonl`; the author's dictionary and corrections.
- GitHub card art for the project in `docs/cover.webp` (the palette source).
- No testimonials, no benchmarks against competitors, no pricing: do not invent any.

## Product Principles

1. The dictation is the product; the windows exist to make it right and then get out of the way.
2. Nothing leaves the machine, and the interface should make that legible without boasting.
3. Everything the app learned or was told is visible and editable text, never a hidden state.
4. A non-developer must finish first-run setup unaided; a developer must never feel slowed by it.
5. Speed is felt: state changes (recording, transcribing, pasted) are shown the instant they happen.

## Accessibility & Inclusion

Keyboard-operable throughout (the audience includes people who dictate because typing is hard). Audio cues have a visual counterpart (the pill). Respect OS reduced-motion settings.
