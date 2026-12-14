# Dixi: architecture contract

Tauri 2 (Rust core) + Svelte 5 (SvelteKit, static adapter) front end. One binary, macOS Apple silicon
first, Windows and Linux (X11) second. Replaces the Hammerspoon + Python version; the Claude Code
skill `dixi-transcriber` at the root of github.com/tirandagan/dixi-transcriber installs and repairs it. This file is the contract between the five workers;
change it only by agreement (leave a note in `## Changes`).

Proven on this Mac (2026-12-13, scratch spikes): `transcribe-cpp` 0.6 transcribes a 3.4 s clip in
30-40 ms on Metal with the Q8_0 GGUF; `llama-cpp-2` 0.1.161 with Qwen3-4B-Instruct-2507 Q4_K_M
cleans in 0.14-0.46 s with the 458-token system prompt KV-cached once (model load 0.25 s). Both are
plain `cargo build`; Metal is automatic on aarch64-apple-darwin.

## Layout

```
app/
  src/                      Svelte 5 front end (SvelteKit, adapter-static, SPA)
    routes/+page.svelte      Board (history)        routes/words, rules, settings, onboarding, pill
    lib/api.ts               typed invoke() wrappers + event subscriptions (the only IPC entry point)
    lib/mock.ts              browser mock of the same API (when not inside Tauri) for design review
    lib/tokens.css           design tokens (see the surface brief / DESIGN.md)
  src-tauri/
    src/main.rs, lib.rs      Tauri bootstrap, state wiring            (owner: shell)
    src/commands.rs          #[tauri::command] layer per the IPC below (owner: shell)
    src/tray.rs, pill.rs     tray menu, floating pill window           (owner: shell)
    src/settings.rs          Settings struct, load/save settings.toml   (owner: shell)
    src/state.rs             DictationState machine + channels         (owner: shell)
    src/hotkey.rs            rdev listener thread, hold/toggle/escape   (owner: desktop-io)
    src/audio.rs             cpal capture + rubato resample -> 16 kHz f32 (owner: desktop-io)
    src/cues.rs              start/stop tones via rodio                 (owner: desktop-io)
    src/paste.rs             arboard + enigo paste, keep on clipboard   (owner: desktop-io)
    src/permissions.rs       macOS Accessibility / Input Monitoring / mic checks, open settings (owner: desktop-io)
    src/asr.rs               transcribe-cpp session                     (owner: engine)
    src/llm.rs               llama-cpp-2 cleaner with cached prefix     (owner: engine)
    src/cleanup.rs           prompt assembly, dictionary, corrections, validators, learn (owner: engine)
    src/models.rs            model catalog, download with progress, verify (owner: engine)
    src/store.rs             ~/voice-dictate files: history.jsonl, dictionary, corrections, prompt (owner: engine)
    src/engine.rs            the engine thread: owns asr+llm, serves Job -> Outcome (owner: engine)
    Info.plist               NSMicrophoneUsageDescription, LSUIElement  (owner: shell)
    tauri.conf.json, capabilities/                                      (owner: shell)
```

Each worker owns its files; touch another worker's file only to fix a compile error at the seam,
and say so in your DONE report. `Cargo.toml` dependencies: add what you need under your own
`# owner:` comment block; do not remove others'.

## Data directory and formats (compatible with the skill's scripts)

`$DATA = ~/voice-dictate/` on every OS (`dirs::home_dir()`).

| File | Format | Notes |
|---|---|---|
| `settings.toml` | TOML, `Settings` below | written by the app; missing = defaults |
| `cleanup_prompt.md` | Markdown; the whole file is the system prompt | first run: if `cleanup_prompt.txt` exists, copy its content; else write the default (`assets/cleanup_prompt.txt` at repo root) |
| `dictionary.txt` | one term per line, `#` comments | unchanged |
| `corrections.txt` | one `wrong -> right` per line, `#` comments | unchanged |
| `history.jsonl` | one JSON object per line, `HistoryEntry` below | append-only; old lines without `id`/`acknowledged` are read with defaults |
| `models/` | `cohere-transcribe-2.0-nano-Q8_0.gguf`, `Qwen3-4B-Instruct-2507-Q4_K_M.gguf` | from HF `handy-computer/cohere-transcribe-2.0-nano-gguf` and `unsloth/Qwen3-4B-Instruct-2507-GGUF`; sizes 528 MB and 2.50 GB |
| `app.log` | plain text, rotated at 5 MB | |

## Settings

```rust
#[derive(Serialize, Deserialize, Clone)] pub struct Settings {
  pub hotkey: Hotkey,            // default: macOS {key:"fn"}, else {key:"right_ctrl"}; a chord such as cmd+shift+b
  pub mode: Mode,                // Hold | Toggle (default Hold)
  pub cues: bool,                // default true
  pub language: String,          // "en" | "auto" | ISO code of the 14 (default "en")
  pub cleanup: bool,             // default true
  pub transcript_style: Style,   // Clean | Verbatim (default Clean)
  pub paste: bool,               // default true (false = clipboard only)
  pub pill: bool,                // show the floating pill (default true)
  pub autostart: bool,           // default true after onboarding
  pub onboarded: bool,
  pub memory: Memory,            // Ready | Light; missing = detected: Light under 16 GB of RAM, else Ready
}
pub struct Hotkey { pub key: String /* rdev::Key name, e.g. "fn", "right_ctrl", "f13", "key_b", "space" */,
  #[serde(default)] pub modifiers: Vec<String> /* "ctrl" | "alt" | "shift" | "meta", left/right folded; empty = bare key */ }
// Serialized (JSON and settings.toml) with an extra derived `label` ("⇧⌘B", "⌃⌥Space", "fn", "Right Ctrl";
// "Ctrl+Shift+B" off macOS), ignored when read. fn and a bare modifier key (right_ctrl) never take modifiers.
```

