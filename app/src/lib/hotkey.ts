// Hotkey display helpers. The core sends each Hotkey with its `label` (hotkey::key_label); the
// formatter here is the browser mock's stand-in and a fallback, rendering macOS style.
import type { Hotkey } from "./types";

const KEY_LABELS: Record<string, string> = {
  fn: "fn", right_ctrl: "Right Ctrl", left_ctrl: "Left Ctrl", right_alt: "Right Option", left_alt: "Left Option",
  right_shift: "Right Shift", left_shift: "Left Shift", right_meta: "Right Cmd", left_meta: "Left Cmd",
  caps_lock: "Caps Lock", escape: "Esc", space: "Space", tab: "Tab", return: "Return",
};
const MOD_SYMS: [string, string][] = [["ctrl", "⌃"], ["alt", "⌥"], ["shift", "⇧"], ["meta", "⌘"]];
const BARE_ONLY = /^(fn|(left|right)_(ctrl|alt|shift|meta))$/;

/** Display label for one rdev key name ("fn", "Right Ctrl", "F13", "B"). */
export function keyLabel(key: string): string {
  const k = key.toLowerCase();
  if (KEY_LABELS[k]) return KEY_LABELS[k];
  const letter = /^key_([a-z])$/.exec(k);
  if (letter) return letter[1].toUpperCase();
  const digit = /^num(\d)$/.exec(k);
  if (digit) return digit[1];
  if (/^f\d{1,2}$/.test(k)) return k.toUpperCase();
  return key.replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
}

/** "⇧⌘B", "⌃⌥Space", "fn": the core's label when present, else formatted here. */
export function hotkeyLabel(h: Hotkey): string {
  if (h.label) return h.label;
  const mods = BARE_ONLY.test(h.key) ? [] : (h.modifiers ?? []);
  return MOD_SYMS.filter(([m]) => mods.includes(m)).map(([, s]) => s).join("") + keyLabel(h.key);
}

/** A letter or digit with Cmd or Ctrl: the focused app will also act on it (the tap only listens). */
export function sharedWithApps(h: Hotkey): boolean {
  const mods = h.modifiers ?? [];
  return /^(key_[a-z]|num\d)$/.test(h.key) && (mods.includes("meta") || mods.includes("ctrl"));
}

export const SHARED_NOTE =
  "The app you are typing in will also see this shortcut. Chords like ⌃⌥Space or an F-key avoid that.";
