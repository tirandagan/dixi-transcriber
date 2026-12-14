// Row logic for the Board: what a history entry says in each column.
import type { HistoryEntry } from "./types";

export type RowState = "CORRECTED" | "LEARNED" | "TAUGHT" | "PASTED" | "RAW" | "EMPTY";

export function parseTs(ts: string): Date {
  return new Date(ts.length <= 19 ? ts : ts.replace(/(\.\d{3})\d+/, "$1"));
}

/** "3:07 PM": the hours people say, not the 24-hour clock the file stores. */
export function hhmm(ts: string): string {
  const h24 = Number(ts.slice(11, 13));
  const h = h24 % 12 || 12;
  return `${h}:${ts.slice(14, 16)} ${h24 < 12 ? "AM" : "PM"}`;
}
export function hhmmss(ts: string): string {
  const h24 = Number(ts.slice(11, 13));
  const h = h24 % 12 || 12;
  return `${h}:${ts.slice(14, 19)} ${h24 < 12 ? "AM" : "PM"}`;
}
export function day(ts: string): string {
  return ts.slice(0, 10);
}
export function todayStr(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function secs(ms: number): string {
  return `${(ms / 1000).toFixed(2)} s`;
}

/** Ids of dictations that a later learn entry corrected (its pasted span appears in them, within 15 min). */
export function taughtIds(entries: HistoryEntry[]): Set<string> {
  const out = new Set<string>();
  const learns = entries.filter((e) => e.mode === "learn" && e.pasted);
  for (const l of learns) {
    const lt = parseTs(l.ts).getTime();
    let best: HistoryEntry | null = null;
    for (const e of entries) {
      if (e.mode === "learn" || !e.text) continue;
      const et = parseTs(e.ts).getTime();
      if (et > lt) continue;
      const exact = e.text === l.pasted;
      if (!exact && lt - et > 15 * 60_000) continue;
      if (!exact && !(e.text.includes(l.pasted!) || l.pasted!.includes(e.text))) continue;
      if (!best || et > parseTs(best.ts).getTime()) best = e;
    }
    if (best) out.add(best.id);
  }
  return out;
}

export function rowState(e: HistoryEntry, taught: Set<string>): RowState {
  if (e.mode === "learn") return "LEARNED";
  if (taught.has(e.id)) return "TAUGHT";
  if (!e.text.trim()) return "EMPTY";
  if (e.fallback || e.mode === "raw") return "RAW";
  if (e.changes.length) return "CORRECTED";
  return "PASTED";
}

export function learnSummary(e: HistoryEntry): string {
  const n = (k: "corrections" | "terms" | "removed" | "kept" | "unkept") => e[k]?.length ?? 0;
  const s = (k: number, one: string) => `${k} ${one}${k === 1 ? "" : "s"}`;
  if (n("removed")) return `Removed ${s(n("removed"), "correction")}`;
  if (n("kept")) return `Kept ${s(n("kept"), "word")} as spoken`;
  if (n("unkept")) return `Stopped keeping ${s(n("unkept"), "word")}`;
  const parts = [];
  if (n("corrections")) parts.push(s(n("corrections"), "correction"));
  if (n("terms")) parts.push(s(n("terms"), "term"));
  return parts.length ? `Learned ${parts.join(", ")}` : "Nothing new to learn";
}

/** "for -> " reads as `"for"`, kept; "Tyrone -> Tiran" as `"Tyrone", not "Tiran"`. */
export function keptPhrase(line: string): string {
  const [from, to = ""] = line.split("->").map((x) => x.trim());
  if (!from) return `nothing added (not "${to}")`;
  return to ? `"${from}", not "${to}"` : `"${from}"`;
}

/** The scan block under the time when no level data was recorded: a barcode keyed from the entry id.
 *  Bar widths (1 to 3 units) and gaps come from a hash of the id, so it carries identity, never sound. */
export function scan(id: string, units = 120): { x: number; w: number }[] {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  const next = () => {
    h ^= h << 13;
    h ^= h >>> 17;
    h ^= h << 5;
    return (h >>> 0) % 3;
  };
  const out: { x: number; w: number }[] = [];
  for (let x = 0; x < units; ) {
    const w = 1 + next();
    if (x + w > units) break;
    out.push({ x, w });
    x += w + 1 + next();
  }
  return out;
}