## Core types

```rust
pub enum DictationState { Idle{reason: Option<Reason>}, Recording{since: Instant}, Transcribing, Pasted{text: String, reason: Option<Reason>}, Error{msg: String, reason: Option<Reason>}, Paused }
pub enum Reason { TooShort, Silence, Muted, FillerOnly, Cancelled, Escaped, Busy, Paused, PasteBlocked, ClipboardOnly, Fallback(String), Mic } // words: Reason::view(key) -> ReasonView
pub struct Job { pub pcm16k: Vec<f32>, pub raw_only: bool, pub seconds: f32 }
pub struct Outcome { pub raw: String, pub text: String, pub fallback: Option<String>, pub asr_ms: u32, pub clean_ms: u32, pub changes: Vec<Change> }
pub struct Change { pub from: String, pub to: String, pub source: ChangeSource } // Correction | Dictionary | Cleanup
pub struct HistoryEntry { pub id: String /* ulid */, pub ts: String /* RFC3339 local */, pub raw: String, pub text: String,
  pub mode: String /* "clean"|"raw"|"learn" */, pub fallback: Option<String>, pub asr_ms: u32, pub clean_ms: u32,
  pub acknowledged: bool, pub changes: Vec<Change>,
  // learn entries only:
  pub pasted: Option<String>, pub corrected: Option<String>, pub corrections: Option<Vec<String>>, pub terms: Option<Vec<String>> }
pub struct LearnResult { pub corrections: Vec<String> /* "wrong -> right" */, pub terms: Vec<String> }
pub enum ModelStatus { Missing, Downloading{ bytes: u64, total: u64 }, Present, Loading, Loaded, Failed(String) }
pub struct Status { pub state: String, pub asr: ModelStatus, pub llm: ModelStatus, pub permissions: Permissions, pub hotkey: Hotkey, pub mode: Mode, pub version: String }
pub struct Permissions { pub accessibility: PermState, pub input_monitoring: PermState, pub microphone: PermState } // Granted | Denied | Unknown | NotNeeded
```

## Engine API (engine worker; shell calls these)

```rust
// engine.rs: one thread owns both models (neither context is Send). Shell talks to it over channels.
pub struct EngineHandle { /* Sender<EngineMsg> */ }
pub enum EngineMsg {
  Transcribe { job: Job, reply: oneshot::Sender<Result<Outcome, String>> },
  Dictate { job: Job, reply: Replier },   // the state loop's path: DictationReply::Heard(Heard) then ::Done(Result<Outcome>)
  Learn { pasted: String, corrected: String, reply: oneshot::Sender<Result<LearnResult, String>> },
  Reload { reply: oneshot::Sender<Result<(), String>> },     // re-read prompt/dictionary/corrections, rebuild prefix
  Eval { reply: oneshot::Sender<Result<Vec<EvalCase>, String>>, progress: Sender<EvalCase> },
  SetLanguage(String), SetStyle(Style), SetSettings(Settings),
  Prewarm,                       // key down: in Light mode, reload a freed cleanup model on a helper thread
  Unlearn { edit: RuleEdit, reply: oneshot::Sender<Result<HistoryEntry, String>> }, // keep my words
}
pub fn start_engine(data_dir: PathBuf, settings: Settings, status_tx: Sender<EngineEvent>) -> EngineHandle;
// handle.busy_for() -> Option<Duration> (time on the current dictation); handle.restart() -> Result<(), String> (max 3 per 10 min)
pub enum EngineEvent { Asr(ModelStatus), Llm(ModelStatus) }
// models.rs
pub fn model_status(data_dir: &Path) -> (ModelStatus, ModelStatus);
pub fn download_models(data_dir: PathBuf, progress: Sender<(ModelKind, u64, u64)>) -> Result<(), String>; // resumable, verifies size
// cleanup.rs is the reference for prompt assembly, corrections, output hygiene and learning:
pub fn build_system_prompt(prompt: &str, dictionary: &[String], corrections: &[(String,String)], language: &str) -> String;
pub fn wrap_transcript(raw: &str) -> String;
pub fn apply_corrections(text: &str, pairs: &[(String,String)]) -> String;
pub fn sanitize(out: &str) -> String;
pub fn implausible(raw: &str, out: &str) -> Option<&'static str>;
pub fn learn_pairs(pasted: &str, corrected: &str) -> Vec<(String,String)>;
pub fn learn_terms(pasted: &str, corrected: &str) -> Vec<String>;
pub struct EvalCase { pub input: String, pub output: String, pub ms: u32, pub fallback: Option<String> }
// store.rs
pub struct Store { data_dir: PathBuf }  // read/write the files above; append_history, list_history(limit, offset), acknowledge(id), set/get dictionary, corrections, prompt
```

## Desktop I/O API (desktop-io worker; shell calls these)

```rust
// hotkey.rs
pub enum KeyEvent { Down, Up, Escape, Other }  // Other: an unrelated key down (never the chord's own modifiers)
pub fn start_hotkey_listener(initial: Hotkey, tx: Sender<KeyEvent>) -> HotkeyHandle;
// handle.set_key(Hotkey); handle.capture_next(reply) -> the next chord performed (a non-modifier key with the
// modifiers held, or a modifier/fn pressed and released alone; keys already down are ignored); handle.cancel_capture()
pub fn key_label(h: &Hotkey) -> String; // = Hotkey::label(): "fn", "Right Ctrl", "F13", "⇧⌘B"
pub fn parse_hotkey(s: &str) -> Option<Hotkey>; // "meta+shift+b", "ctrl+alt+space", "fn" (io_cli --key)
// audio.rs
pub struct Recorder;  pub fn start(&mut self) -> Result<(), String>; pub fn stop(&mut self) -> Job; pub fn level(&self) -> f32 /* 0..1 rms for the pill */
pub fn set_warm(&self, on: bool); // keep the input open between dictations (off while paused)
pub fn list_inputs() -> Vec<String>;
// cues.rs
pub struct Cues; pub fn start(&self); pub fn stop(&self); pub fn error(&self);   // non-blocking, own thread
// paste.rs
pub fn paste_text(text: &str, paste: bool) -> Result<(), String>; // set clipboard; if paste, send Cmd/Ctrl+V after 60 ms; text stays on clipboard
// permissions.rs
pub fn check() -> Permissions; pub fn open_settings(which: &str); pub fn request_accessibility();
```

