// TypeScript mirrors of the Rust structs in ARCHITECTURE.md (serde defaults: snake_case fields,
// unit enum variants as strings, data variants as { Variant: payload }).

export type Mode = "Hold" | "Toggle";
export type Style = "Clean" | "Verbatim";
/** Who made an edit: a correction pair, a dictionary spelling, the sound-alike pass, or the cleanup model. */
export type ChangeSource = "Correction" | "Dictionary" | "SoundAlike" | "Cleanup";
export type PermState = "Granted" | "Denied" | "Unknown" | "NotNeeded";
export type ModelKind = "Asr" | "Llm";
/** Ready keeps the cleanup model in memory; Light frees it after 10 idle minutes and reloads it on key-down. */
export type Memory = "Ready" | "Light";
/** Auto uses the graphics card when the build has one; Off keeps both models on the processor. */
export type Gpu = "Auto" | "Off";
/** What the models run on: Metal on a Mac, CUDA or Vulkan in those Windows/Linux builds, else the processor. */
export type Backend = "Metal" | "Cuda" | "Vulkan" | "Cpu";
/** `detail`: why a GPU build runs on the processor (or where the other model runs when they differ). */
export interface BackendReport { backend: Backend; device: string; detail: string | null }

/** `modifiers`: any of "ctrl" | "alt" | "shift" | "meta" (left/right folded). `label` is derived by
 *  the core ("⇧⌘B", "fn", "Ctrl+Shift+B") and ignored when sent back. */
export interface Hotkey { key: string; modifiers: string[]; label: string }

export interface Settings {
  hotkey: Hotkey;
  mode: Mode;
  cues: boolean;
  quiet_others: boolean;
  language: string;
  cleanup: boolean;
  transcript_style: Style;
  paragraph_key: "CmdEnter" | "ShiftEnter" | "OptionEnter" | "CtrlJ" | "Plain";
  paste: boolean;
  pill: boolean;
  autostart: boolean;
  onboarded: boolean;
  memory: Memory;
  gpu: Gpu;
  /** Dictating in pieces: seconds after a paste in which the next dictation continues it; 0 = off. */
  join_seconds: number;
}

/** This process's footprint (Activity Monitor's Memory column) and the installed RAM, in bytes. */
export interface Footprint { bytes: number | null; ram: number | null }

/** `rule`: "wrong -> right" for a correction pair, the term for a dictionary or sound-alike edit;
 *  absent for the model and on entries written before rules were traced. */
export interface Change { from: string; to: string; source: ChangeSource; rule?: string | null }

export interface Outcome {
  raw: string;
  text: string;
  fallback: string | null;
  asr_ms: number;
  clean_ms: number;
  changes: Change[];
}

export interface HistoryEntry {
  id: string;
  ts: string;
  raw: string;
  text: string;
  mode: "clean" | "raw" | "learn" | string;
  fallback: string | null;
  asr_ms: number;
  clean_ms: number;
  acknowledged: boolean;
  changes: Change[];
  pasted?: string | null;
  corrected?: string | null;
  corrections?: string[] | null;
  terms?: string[] | null;
  /** Learn entries that took a rule back: correction pairs removed ("wrong -> right"). */
  removed?: string[] | null;
  /** Learn entries: edits rejected from the Board, "heard -> written"; the cleanup keeps these words as spoken. */
  kept?: string[] | null;
  /** Learn entries: rejected edits forgotten again. */
  unkept?: string[] | null;
  /** Dictated in pieces: continues the entry before it (pasted joined to it). Absent when false. */
  continued?: boolean;
  /** Microphone level (RMS, 0..1) sampled across the recording, about 48 values. Absent on older entries. */
  levels?: number[] | null;
}

export interface LearnResult { corrections: string[]; terms: string[] }

export type ModelStatus =
  | "Missing"
  | "Present"
  | "Loading"
  | "Loaded"
  | { Downloading: { bytes: number; total: number } }
  | { Failed: string };

export interface Permissions {
  accessibility: PermState;
  input_monitoring: PermState;
  microphone: PermState;
}

export interface Status {
  state: string;
  asr: ModelStatus;
  llm: ModelStatus;
  permissions: Permissions;
  hotkey: Hotkey;
  mode: Mode;
  version: string;
  /** null until a model has loaded. */
  backend: BackendReport | null;
  /** A CUDA or Vulkan build: Settings shows the GPU switch. */
  gpu_build: boolean;
}

