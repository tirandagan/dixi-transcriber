# Talking to Claude Code without sending my voice anywhere

**Cover image:** `docs/cover.webp`
**Alt text:** A dark boarding-pass card that reads "Push-to-talk dictation. Dixi. Hold fn, speak, release. 100% on-device", with an orange speech-bubble mark on the stub.

**Inline image (after "It learns your names from your own fixes"):** `docs/screens/board.png`
**Alt text:** The Dixi Board window: a table of dictations with what was heard, what was pasted, how long each took, and a side panel showing one correction, Dagon changed to Dagan, learned from the user's own fix.

---

Somewhere in the last year a lot of coders stopped typing to their AI assistants and started talking to them. It makes sense. A request to Claude Code is a paragraph of plain English, and most people can say a paragraph in a fraction of the time it takes to type one. Hold a key, describe the change, let go.

One dictation app became the usual way to do this. It did two things well. It heard you accurately, and it cleaned you up: the ums went away, punctuation appeared, and a sentence that wandered came out as a tidy request. It was a subscription, and the audio and the text went to a server, where they were stored and used.

I use Claude Code all day and I wanted the same thing with nothing leaving the machine. So I built it. It is called Dixi. It is free and open source.

## What it does

Hold fn, speak, release. The words land in the terminal, cleaned up, with the cursor at the end. Press Return to send. The text also stays on the clipboard in case it landed somewhere you did not mean.

Cleanup is what makes dictation usable for work. Fillers go and punctuation comes. "First... second... third" becomes a numbered list, and "take three, no I meant two" becomes "take two". It never answers a question you dictated; it only writes it down. Say "what's the capital of France" and you get "What's the capital of France?" and nothing more.

## Everything runs on the laptop

Two models do the work, and both sit on your own GPU.

Speech is Cohere Transcribe 2 Nano. It has 450 million parameters, is released under Apache 2.0, and was trained on 14 languages. The quantized file is 528 MB. On an M-series Mac it transcribes an utterance in 30 to 50 milliseconds. On the public leaderboards its accuracy sits within a point of models four times its size, so for dictation there was nothing to gain from a bigger one.

Cleanup is Qwen3 4B Instruct in 4-bit, 2.5 GB on disk. It has one narrow job: take one transcript and apply a fixed set of rules. A small model with greedy decoding is enough for that, and it is faster than a large one. The rules prompt is computed once at startup and kept in the model's cache, so each dictation only pays for the words you spoke. Cleanup takes 0.15 to 0.45 seconds.

Both run through llama.cpp-family runtimes, transcribe.cpp for speech and llama.cpp for text, with Metal on a Mac. Together they take about 3 GB of memory. This is possible now because two models this small are good enough for the job, and because a laptop GPU can hold both at once.

Add the two numbers up and the text appears about when you expect it to. There is no account, no server and no subscription. It works on a plane.

## It learns your names from your own fixes

Every dictation tool I have used misspells my surname. Dixi has a board that lists every dictation: what it heard, what it pasted, and what the cleanup changed. When something is wrong I open the last one, fix the text, and press Learn. The fix becomes a line in a plain text file, `corrections.txt`, written as `wrong -> right`, and it applies to every future dictation. The dictionary is another text file, one name or term per line.

I can also just tell Claude Code: "dictation wrote Tyrone, I meant Tiran". The companion skill edits the same file.

Nothing it learns is hidden. You can open the files, read them, and delete a line you disagree with.

## The cleanup rules are a Markdown file

The rules the cleanup model follows live in `~/voice-dictate/cleanup_prompt.md`. Open it in any editor. Want British spelling? Add a line. Want it to keep every "um" because you are transcribing an interview? Add a line there too. The app has a Rules window that runs 13 test cases against the prompt, so you can check that a change did what you meant before you rely on it.

## How it was built

Dixi is written in Rust with Tauri 2, with a Svelte front end for the few windows it has, and released under MIT. One engine thread owns both models and serves each dictation as a job: audio in, raw transcript and clean text out, with timings and the list of changes. If the cleanup produces something implausible (empty, runaway, duplicated, truncated), the raw transcript is pasted instead, so a dictation is never lost.

## What it does not do yet

Dixi runs on macOS with Apple silicon, and the timings above were measured there on a machine with 16 GB of memory. Windows and Linux builds are in progress. On a machine without a GPU, speech is still quick but cleanup takes a few seconds, and turning cleanup off is a fair choice.

Key chords for the hotkey just landed, so you can bind a modifier plus a key instead of fn when fn is taken. On Linux, Wayland limits global hotkeys and synthetic paste, so the text is always on the clipboard.

There are no benchmarks against other apps and I do not plan to run any. The numbers above come from the engine's own command line on clips of 3 to 11 seconds.

## Install

Open Claude Code in any folder and say: "Set up voice dictation from https://github.com/tirandagan/dixi-transcriber". That is the whole install. Claude fetches the repo, installs the app and about 3 GB of models, runs a test, and tells you the two permissions macOS makes you grant by hand.

Repo: https://github.com/tirandagan/dixi-transcriber
