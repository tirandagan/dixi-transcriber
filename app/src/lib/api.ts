// The only IPC entry point. Inside Tauri every call goes to a #[tauri::command]; in a plain browser
// (npm run dev, design review) the same API is served by lib/mock.ts.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Api, ModelStatus, PermState } from "./types";
import { mockApi } from "./mock";

export * from "./types";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function on<T, P = T>(event: string, pick: (payload: P) => T) {
  return (cb: (v: T) => void) => listen<P>(event, (e) => cb(pick(e.payload)));
}

const tauriApi: Api = {
  get_status: () => invoke("get_status"),
  get_settings: () => invoke("get_settings"),
  set_settings: (settings) => invoke("set_settings", { settings }),
  list_history: (limit, offset, filter = null) => invoke("list_history", { limit, offset, filter }),
  acknowledge: (id) => invoke("acknowledge", { id }),
  copy_text: (id) => invoke("copy_text", { id }),
  paste_again: () => invoke("paste_again"),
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
  quit: () => invoke("quit"),

  onDictationState: on("dictation-state", (p) => p),
  onAudioLevel: on("audio-level", (p: { rms: number }) => p.rms),
  onHistoryAdded: on("history-added", (p: { entry: import("./types").HistoryEntry }) => p.entry),
  onLearned: on("learned", (p: { result: import("./types").LearnResult }) => p.result),
  onModelProgress: on("model-progress", (p) => p),
  onStatusChanged: on("status-changed", (p: { status: import("./types").Status }) => p.status),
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

export function pct(bytes: number, total: number): number {
  return total > 0 ? Math.min(100, Math.floor((bytes / total) * 100)) : 0;
}

export function permLabel(p: PermState): string {
  return p === "NotNeeded" ? "Not needed" : p;
}

const KEY_LABELS: Record<string, string> = {
  fn: "fn", function: "fn", right_ctrl: "Right Ctrl", controlright: "Right Ctrl", right_alt: "Right Alt",
  altgr: "Right Alt", right_cmd: "Right Cmd", metaright: "Right Cmd", left_ctrl: "Left Ctrl", capslock: "Caps Lock",
};

/** Display label for an rdev key name ("fn", "Right Ctrl", "F13"). Mirrors hotkey::key_label. */
export function keyLabel(key: string): string {
  const k = key.toLowerCase();
  if (KEY_LABELS[k]) return KEY_LABELS[k];
  if (/^f\d{1,2}$/.test(k)) return k.toUpperCase();
  return key.replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
}

export const LANGUAGES: [string, string][] = [
  ["auto", "Auto-detect"], ["en", "English"], ["de", "German"], ["fr", "French"], ["es", "Spanish"],
  ["it", "Italian"], ["pt", "Portuguese"], ["nl", "Dutch"], ["pl", "Polish"], ["el", "Greek"],
  ["ar", "Arabic"], ["ja", "Japanese"], ["zh", "Chinese"], ["ko", "Korean"], ["vi", "Vietnamese"],
];
