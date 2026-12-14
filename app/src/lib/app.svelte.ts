// Shared live status for the main window: loaded once, kept current by `status-changed`.
import { api, hotkeyLabel, modelReady, type Status } from "./api";

export const live = $state<{ status: Status | null }>({ status: null });

let started = false;
export function startStatus() {
  if (started) return;
  started = true;
  api.get_status().then((s) => (live.status = s));
  api.onStatusChanged((s) => (live.status = s));
}

/** The top-bar chip: "LOCAL · READY · HOLD FN", or what is in the way. */
export function chip(s: Status | null): { text: string; tone: "ok" | "hot" | "off" | "rec" } {
  if (!s) return { text: "LOCAL · STARTING", tone: "off" };
  const key = hotkeyLabel(s.hotkey).toUpperCase();
  const verb = s.mode === "Hold" ? "HOLD" : "TAP";
  if (s.permissions.accessibility === "Denied" || s.permissions.microphone === "Denied")
    return { text: "LOCAL · PERMISSION NEEDED", tone: "hot" };
  if (!modelReady(s.asr) || !modelReady(s.llm)) {
    const d = typeof s.llm === "object" && "Downloading" in s.llm ? s.llm.Downloading : null;
    return { text: d ? `LOCAL · MODELS ${Math.floor((d.bytes / d.total) * 100)}%` : "LOCAL · MODELS MISSING", tone: "hot" };
  }
  if (s.asr === "Loading" || s.llm === "Loading") return { text: "LOCAL · LOADING MODELS", tone: "hot" };
  switch (s.state) {
    case "Recording": return { text: "LOCAL · LISTENING", tone: "rec" };
    case "Transcribing": return { text: "LOCAL · TRANSCRIBING", tone: "hot" };
    case "Paused": return { text: "LOCAL · PAUSED", tone: "off" };
    default: return { text: `LOCAL · READY · ${verb} ${key}`, tone: "ok" };
  }
}