macOS: fn is `rdev::Key::Function` (keycode 63) in rdev 0.5.3; do not use rdev git master (its
flagsChanged handler drops fn). Windows/Linux: `Key::ControlRight`. Hold mode: Down starts, Up stops,
any other key down cancels. Toggle mode: Down flips; Escape cancels. Minimum hold 350 ms.

## Shell responsibilities (shell worker)

- `lib.rs`: build the app; spawn hotkey listener, engine, cues; own `DictationState` behind a Mutex in Tauri state; the state loop: KeyEvent::Down -> cues.start, recorder.start, state Recording, show pill; Up -> recorder.stop -> Job -> engine Transcribe -> Outcome -> paste_text -> history append -> state Pasted (1.2 s) -> Idle. Emit every state change as event `dictation-state`.
- Tray (menu bar) menu, rebuilt on state/status change:
  ```
  ● Ready · hold fn to dictate            (disabled status line; "Listening…", "Transcribing…", "Models downloading 41%", "Accessibility needed")
  ─
  Last: "Please give credit to Tiran Da…"  (disabled, 48 chars)
  Correct last dictation…                 (opens main window on Board with the last entry selected and the teach panel open)
  Paste again
  ─
  ✓ Clean up with AI
  ✓ Hold to talk   /   Tap to toggle      (check items, exclusive)
  Pause dictation
  ─
  Open Dixi                              (main window, Board)
  Words & corrections · Rules · Settings  (main window routes)
  ─
  Download models… / Grant Accessibility…  (only when needed)
  Quit
  ```
  macOS title: 🎙 / 🔴 / ⏳ text via tray title; Windows/Linux: icon variants.
- Pill: window label `pill`, 280x44, transparent, no decorations, always on top, skip taskbar, not focusable, bottom-centre of the monitor with the cursor; shown during Recording/Transcribing and 1.2 s after Pasted; route `/pill`, receives `dictation-state` and `audio-level` events (level at 20 Hz while recording).
- Main window label `main`, 1240x820 min 960x640, hidden at launch unless `!settings.onboarded` (then `/onboarding`). macOS `LSUIElement` (no Dock icon) via Info.plist; `tauri-plugin-autostart`; `tauri-plugin-opener` for links; single instance.
- Commands (all return `Result<T, String>`; names are the contract with the UI):
  ```
  get_status() -> Status                       get_settings() -> Settings        set_settings(settings) -> Settings
  get_footprint() -> {bytes, ram}              (process footprint and installed RAM in bytes, null where unknown; About)
  list_history(limit, offset, filter?) -> Vec<HistoryEntry>   acknowledge(id)   copy_text(id)   paste_again()
  teach(pasted, corrected) -> LearnResult      reload_rules()
  get_dictionary() -> Vec<String>              set_dictionary(terms)             get_corrections() -> Vec<[String;2]>   set_corrections(pairs)
  get_prompt() -> String                       set_prompt(markdown)              run_eval() -> Vec<EvalCase>  (also emits eval-progress per case)
  download_models()  (emits model-progress {kind, bytes, total})               check_permissions() -> Permissions   open_permission_settings(which)
  capture_hotkey() -> Hotkey (waits up to 60 s) test_recording() -> Outcome (records 4 s, transcribes, no paste)
  set_paused(bool)                             open_main(route)                  quit()
  ```
  Events: `dictation-state {state, text?, detail?}`, `audio-level {rms}`, `history-added {entry}`, `learned {result}`, `model-progress`, `status-changed {status}`, `eval-progress {case}`.

## Front end (ui worker)

