// What the pill says and how its meter moves, as plain functions so the words can be tested
// (`node --test tests/`). The reasons' words come from Rust (`state::Reason`); this file has the
// pill's own: the phase lines and tags, the running time and the level bars.
import type { Reason } from "./types";

export type Tone = "rec" | "hot" | "ok" | "off";

export interface PillView {
  tone: Tone;
  /** The 13px line. */
  line: string;
  /** A second, quieter line (a reason's hint); empty for none. */
  sub: string;
  /** The mono tag at the right; empty for none. */
  tag: string;
  /** Draw the strip wide (360 px instead of 280): while recording and for a reason. */
  wide: boolean;
}

export interface PillInput {
  phase: string;
  /** The pasted text (Pasted). */
  text: string;
  /** Never-miss's line ("Listening · 1 in progress") or an error's message. */
  detail: string;
  reason: Reason | null;
  /** A `pill-note` outside a dictation ("Pasted as spoken"). */
  note: { text: string; tag?: string | null } | null;
  /** The hotkey's label in caps ("FN"). */
  key: string;
  toggle: boolean;
  /** Edits in the dictation just pasted. */
  edits: number;
  /** Seconds since the recording started. */
  seconds: number;
}

/** "0:04", "1:12". */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** "1 EDIT", "3 EDITS". */
function edits(n: number): string {
  return n === 1 ? "1 EDIT" : `${n} EDITS`;
}

export function pillView(i: PillInput): PillView {
  if (i.phase === "Recording") {
    const hint = i.toggle ? `TAP ${i.key} TO STOP` : `RELEASE ${i.key}`;
    return { tone: "rec", line: i.detail || "Listening…", sub: "", tag: `${clock(i.seconds)} · ${hint}`, wide: true };
  }
  if (i.phase === "Transcribing") return { tone: "hot", line: i.detail || "Transcribing…", sub: "", tag: "", wide: false };
  if (i.reason) {
    const r = i.reason;
    return { tone: r.tone, line: r.text, sub: r.hint, tag: r.tag, wide: true };
  }
  if (i.note) return { tone: "ok", line: i.note.text, sub: "", tag: i.note.tag ?? "", wide: false };
  if (i.phase === "Pasted") {
    return { tone: "ok", line: i.text || "Pasted", sub: "", tag: i.edits ? `PASTED · ${edits(i.edits)}` : "PASTED", wide: false };
  }
  if (i.phase === "Error") return { tone: "hot", line: i.detail || "Something went wrong", sub: "", tag: "ERROR", wide: true };
  if (i.phase === "Paused") return { tone: "off", line: "Paused", sub: "", tag: "", wide: false };
  return { tone: "off", line: "Ready", sub: "", tag: "", wide: false };
}

/** Bars in the level meter. */
export const BARS = 5;
/** Below this (0..1) the speaker has paused: the bars settle and breathe so the pill still reads live. */
export const QUIET = 0.12;

/** A raw RMS (0..1) on a speech scale: -55 dBFS (room) to -12 dBFS (loud speech) as 0..1. */
export function meter(rms: number): number {
  const db = 20 * Math.log10(Math.max(rms, 1e-5));
  return Math.min(1, Math.max(0, (db + 55) / 43));
}

/** Bar heights (0..1) from the latest levels, newest in the middle bar, older ones spreading out. */
export function bars(levels: number[]): number[] {
  const weight = [0.7, 0.9, 1, 0.85, 0.65];
  const order = [3, 1, 0, 2, 4]; // how many 50 ms steps ago each bar's level was
  return order.map((ago, i) => {
    const v = levels[levels.length - 1 - ago] ?? 0;
    return Math.max(0.18, v * weight[i]);
  });
}

/** Onboarding's "Try it" step: what to do after a first dictation that did not paste as usual.
 *  `key` is the hotkey's label ("fn"). `fix` names the step that fixes it, when one does. */
export function nextStep(reason: Reason, key: string, toggle: boolean): { text: string; fix?: "permissions" } {
  const verb = toggle ? "Tap" : "Hold";
  switch (reason.kind) {
    case "too_short":
      return { text: `Hold ${key} down the whole time you speak, and let go when you're done.` };
    case "silence":
      return { text: `Start speaking right after the tone, in your normal voice. If it keeps happening, test the microphone in Settings.` };
    case "muted":
      return { text: "Your microphone sent no sound at all. Check it isn't muted, and that it's the input your computer is using." };
    case "filler_only":
      return { text: `${verb} ${key} and say a full sentence.` };
    case "cancelled":
      return { text: `Any other key cancels while you hold ${key}. Keep your hands off the keyboard while you speak.` };
    case "escaped":
      return { text: `Escape cancels a dictation. ${verb} ${key} again when you're ready.` };
    case "busy":
      return { text: "A microphone test is running. Try again when it ends." };
    case "paused":
      return { text: "Dictation is paused. Choose Resume listening for the key in the menu bar, then try again." };
    case "paste_blocked":
      return { text: "Dixi needs Accessibility to type into other apps. Switch it on in step 1; until then, your words wait on the clipboard.", fix: "permissions" };
    case "clipboard_only":
      return { text: "Pasting is off in Settings, so your words go to the clipboard for you to paste." };
    case "fallback":
      return { text: `Your words were pasted as heard, without tidying: ${reason.hint}. The next one is usually tidied.` };
    case "mic":
      return { text: "Dixi couldn't open a microphone. Allow Microphone in step 1, or plug one in.", fix: "permissions" };
  }
}
