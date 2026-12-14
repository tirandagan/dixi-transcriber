# Dixi on Windows 11 and Linux: hive-mind synthesis (Board 3)

Sources: the five seat reviews (`mind://tri-dao`, `mind://georgi-gerganov`, `mind://john-carmack`, `mind://chris-lattner`, `mind://jeff-dean`), `hive.md`, and `app/ARCHITECTURE.md`. Read-only. Lines marked `Paraphrase:` restate a seat's own review. None are quotes. Owner modules follow the ARCHITECTURE.md workers: engine, desktop-io, shell, ui, plus CI.

## Phase 2: cross-interrogation

**Where all five agree.** Every Windows and Linux number is a guess. The only measurements come from one M-series Mac. Paraphrase (`mind://john-carmack`): measure on the silicon you ship to before you argue about design. The harness is mostly built (`--selftest`, `asr_ms`, `clean_ms`). It has never run off a Mac.

**Where they contradict.**

1. *How to fix slow CPU cleanup.* Dao wants exact speculative decode from the transcript. Paraphrase (`mind://tri-dao`): same answer, fewer trips to slow memory. Gerganov wants a smaller cleanup model for CPU tiers, gated on the eval cases. Carmack and Dean want a deadline and cleanup off by default on CPU, and defer both model levers. Dialectic #2, Minimalism vs Platforms: more machinery for speed against a simple policy that ships now.
2. *Shape of desktop-io.* Lattner wants one `InputBackend` trait with five implementations chosen at start-up. Carmack wants one pure `plan_delivery` function with a test table and a thin executor. Dialectic #7, Inlined vs Deep Modules. Deciding variable: how many people will maintain the six OS and session combinations.
3. *What blocks release first.* Gerganov calls the duplicate ggml and the missing AVX2 floor the blocker (a SIGILL risk). Carmack predicts that the deadline and the Linux terminal paste chord fail first. Dialectic #6, Sprints vs Micro-Shipping: fix the deep build issue in isolation, or ship small user-visible fixes while measuring.
4. *Wayland paste.* Gerganov, Carmack and Lattner put the RemoteDesktop portal and libei in the plan now. Dean defers it until logs show how many users need it.
5. *Mic open latency.* Carmack refuses an always-open stream. Dean allows it as an opt-in "fast start" setting. Both measure first.

## Phase 3: deliverable

### (a) High-confidence agreements

- On CPU, cleanup decode is limited by memory bandwidth. Expect seconds, not 0.3 s (Dao, Gerganov, Dean).
- Generation has no wall-clock deadline, and the 512-token floor allows 20 s or worse tails (Dao, Carmack, Dean).
- GPU load failure ends in `Failed` with no retry. Use a ladder down to CPU, and report the backend in `Status` (all five).
  *Status 2026-12-14:* GPU builds fall back to CPU per model and report `Backend` (Metal, Cuda, Vulkan, Cpu) with the device or the reason in `get_status`, About and `--selftest`; the doctor warns when a GPU build runs on CPU.
- Vulkan is the default GPU path. CUDA is optional and only on evidence (all five).
  *Status 2026-12-14:* both ship, as separate assets beside the CPU build (`gpu-cuda`, `gpu-vulkan` features). The installer picks CUDA only for NVIDIA with 6 GB or more, Vulkan for any other GPU, else CPU; Vulkan stays the path for every GPU that is not a large NVIDIA card.
- Never make evdev or the `input` group the default Wayland hotkey. It is a system-wide keylogger (Gerganov, Carmack, Lattner, Dean).
- On Wayland, paste reports success it cannot verify, and the onboarding notice is missing (Carmack, Lattner, Dean).
- CI must compile and test Windows and Linux on every push (Carmack, Lattner, Dean, Dao).
- Thread count is never set (Dao, Gerganov, Lattner). Models are checked by size only (Gerganov, Carmack, Lattner, Dean).

### (b) Sharpest unresolved dissent: the CPU cleanup lever

*For speculative decode (Dao).* Greedy verification keeps output byte-identical, so the 13 eval cases cannot regress. Cleanup is mostly copying, so drafts from the transcript should often be accepted. It keeps the quality users see on the Mac.
*For deadline plus cleanup off on CPU (Carmack, Dean).* It costs a day. The raw fallback already exists. A new decode path adds API risk in `llama-cpp-2` before anyone knows whether the problem is real.
*Gerganov's middle path* (a smaller model) changes quality, and 13 cases is too few to judge it.
**Deciding variable:** measured CPU cleanup p95, and the draft acceptance rate on real dictations. If p95 is at or under 1.5 s, nothing is needed. If acceptance is 70% or more, build speculative decode. Otherwise keep the deadline and default cleanup off on CPU.

### (c) Prioritized plan

Ordered by value divided by effort. Items 1 to 3 are this week. S is a day or less, M a week or less, L more.