/** `previous`: continuation cases only, the earlier dictation given to the model as context. */
export interface EvalCase { input: string; output: string; ms: number; fallback: string | null; previous?: string | null }

/** `dictation-state` names, as `api.ts` hands them on (Rust sends them in lower case). */
export type DictationStateName = "Idle" | "Recording" | "Transcribing" | "Pasted" | "Error" | "Paused";
/** Why a dictation ended without a plain paste (`state::Reason` in Rust, which writes the words). */
export type ReasonKind =
  | "too_short" | "silence" | "muted" | "filler_only" | "cancelled" | "escaped" | "busy" | "paused"
  | "paste_blocked" | "clipboard_only" | "fallback" | "mic";
/** off: nothing to do; hot: the user should act; ok: the words arrived, with a note. */
export interface Reason { kind: ReasonKind; text: string; hint: string; tag: string; tone: "off" | "hot" | "ok" }
export interface DictationStateEvent { state: string; text?: string | null; detail?: string | null; reason?: Reason | null }
export interface PillNote { text: string; tag?: string | null }
export interface ModelProgress { kind: ModelKind; bytes: number; total: number }

export type Unlisten = () => void;

/** Everything the UI can ask of the core. `api.ts` picks the Tauri or the mock implementation. */
export interface Api {
  get_status(): Promise<Status>;
  get_footprint(): Promise<Footprint>;
  get_settings(): Promise<Settings>;
  set_settings(settings: Settings): Promise<Settings>;
  list_history(limit: number, offset: number, filter?: string | null): Promise<HistoryEntry[]>;
  acknowledge(id: string): Promise<void>;
  copy_text(id: string): Promise<void>;
  paste_again(): Promise<void>;
  /** Re-pastes the last dictation as heard, corrections applied, no cleanup; returns the text. */
  paste_as_spoken(): Promise<string>;
  /** "That edit was wrong": removes the pair behind it, or keeps the words as spoken next time. */
  reject_change(change: Change): Promise<HistoryEntry>;
  remove_correction(wrong: string, right: string): Promise<HistoryEntry>;
  restore_correction(wrong: string, right: string): Promise<HistoryEntry>;
  get_kept(): Promise<[string, string][]>;
  forget_kept(from: string, to: string): Promise<HistoryEntry>;
  teach(pasted: string, corrected: string): Promise<LearnResult>;
  reload_rules(): Promise<void>;
  get_dictionary(): Promise<string[]>;
  set_dictionary(terms: string[]): Promise<void>;
  get_corrections(): Promise<[string, string][]>;
  set_corrections(pairs: [string, string][]): Promise<void>;
  get_prompt(): Promise<string>;
  set_prompt(markdown: string): Promise<void>;
  run_eval(): Promise<EvalCase[]>;
  download_models(): Promise<void>;
  check_permissions(): Promise<Permissions>;
  open_permission_settings(which: string): Promise<void>;
  capture_hotkey(): Promise<Hotkey>;
  test_recording(): Promise<Outcome>;
  set_paused(paused: boolean): Promise<void>;
  open_main(route: string): Promise<void>;
  open_about(): Promise<void>;
  delete_history(ids: string[]): Promise<number>;
  clear_history(): Promise<number>;
  onHistoryRemoved(cb: (e: { ids: string[]; cleared: boolean }) => void): Promise<Unlisten>;
  quit(): Promise<void>;

  onDictationState(cb: (e: DictationStateEvent) => void): Promise<Unlisten>;
  onAudioLevel(cb: (rms: number) => void): Promise<Unlisten>;
  onHistoryAdded(cb: (entry: HistoryEntry) => void): Promise<Unlisten>;
  /** An existing line changed (pasted as spoken). */
  onHistoryUpdated(cb: (entry: HistoryEntry) => void): Promise<Unlisten>;
  onPillNote(cb: (note: PillNote) => void): Promise<Unlisten>;
  onLearned(cb: (result: LearnResult) => void): Promise<Unlisten>;
  onModelProgress(cb: (p: ModelProgress) => void): Promise<Unlisten>;
  onStatusChanged(cb: (s: Status) => void): Promise<Unlisten>;
  onEvalProgress(cb: (c: EvalCase) => void): Promise<Unlisten>;
}
