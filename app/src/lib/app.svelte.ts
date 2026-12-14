// Shared live status for the main window: loaded once, kept current by `status-changed`.
import { api, hotkeyLabel, modelReady, type Reason, type Status } from "./api";

/** `reason`: why the last dictation ended without a plain paste, while the pill says so. */
export const live = $state<{ status: Status | null; reason: Reason | null }>({ status: null, reason: null });

let started = false;
export function startStatus() {
  if (started) return;
  started = true;
  api.get_status().then((s) => (live.status = s));
  api.onStatusChanged((s) => (live.status = s));
  // `status-changed` is not sent for dictation states (only `dictation-state` is), so keep the
  // status's state current from it: the chip shows LISTENING, TRANSCRIBING and PAUSED.
  api.onDictationState((e) => {
    live.reason = e.reason ?? null;
    if (live.status) live.status.state = e.state;
  });
}

/** The top-bar chip: "LOCAL · READY · HOLD FN", what is in the way, or for a moment why the last
 *  dictation pasted nothing ("LOCAL · TOO SHORT"). */
export function chip(s: Status | null, reason: Reason | null = null): { text: string; tone: "ok" | "hot" | "off" | "rec" } {
  if (!s) return { text: "LOCAL · STARTING", tone: "off" };
  if (reason && s.state !== "Recording" && s.state !== "Transcribing") return { text: `LOCAL · ${reason.tag}`, tone: reason.tone };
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