| # | Item | Why | Effort | Risk | Owner | Measurement that proves it |
|---|---|---|---|---|---|---|
| 1 | Per-stage timing in `--selftest` and `history.jsonl`: mic open, ASR, prefill, decode tokens, tok/s, paste, backend | Every later item needs these numbers | S | None | engine, shell | p50/p95/p99 per stage per machine from one `jq` line |
| 2 | Cleanup deadline, plus `max_tokens` tied to input length | Removes the 20 s+ tail. Fallback text already exists | S | Low | engine (`llm.rs`) | Key-up to paste p99 under 4.5 s over 200 CPU dictations. Deadline fallbacks under 5%. *Status 2026-12-14: a cleanup deadline pastes the raw transcript instead (`llm::clean_by`), and `max_tokens` follows the transcript's length (`max_new_tokens`); the CPU p99 is not measured yet.* |
| 3 | Linux terminal paste: Ctrl+Shift+V by window class, also set PRIMARY. Report verified or attempted | Ctrl+V types `^V` in GNOME Terminal and Konsole. The main use case fails | S | Medium | desktop-io (`paste.rs`) | 20 dictations each in 6 terminals, at least 99% delivered |
| 4 | Three-OS CI: check, test, clippy, plus a compile check of `--features vulkan` | Catches platform breaks before a tag | S | Low | CI | A deliberate error in a `cfg(windows)` branch fails the PR. *Status 2026-12-14: CPU builds on every push; the `gpu-cuda` and `gpu-vulkan` variants build on tags.* |
| 5 | Pin an AVX2/FMA/F16C floor with `GGML_NATIVE=OFF` for both crates | Avoids SIGILL and no-SIMD builds | S | Low | CI | No `zmm` in the binary. Tok/s within 10% of a native build |
| 6 | Set `n_threads` to physical cores, `n_batch` near 512 | Biggest CPU knob after SIMD | S | Low | engine | Thread sweep on hybrid Intel and Ryzen. Gen tok/s up |
| 7 | Wayland honesty: `Limited` status, onboarding notice, never a false `Pasted`. Detect Windows elevated windows too | Silent failure destroys trust | S-M | Low | desktop-io, ui | No false `Pasted` in native GTK4, Qt or elevated PowerShell |
| 8 | Cleanup default from measured warm-up tok/s | Policy by speed, not OS | S | Low | engine, ui | First 10 CPU dictations paste under 1.5 s |
| 9 | GPU fallback ladder (all, half, none), backend in `Status`, remove the `unsafe` static borrow | No more silent `Failed` | M | Medium | engine | App dictates on CPU with the Vulkan loader removed, and says so. *Status 2026-12-14: GPU to CPU per model, backend and reason in `Status`, About, `--selftest` and the doctor; the "half" step and the measurement on a machine without the loader are still open.* |
| 10 | Model SHA-256 and pinned revision. Windows Authenticode, started now | Calendar time, not code | M | Medium | engine, CI | Same-size tampered file rejected. Clean VM shows no SmartScreen block |
| 11 | Measure mic open, ring buffer in the audio callback | First syllable lost on WASAPI and PipeWire | S-M | Medium | desktop-io (`audio.rs`) | Zero lost leading phonemes over 50 trials |
| 12 | One ggml with dynamic backends, Vulkan module shipped | Two ggml versions are linked today | L | High | engine, CI | One `ggml_graph_compute` symbol. Same installer runs on AVX2, AVX-512 and a VM. *Status 2026-12-14: still two ggml copies; GPU support ships as separate CUDA and Vulkan builds instead of one image with loadable backends.* |
| 13 | Wayland hotkey via the GlobalShortcuts portal, behind one hotkey source | Only sanctioned listen-only path | M-L | High | desktop-io (`hotkey.rs`) | 20 of 20 starts in native Wayland on GNOME and KDE. Log whether release arrives |

### (d) One-day falsifiable experiment

**Hypothesis:** on a 16 GB CPU-only x86 laptop (Windows 11 and Ubuntu 24.04 X11), the current release build has cleanup p95 above 1.5 s, and decode reaches at least 60% of the machine's measured memory bandwidth.
**Procedure:** add item 1's fields. Measure bandwidth with a STREAM-style copy. Run 20 clips, 3 repeats each, at P-core and all-core thread counts. Log the draft acceptance rate a transcript-lookup drafter would have achieved. Run `nm` and `objdump` on both binaries.
**Pass (hypothesis holds):** p95 above 1.5 s and effective bandwidth at least 60%. Ship item 8, and use the acceptance rate to settle (b).
**Fail:** p95 at or under 1.5 s, so cleanup stays on and items 8 and 9 drop. Or bandwidth under 40%, so the bottleneck is threads or SIMD, and items 5 and 6 move to the top.

### (e) Do not do yet

- Custom kernels or tuning inside llama.cpp.
- CUDA as the default, ROCm, SYCL, ARM64 builds, Flatpak or Snap. *Status 2026-12-14: CUDA ships as an opt-in build, chosen only for NVIDIA with 6 GB or more; CPU stays the default asset.*
- Evdev or ydotool as the default path. An always-open microphone.
- Swapping the cleanup model before the eval set grows past 13 cases.
- fn key on PC keyboards, new hotkey features, GBNF grammars, server or hedged-request designs, source-available runtimes such as MAX.

DONE synthesis