- `lib/api.ts` wraps every command and event above with TypeScript types mirroring the Rust structs (snake_case JSON). When `window.__TAURI_INTERNALS__` is absent, `api.ts` uses `lib/mock.ts` (realistic data from the repo's history: see `assets/eval_cleanup.py` cases and `docs/mock-history.json` which the ui worker writes) so `npm run dev` renders every screen in a browser for design review and screenshots.
- Pages: `/` Board, `/words` Dictionary & corrections, `/rules` prompt editor + eval runner, `/settings`, `/onboarding`, `/pill`. Visual world: the surface brief `.impeccable/surfaces/app-src-routes-page-svelte.md` (direction contract) and the chosen sketch `.impeccable/mocks/decision/challenger-gateboard.html`; craft floor `~/.claude/skills/impeccable/reference/craft-floor.md`. Fonts self-hosted in `static/fonts` (Space Grotesk, Inter, JetBrains Mono; fetch with `~/.claude/skills/impeccable/scripts/impeccable font-fetch <Family>`), never Google Fonts at runtime.
- Keyboard: every control reachable; Esc closes panels; `/` focuses search on the Board.

## Platform notes

- Build features in `src-tauri/Cargo.toml`: `gpu-cuda` and `gpu-vulkan` (mutually exclusive, default none = CPU build); macOS is always Metal and `build.rs` refuses either feature there. See "GPU builds" below. CI: macos-26 (arm64), windows-latest, ubuntu-22.04.
- macOS permissions: Accessibility (paste + key tap), Input Monitoring may be listed instead on some versions, Microphone (NSMicrophoneUsageDescription). The app must be a bundle with a stable identifier `com.tirandagan.dixi`.
- Linux Wayland: hotkey and paste are best-effort (X11 fine); say so in onboarding when `XDG_SESSION_TYPE=wayland`.
- Native libraries (two ggml copies). `transcribe-cpp` 0.6 vendors ggml 1.1.0 and `llama-cpp-2` 0.1.161 vendors ggml 0.26.0, so they cannot share one ggml (`llama-cpp-2/system-ggml` would hand llama a ggml it was not written for). Both static, they collide at link time on Linux and Windows. So `transcribe-cpp` is built with `shared`: libtranscribe plus its own libggml, libggml-base, libggml-cpu (and libggml-metal on macOS) are shared libraries, and llama keeps its static ggml inside the binary. Each library binds to its own ggml: macOS by two-level namespace, Windows by DLL imports, Linux because `build.rs` links with `--exclude-libs,ALL` so the binary never exports llama's `ggml_*` to interpose them (CI checks `nm -D`). `build.rs` copies the libraries, under their install names, next to the binary (for `cargo run`, `--selftest`) and into `src-tauri/native/` (gitignored), which `tauri.macos.conf.json` bundles into `Contents/Frameworks` (rpath `@executable_path/../Frameworks`), and `tauri.linux.conf.json` / `tauri.windows.conf.json` bundle as resources (`/usr/lib/Dixi`, rpath `$ORIGIN/../lib/Dixi`; next to `dixi.exe`). A `transcribe-cpp` bump that renames a dylib fails the build until `tauri.macos.conf.json` lists it. A single ggml (plan item 12) needs both crates on the same ggml revision.
- GPU builds. `gpu-cuda = ["llama-cpp-2/cuda-no-vmm", "transcribe-cpp/cuda"]`, `gpu-vulkan = ["llama-cpp-2/vulkan", "transcribe-cpp/vulkan"]`: both native libraries get the backend, so the speech model and the cleanup model both run on the GPU. The build-time decisions live in `src-tauri/build_support.rs` (included by `build.rs`, tested by `tests/build_support.rs`). Vulkan: transcribe's `libggml-vulkan` is one more shared library, staged into `native/` like the others; llama's ggml-vulkan is static in the binary; the loader (`vulkan-1.dll`, `libvulkan.so.1`) comes with the GPU driver and is not bundled. The binary links the loader directly, so a Vulkan build does not start on a machine without it (a VM without GPU drivers, a minimal Linux without `libvulkan1`): install the CPU build there. CUDA: `build.rs` also stages the CUDA runtime from `CUDA_PATH` (else `CUDA_HOME`, else `/usr/local/cuda`): `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll` on Windows (llama's ggml-cuda imports them too), `libcudart.so.12`, `libcublas.so.12`, `libcublasLt.so.12` on Linux (llama links its own copy statically there, as llama-cpp-sys-2 always does on Linux, so cuBLAS is in the Linux image twice). The NVIDIA driver library (`nvcuda.dll`, `libcuda.so.1`) is never bundled and never linked: llama's `cuda-no-vmm` and transcribe's `GGML_CUDA_NO_VMM=ON` (passed through `TRANSCRIBE_CMAKE_ARGS`, which only CI and the commands below set) leave cudart to open it at run time, so a CUDA build still starts without the driver and the engine falls back to the CPU. Kernels: `CMAKE_CUDA_ARCHITECTURES=75-virtual;86-real;89-real;120-real` (native code for RTX 30/40/50, PTX JIT on first run for GTX 16/RTX 20 and anything else). Toolkits in CI: CUDA 12.9.1 (`Jimver/cuda-toolkit` v0.2.35, network install of nvcc, cudart, cuBLAS), Vulkan SDK 1.4.341.1 (`jakoch/install-vulkan-sdk-action` v1.8.1), both pinned by commit. Release assets: `tauri build` names a GPU bundle like the CPU one, so `release.yml` renames it (`_x64-setup.exe` -> `_x64-<variant>-setup.exe`, `_amd64.AppImage` -> `_amd64-<variant>.AppImage`) and uploads it with `gh release upload`; the CPU rows still go through tauri-action. The publish job checks all eight names and writes a size table to the run summary; `allow_missing_gpu` (manual run) publishes without a failed GPU asset. `ci.yml` builds only the CPU variants on push; the four GPU builds (`cargo build --release --features gpu-*`, staged-library and `nm`/`ldd` checks, `tests/build_support.rs`) run Mondays 04:17 UTC and by hand.
  - Local commands (repo root; the GPU ones need the toolkit, none of them were run here, see the Changes entry):
    - CPU: `cd app && npm run tauri build -- --bundles nsis` (Windows) or `--bundles appimage,deb` (Linux) -> `Dixi_<v>_x64-setup.exe`, `Dixi_<v>_amd64.AppImage`, `Dixi_<v>_amd64.deb`.
    - CUDA (toolkit 12.x, `CUDA_PATH` set): `export CMAKE_CUDA_ARCHITECTURES='75-virtual;86-real;89-real;120-real' TRANSCRIBE_CMAKE_ARGS='-DGGML_CUDA_NO_VMM=ON -DCMAKE_CUDA_ARCHITECTURES=75-virtual;86-real;89-real;120-real'` (PowerShell: `$env:NAME = '...'`), then `cd app && npm run tauri build -- --features gpu-cuda --bundles nsis` (or `appimage`), then rename the bundle to `Dixi_<v>_x64-cuda-setup.exe` / `Dixi_<v>_amd64-cuda.AppImage`. `src-tauri/native/` must then list `ggml-cuda` and the three runtime libraries.
    - Vulkan (LunarG SDK, `VULKAN_SDK` set, `glslc` on PATH): `cd app && npm run tauri build -- --features gpu-vulkan --bundles nsis` (or `appimage`) -> rename to `Dixi_<v>_x64-vulkan-setup.exe` / `Dixi_<v>_amd64-vulkan.AppImage`.
    - Type-check the GPU-only Rust code on a Mac (no SDK; the native libraries stay CPU/Metal): `cd app/src-tauri && CARGO_TARGET_DIR=/tmp/dixi-gpu-check RUSTFLAGS='--cfg feature="gpu-vulkan"' cargo check --release` (same with `gpu-cuda`). Use a separate target dir: other RUSTFLAGS rebuild everything.
  - First tag run, what to check: seven build rows green; the publish summary lists all eight assets; in the Linux GPU rows' summary, `libcublasLt` appears once under `usr/lib/Dixi` and not again under `usr/lib` (linuxdeploy copying it would double the AppImage); the CUDA rows took under the 300-minute timeout. Sizes, estimated from the CUDA 12.9.1 redistributables (cuBLAS archive 890 MB Linux, 524 MB Windows; cuBLASLt alone is about 0.5 GB unpacked): the Linux CUDA AppImage will pass 500 MB (cuBLAS ships twice there), the Windows CUDA installer is near or past it; kept anyway. Vulkan assets should stay within about 20 MB of the CPU ones (v0.1.1: AppImage 83 MB, setup.exe 5 MB, deb 9 MB, dmg 9 MB).

## Changes

- 2026-12-13 initial.
- 2026-12-14 renamed to Dixi: productName "Dixi", identifier `com.tirandagan.dixi`, crate `dixi` (lib `dixi_lib`), binary `dixi`, release assets `Dixi_<ver>_aarch64.dmg`, `dixi_<ver>_amd64.AppImage`, `Dixi_<ver>_x64-setup.exe`. The data folder stays `~/voice-dictate` on every OS, so existing dictionaries, corrections, history and models carry over and the skill's scripts keep working; the skill and repo keep the name `voice-dictate`.
- 2026-12-14 repo renamed `tirandagan/dixi-transcriber`, skill folder `~/.claude/skills/dixi-transcriber`. The Hammerspoon + Python implementation (`assets/legacy/`: server.py, dictate_llm.py, eval_cleanup.py, voice-dictate.lua, the launchd plist) and `scripts/install-legacy.sh` are deleted; `app/src-tauri/src/cleanup.rs` is now the reference for the cleanup behaviour and its regression cases, wherever this file still names `dictate_llm.py` or `eval_cleanup.py`. `assets/` keeps `cleanup_prompt.txt` (embedded by cleanup.rs), `dictionary.txt` and `corrections.txt` (install.sh's starter files). `install.sh --migrate` still removes the old version from a machine.
- 2026-12-14 hotkey chords. `Hotkey` gains `modifiers` (serde default, so old `settings.toml` loads unchanged) and serializes a derived `label`; that is the whole IPC change: `get_status`, `get_settings`, `set_settings` and `capture_hotkey` return it inside `hotkey`, and the UI shows `hotkey.label` instead of formatting key names (`lib/hotkey.ts` keeps a formatter for the browser mock). The listener tracks held keys: a chord goes down when its main key is pressed with exactly its modifiers held and up when the main key or a required modifier is released; auto-repeat is ignored; bare keys (fn, Right Ctrl, F13) behave as before. `capture_hotkey` waits 60 s and cancels the pending capture on timeout. The tap only listens, so the focused app also sees a chord; Settings and onboarding say so when a letter or digit is paired with Cmd/Ctrl.
- 2026-12-14 one ggml per image: `transcribe-cpp` builds `shared`; its libraries ship beside the binary (see Platform notes, "Native libraries"). `transcribe-cpp-sys` is a direct dependency only so `build.rs` sees `DEP_TRANSCRIBE_RUNTIME_DIR`. CI builds the release binary and bundle on ubuntu-22.04 and windows-latest on every push.
- 2026-12-14 never miss a press. (1) The state loop no longer waits on the engine: a finished recording is sent with `EngineMsg::Dictate` and joins a FIFO queue, the engine's answers come back as `Msg::Engine(seq, DictationReply)`, and a press during Transcribing starts the next recording at once (Hold: its own Up ends it). Dictations paste in the order spoken, each when it and all before it are ready. `Other` keys from our own Cmd/Ctrl+V (within 250 ms of a paste) do not cancel a recording in progress. The decisions are in `state::Core` behind a `World` trait, unit-tested with a fake recorder and engine. `dictation-state` may carry `detail` for Recording/Transcribing ("Listening · 1 in progress", "Transcribing… 1 more waiting", "Loading models… your words are saved"); the pill shows it, the tray says the loading line, the board chip says LOADING MODELS. (2) `audio.rs` keeps the input stream open between dictations once the microphone is granted, with a 200 ms pre-roll put in front of each recording, reopened on default-device change or stream error; not while paused (`Recorder::set_warm`), not before the permission is granted (the first press asks), and not on Bluetooth inputs (an open Bluetooth mic drops the headset to call quality). macOS shows its microphone-in-use indicator while the stream is open. (3) Cleanup has a time budget, `clean_budget` = 3 × median of recent cleanups clamped to 2.5-6 s, checked before every generated token (fallback "slow"); the token cap is `2 × input + 64` (no 512 floor). The engine answers `Heard` first; if cleanup has not answered 1 s past the budget the loop pastes the corrected transcript itself. An engine busy 20 s on one dictation is replaced (`EngineHandle::restart`, max 3 per 10 min, then the speech model is reported Failed) and the recordings it had not heard are sent again. The release profile aborts on panic, so a panic is not caught; the restart covers hangs. (4) Vendored rdev (macOS) keeps its tap and calls `CGEventTapEnable` when it receives kCGEventTapDisabledByTimeout / ByUserInput, and listens to key events only (no mouse moves). The hotkey callback no longer logs: its lines go to a `hotkey-log` thread. `DIXI_TAP_STALL_MS` stalls the first hotkey event once, to test the re-enable. (5) `scripts/hotkey-stress.py` gains `queued` (presses 20 ms after each release) and opt-in `stall`, and documents the log lines.
- 2026-12-14 memory and battery on 8 GB laptops. **Setting** `memory: Ready | Light` (Settings, "Memory": Keep ready / Light); a file without it gets the detected default, Light under 16 GB of RAM (`models::total_ram`), Ready otherwise. **Light** frees the cleanup model (weights, KV cache, Metal buffers) 10 minutes after the last dictation (`settings::LIGHT_IDLE`; the engine's only timer, armed only while a Light model is loaded) and reports `llm: Present`. Every key-down sends `EngineMsg::Prewarm` (`state.rs`, seam touch); in Light mode a freed model is rebuilt and warmed on an `llm-load` thread (`llm::Llm`, weights plus cleaner as one `Send` value) and handed back as `Loaded`, so the engine never waits: a dictation that beats it pastes the corrected raw transcript with fallback `cleanup model warming up`. The speech model always stays. An eval loads a freed model first. **Context**: the KV cache is the system prefix plus a 1536-token transcript budget, rounded up to 256 and capped at 4096 (`llm::ctx_size`; 2304 tokens for today's 669-token prefix instead of 4096), stored as q8_0 (f16 if a backend refuses); a dictation that would not fit grows the context before it is cleaned, so nothing that fitted before is cut. The 13 eval cases give byte-identical output to the old f16/4096 cache. The llama backend is now process-wide (`OnceLock`) so the weights can be loaded more than once. **Idle wake-ups**: the state loop no longer polls every 200 ms; it sleeps until a message unless recording (20 Hz level meter) or a Pasted/Error state is waiting to expire. **About** shows "On this machine": memory in use (`get_footprint`, the Activity Monitor figure), the mode and whether the cleanup model is in memory. Measured on this Mac (M5 Pro, 24 GB, models in the page cache) with `cargo run --release --example footprint` (macOS; reads the models and history, writes nothing), 98 real dictations from history: footprint with both models ready 873 MB before, 447 MB after (resident incl. mmapped weights 3.15 GB before, 2.96 GB after); Light with the cleanup model freed 172 MB footprint, 68-143 MB resident; key-down to cleanup model ready (load, prefix, warm-up) 680-820 ms median, 876 ms max over 5 reloads, after which the first cleanup takes 185-199 ms, a normal one (without the warm-up the model is ready in ~500 ms but that cleanup takes ~285 ms); clean_ms over the 98 dictations p50/p90/max 180/534/1200 ms before, 185/539/1328 ms after (same within run-to-run noise; other builds were running). Ten load/free cycles add about 60 MB to the footprint. New commands/fields: `get_footprint`, `Settings.memory`, `EngineMsg::Prewarm`/`Loaded`; `commands.rs`/`lib.rs` touched at the seam to register the command and forward `memory` in `SetSettings`.
- 2026-12-14 keep my words. `ChangeSource` gains `SoundAlike`; `Change` gains `rule` (serde default, omitted when absent): "wrong -> right" for a correction pair, the term for a dictionary or sound-alike edit. `engine::diff_changes(raw, text, corrections, dictionary, is_common)` traces each edit: a pair in the edit, a sound-alike name, a pair the model stretched (its right side, or that side's first word, written for a word that sounds like part of its left side, as "Tyrone" -> "Tiran Dagan"), a dictionary term, else the model. New file `keep.txt` (`heard -> written`, either side may be empty, latest 30): edits rejected from the Board; `engine` appends a "do not make these edits again" note to the system prompt and the sound-alike pass skips their heard words. `EngineMsg::Unlearn { edit: RuleEdit, reply }` (`Reject(Change)`, `RemovePair`, `RestorePair`, `ForgetKept`) writes through `Store`, rebuilds the prefix and appends a `mode: "learn"` line; `HistoryEntry` gains optional `removed`, `kept`, `unkept` (omitted when absent). Every rule-file write in `store.rs` is now temp file + fsync + rename; history lines go out in one write. Commands: `paste_as_spoken() -> String` (last dictation's raw with corrections only; its history line becomes `mode: "raw"`, `fallback: "user"`), `reject_change(change) -> HistoryEntry`, `remove_correction(wrong, right)`, `restore_correction(wrong, right)`, `get_kept() -> Vec<[String;2]>`, `forget_kept(from, to)`. Events: `history-updated {entry}`, `pill-note {text, tag?}` (with `pill::flash`, the pill shows a note outside a dictation). Tray: "Paste as spoken (no cleanup)" under "Paste again", enabled when it would paste something different; the Last line ends in "· N edits". Pill: "PASTED · N EDITS". Board: edit count per row, each change names its rule with "That edit was wrong" and Undo, "Paste as spoken" on the latest. Words: removing a saved pair takes effect at once with Undo; a "Kept as spoken" list. Seam edits: `lib.rs` (handler list), `pill.rs` (`flash`), `routes/pill`, `lib/board.ts`, `lib/components/Pass.svelte`, `lib/mock-history.json` (#85 and #94 samples).
- 2026-12-14 wave 1 integrated (never miss a press + memory and battery + keep my words on one branch). **State loop**: never-miss's `Core`/`World` loop is kept; light's idle sleeping is `Core::wait(now) -> Option<Duration>`: `LEVEL_EVERY` while recording, `PENDING_EVERY` while any dictation is in the queue (the cleanup deadline and hang checks need it), until a Pasted/Error banner expires, else `None` and the loop blocks in `recv` until the next message. Light's `next_wake` is gone. Key-down's `EngineMsg::Prewarm` goes through a new `World::prewarm` (the fake counts it). **Engine**: one `Engine` with never-miss's `Busy`, `Replier`, `Dictate`, `clean_budget` and restarts, light's `llm: Option<Llm>` (replaces `cleaner`/`llm_model`), `loading`, `last_used` (also set by `Dictate`), `rules`, `own_tx` and idle timer, and keep-words's `kept` and `Unlearn`. `Engine::new` takes both `busy` and `own_tx`. Because the engine holds `own_tx`, dropping the handle's sender no longer ends an old engine, so `EngineHandle::restart` now sends `Shutdown` to the engine it replaces; it frees its models as soon as it returns from the hang. **llm.rs**: never-miss's `max_new_tokens` (`2 × input + 64`, no 512 floor) and `Stop`/`clean_by(deadline)` run inside light's prompt-sized q8_0 context; light's `max_output` is gone and `ctx_size` budgets with `max_new_tokens`; `Llm::clean_by` forwards the deadline. **Keep my words**: `Dictate`'s early `Heard` changes go through the same `diff_changes(.., is_common)` as the final outcome, so kept edits are honoured on both. **UI**: `Change.rule` and `Memory`/`Footprint` types side by side; the pill line is note, else never-miss's `detail`, else the phase.
- 2026-12-14 GPU builds (CI and packaging). Features renamed `cuda`/`vulkan` -> `gpu-cuda`/`gpu-vulkan` (no code used the old names); `gpu-cuda` takes `llama-cpp-2/cuda-no-vmm` so the binary never links the NVIDIA driver library. `build.rs` refuses both features together and either on macOS, and in a CUDA build stages cudart, cuBLAS and cuBLASLt from the toolkit into `native/` (decisions in the new `src-tauri/build_support.rs`, tests in `tests/build_support.rs`, which also checks that `release.yml` publishes all eight asset names). The `tauri.*.conf.json` files are unchanged: `native/` is already bundled whole on Windows and Linux, and macOS never has a GPU feature. `release.yml` adds CUDA and Vulkan rows for Windows and Linux, renames their bundles to the variant names, and its publish job now checks `Dixi_<v>_amd64.AppImage` (it checked the old lowercase `dixi_` name, which tauri no longer produces) plus the `.deb` and the four GPU assets, with an `allow_missing_gpu` escape for manual runs. `ci.yml` keeps CPU builds per push and runs the GPU builds weekly and by hand. Verified here (macOS, no CUDA or Vulkan SDK): `cargo build --release` and `cargo test --release` pass, both workflows pass `actionlint` (two pre-existing shellcheck info notes in the CPU build job remain); the GPU-only Rust code was type-checked with the `RUSTFLAGS='--cfg feature="gpu-vulkan"'` command in "GPU builds". Not built here: any CUDA or Vulkan native build, bundle or installer; the first tag run is the first real GPU build (checklist in "GPU builds"). The Vulkan loader is linked, not opened at run time, so a Vulkan build needs `libvulkan.so.1` / `vulkan-1.dll` to start; only the CUDA build falls back to the CPU on a machine without its driver.
- 2026-12-14 GPU builds, installer and docs side. `scripts/common.sh` owns `asset_name(version, variant)` (moved from install.sh): macOS `Dixi_<v>_aarch64.dmg`; Linux `Dixi_<v>_amd64.AppImage`, `Dixi_<v>_amd64-cuda.AppImage`, `Dixi_<v>_amd64-vulkan.AppImage`; Windows `Dixi_<v>_x64-setup.exe`, `Dixi_<v>_x64-cuda-setup.exe`, `Dixi_<v>_x64-vulkan-setup.exe`; release.yml's publish check must list the same names. The Linux ladder is `detect_gpu` -> `pick_gpu_variant(nvidia_mib, vulkan_ok)`: `nvidia-smi` memory at least `NVIDIA_MIN_MIB` (5800, a "6 GB" card) -> cuda; `vulkaninfo --summary` with a DISCRETE or INTEGRATED device (llvmpipe does not count), or without vulkaninfo a real `lspci` adapter plus `libvulkan.so.1` -> vulkan; else cpu. `install.sh --gpu cuda|vulkan|cpu` overrides; `--update` keeps the installed variant, recorded with the version in `~/voice-dictate/installed-build.txt` (`variant=`, `version=`; Linux `app_version` reads it, the `.deb` at `/usr/bin/dixi` is always cpu). A release without the chosen GPU asset installs the CPU one. `--from-source` passes `--features gpu-<variant>` to `tauri build`; an auto-picked GPU variant without its SDK (nvcc; glslc and libvulkan-dev) builds CPU instead, an explicit `--gpu` stops. `doctor.sh` names the variant and, unless `--quick`, runs `--selftest` on `warmup.wav` (else `--clean`) and reads `"backend"` (a string or an object; the first of metal/cuda/vulkan/cpu in it): a GPU variant on cpu is a warn with the app's reason, or info when `gpu = "Off"`. Windows stays manual: SKILL.md and the README give the same ladder with `nvidia-smi` and `Get-CimInstance Win32_VideoController`. `scripts/test-scripts.sh` unit-tests asset names, the ladder, the nvidia-smi/vulkaninfo/lspci/selftest parsers and the recorded build. The CUDA driver floor quoted in the docs (525) assumes a CUDA 12 toolkit in release.yml.
- 2026-12-14 GPU runtime (backend detection, fallback, readouts). **Backend**: `engine::Backend { Metal, Cuda, Vulkan, Cpu }`; `Backend::built()` is Metal on macOS, else Cuda/Vulkan under the `gpu-cuda`/`gpu-vulkan` features, else none (a CPU build); `engine::gpu_build()` is true only for the two features. **Loading**: `Asr::load_on(path, backend)` asks transcribe-cpp for that backend strictly (`ModelOptions.backend`; an error when the build or machine has none) and `Asr::placement()` reads where it bound after the warm-up run (transcribe-cpp binds on the first run; `Model::backend()` returns the ggml device name, "MTL0"/"CUDA0"/"Vulkan0", so the device's `kind` is read first). `Llm::load_on(.., backend)` sets `n_gpu_layers` 1000 on a GPU and 0 on the CPU (`llm::n_gpu_layers`) and reads llama's device list: a GPU build whose GPU registered no device (no driver) loads on the CPU without an error, which is reported as a fallback ("no CUDA device found"). `Asr::load`/`Llm::load`/`load_with` keep their signatures (this build's GPU). **Fallback ladder**: `rungs(built, gpu, stuck)` is `[gpu, Cpu]`, or `[Cpu]` when the build has no GPU, the setting is Off, or the model already fell back this session; `load_on_ladder` tries each, a failed rung's error becoming the reason on the one below (for the speech model the warm-up transcription is part of the GPU rung; for the cleanup model the context and prefix decode are); `settle` remembers a new fallback per model in `GpuState.stuck`, an `Arc` on the handle, so it sticks across Light mode's unload/prewarm (the prewarm thread gets the rungs decided on the engine thread, and `Loaded` now carries `(Llm, Placement)` and the `gpu` setting it was loaded for) and across `EngineHandle::restart`. Changing the `gpu` setting clears it and reloads both models (the way to retry the GPU). **Readout**: `report(asr, llm) -> BackendReport { backend, device, detail }`: CPU if either model is on the CPU, `detail` the reason(s) (said once when both share it), naming the other model's device when they differ; kept in the handle (`EngineHandle::backend()`), updated before the model's `Loaded` status goes out, and announced with the new `EngineEvent::Backend(Backend, device)` (lib.rs, cli.rs and examples ignore it beyond refreshing the status). `get_status` gains `backend: BackendReport | null` and `gpu_build`; `dixi --selftest` and `--clean` print `"backend"`, `"device"`, `"backend_detail"`. **Setting** `gpu: Auto | Off` (serde default Auto; `set_settings` forwards a change to the engine); Settings shows "Use the graphics card" only when `gpu_build`. About shows "Backend: Metal · Apple M5 Pro" and, in a GPU build on the processor, the reason. Measured on this Mac (M5 Pro): `--selftest` reads `"backend":"Metal","device":"Apple M5 Pro"`, asr 33 ms, cleanup 217 ms; with `gpu = "Off"` (scratch HOME, models symlinked) `"backend":"Cpu","backend_detail":"GPU turned off in Settings"`, asr 74 ms, cleanup 933 ms. Until `feat/gpu-build` renames the Cargo features to `gpu-cuda`/`gpu-vulkan`, rustc warns about the unknown cfg values in `engine.rs`.
- 2026-12-14 the pill says what happened, every time. `state.rs`: `Idle`, `Pasted` and `Error` carry an optional `Reason` (struct variants now; `DictationState::IDLE` is the plain idle state). Reasons: too short (Hold, under 350 ms), silence (no words), muted (no words and the recording's peak under 0.002, i.e. the device sent silence; `Pending` keeps the peak), filler only (words, all removed by cleanup), cancelled (another key while holding), escaped (Escape), busy (the hotkey during a mic test: shown as the Recording detail), paused (the hotkey while paused: shown for a moment, then Paused again), paste blocked (paste failed, text on the clipboard; a clipboard failure has no reason and shows its message), clipboard only (`paste: false`), fallback (pasted without cleanup; each engine fallback string has its own words), mic (the microphone would not open). The words live in one place, `Reason::view(key) -> ReasonView {kind, text, hint, tag, tone}` (tone off/hot/ok), snapshotted in `state::tests::reason_copy_snapshot`; `ReasonView::sentence()` ("Too quick to catch · hold fn a little longer") is the tray's status line while the reason shows (`tray.rs` seam touch). A reason shows for 1.5 s (`REASON_FOR`). `dictation-state` gains `reason?: {kind, text, hint, tag, tone}`; an Error with a reason no longer puts its technical message in `detail`. Pause no longer shows a reason when it drops a recording. **Pill** (`pill.rs`): also shown for Error and for Idle with a reason; the window is 360 px wide (set in `pill::init`, click-through and transparent), the strip 280 px, widening to 360 px while recording and for a reason. While recording it shows five red level bars (newest level in the middle, dBFS scale -55..-12; under 0.12 they settle and breathe so the pill still reads live; reduced motion stops the breathing) and a running time ("0:04 · RELEASE FN"). The pill's own words and the meter maths are `src/lib/pill.ts` (`pillView`, `meter`, `bars`, `nextStep`), tested with `npm test` (`node --test`, `tests/pill.test.mjs`, snapshots of the pill copy and of onboarding's next-step copy). **Onboarding** "Try it" shows the reason and what to do next, with "Go to permissions" for a blocked paste or a missing microphone; it stays until the next try. **Board chip** shows `LOCAL · <TAG>` while a reason is up. `api.ts` now also capitalises `Status.state` (`get_status`, `status-changed`), which the chip compares against "Recording" (it never matched in the app). Seam touches: `lib.rs` (`DictationState::IDLE`), `tray.rs` (status line), `api.ts`, `types.ts` (`Reason`, `ReasonKind`, `DictationStateName`), `mock.ts` (the reasons for browser review: `/pill?reason=<kind>`, `__mock.outcome(kind)`), `routes/+layout.svelte` (chip argument), `package.json` (`test` script).
