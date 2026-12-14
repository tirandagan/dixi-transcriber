// The only IPC entry point. Inside Tauri every call goes to a #[tauri::command]; in a plain browser
// (npm run dev, design review) the same API is served by lib/mock.ts.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { DictationStateEvent, Api, ModelStatus, PermState } from "./types";
import { mockApi } from "./mock";

export * from "./types";
export { keyLabel, hotkeyLabel, sharedWithApps, SHARED_NOTE } from "./hotkey";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function on<T, P = T>(event: string, pick: (payload: P) => T) {
  return (cb: (v: T) => void) => listen<P>(event, (e) => cb(pick(e.payload)));
}

/** "recording" -> "Recording": Rust's state names as the screens compare them. */
const cap = (state: string) => state.charAt(0).toUpperCase() + state.slice(1);
const capStatus = (s: import("./types").Status) => ({ ...s, state: cap(s.state) });

const tauriApi: Api = {
  get_status: () => invoke<import("./types").Status>("get_status").then(capStatus),
  get_footprint: () => invoke("get_footprint"),
  get_settings: () => invoke("get_settings"),
  set_settings: (settings) => invoke("set_settings", { settings }),
  list_history: (limit, offset, filter = null) => invoke("list_history", { limit, offset, filter }),
  acknowledge: (id) => invoke("acknowledge", { id }),
  copy_text: (id) => invoke("copy_text", { id }),
  paste_again: () => invoke("paste_again"),
  paste_as_spoken: () => invoke("paste_as_spoken"),
  reject_change: (change) => invoke("reject_change", { change }),
  remove_correction: (wrong, right) => invoke("remove_correction", { wrong, right }),
  restore_correction: (wrong, right) => invoke("restore_correction", { wrong, right }),
  get_kept: () => invoke("get_kept"),
  forget_kept: (from, to) => invoke("forget_kept", { from, to }),
  teach: (pasted, corrected) => invoke("teach", { pasted, corrected }),
  reload_rules: () => invoke("reload_rules"),
  get_dictionary: () => invoke("get_dictionary"),
  set_dictionary: (terms) => invoke("set_dictionary", { terms }),
  get_corrections: () => invoke("get_corrections"),
  set_corrections: (pairs) => invoke("set_corrections", { pairs }),
  get_prompt: () => invoke("get_prompt"),
  set_prompt: (markdown) => invoke("set_prompt", { markdown }),
  run_eval: () => invoke("run_eval"),
  download_models: () => invoke("download_models"),
  check_permissions: () => invoke("check_permissions"),
  open_permission_settings: (which) => invoke("open_permission_settings", { which }),
  capture_hotkey: () => invoke("capture_hotkey"),
  test_recording: () => invoke("test_recording"),
  set_paused: (paused) => invoke("set_paused", { paused }),
  open_main: (route) => invoke("open_main", { route }),
  open_about: () => invoke("open_about"),
  delete_history: (ids) => invoke("delete_history", { ids }),
  clear_history: () => invoke("clear_history"),
  quit: () => invoke("quit"),

  // Rust names states in lower case ("recording"); the screens compare against "Recording".
  onDictationState: on("dictation-state", (p: DictationStateEvent) => ({ ...p, state: cap(p.state) })),
  onAudioLevel: on("audio-level", (p: { rms: number }) => p.rms),
  onHistoryAdded: on("history-added", (p: { entry: import("./types").HistoryEntry }) => p.entry),
  onHistoryUpdated: on("history-updated", (p: { entry: import("./types").HistoryEntry }) => p.entry),
  onHistoryRemoved: on("history-removed", (p: { ids: string[]; cleared: boolean }) => p),
  onPillNote: on("pill-note", (p: import("./types").PillNote) => p),
  onLearned: on("learned", (p: { result: import("./types").LearnResult }) => p.result),
  onModelProgress: on("model-progress", (p) => p),
  onStatusChanged: on("status-changed", (p: { status: import("./types").Status }) => capStatus(p.status)),
  onEvalProgress: on("eval-progress", (p: { case: import("./types").EvalCase }) => p.case),
};

export const api: Api = inTauri ? tauriApi : mockApi;

// ---- small shared helpers for the screens ----

export function modelLabel(s: ModelStatus): string {
  if (typeof s === "string") return s === "Present" ? "Downloaded" : s;
  if ("Downloading" in s) return `Downloading ${pct(s.Downloading.bytes, s.Downloading.total)}%`;
  return `Failed: ${s.Failed}`;
}

export function modelReady(s: ModelStatus): boolean {
  return s === "Present" || s === "Loaded" || s === "Loading";
}

/** "Metal · Apple M5 Pro", "CUDA · NVIDIA GeForce RTX 4070", "CPU · AMD Ryzen 7"; "—" before a model has loaded. */
export function backendLabel(r: import("./types").BackendReport | null | undefined): string {
  if (!r) return "—";
  const name = { Metal: "Metal", Cuda: "CUDA", Vulkan: "Vulkan", Cpu: "CPU" }[r.backend];
  return r.device ? `${name} · ${r.device}` : name;
}

/** "447 MB", "2.9 GB". */
export function bytesLabel(n: number): string {
  return n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`;
}

export function pct(bytes: number, total: number): number {
  return total > 0 ? Math.min(100, Math.floor((bytes / total) * 100)) : 0;
}

/** "3 edits", "1 edit", "" for none. */
export function editsLabel(n: number): string {
  return n === 0 ? "" : n === 1 ? "1 edit" : `${n} edits`;
}

export function permLabel(p: PermState): string {
  return p === "NotNeeded" ? "Not needed" : p;
}

export const LANGUAGES: [string, string][] = [
  ["auto", "Auto-detect"], ["en", "English"], ["de", "German"], ["fr", "French"], ["es", "Spanish"],
  ["it", "Italian"], ["pt", "Portuguese"], ["nl", "Dutch"], ["pl", "Polish"], ["el", "Greek"],
  ["ar", "Arabic"], ["ja", "Japanese"], ["zh", "Chinese"], ["ko", "Korean"], ["vi", "Vietnamese"],
];
