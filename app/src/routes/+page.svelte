<script lang="ts">
  import { flip } from "svelte/animate";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { onMount, tick } from "svelte";
  import { api, hotkeyLabel, editsLabel, type HistoryEntry } from "$lib/api";
  import { live } from "$lib/app.svelte";
  import { hhmm, day, todayStr, secs, rowState, taughtIds, learnSummary, type RowState } from "$lib/board";
  import Pass from "$lib/components/Pass.svelte";
  import Becomes from "$lib/components/Becomes.svelte";

  let entries = $state<HistoryEntry[]>([]);
  let loaded = $state(false);
  let selectedId = $state<string | null>(null);
  // Picking rows to delete: a mode of its own, so an ordinary click still opens a dictation.
  let selecting = $state(false);
  // Column widths (px) for Time, Heard, Took and State; Pasted takes what is left. Dragged on the
  // header grips, kept per machine, clamped so a column can never collapse.
  const COL_LIMITS = { t: [60, 180], h: [160, 900], k: [64, 160], s: [96, 220] } as const;
  const COL_DEFAULT = { t: 76, h: 420, k: 84, s: 124 };
  let cols = $state({ ...COL_DEFAULT });
  const colsCss = $derived(`${cols.t}px ${cols.h}px minmax(0, 1fr) ${cols.k}px ${cols.s}px`);
  function clampCol(key: keyof typeof COL_DEFAULT, px: number): number {
    const [lo, hi] = COL_LIMITS[key];
    return Math.round(Math.min(hi, Math.max(lo, px)));
  }
  function loadCols(): void {
    try {
      const saved = JSON.parse(localStorage.getItem("dixi.board.cols") ?? "null");
      if (saved && typeof saved === "object") {
        for (const k of Object.keys(COL_DEFAULT) as (keyof typeof COL_DEFAULT)[]) {
          if (typeof saved[k] === "number") cols[k] = clampCol(k, saved[k]);
        }
      }
    } catch {}
  }
  function startResize(key: keyof typeof COL_DEFAULT, ev: PointerEvent): void {
    ev.preventDefault();
    const startX = ev.clientX;
    const startW = cols[key];
    const move = (e: PointerEvent) => {
      cols[key] = clampCol(key, startW + (e.clientX - startX));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      try {
        localStorage.setItem("dixi.board.cols", JSON.stringify(cols));
      } catch {}
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
  let picked = $state(new Set<string>());
  let confirm = $state<"none" | "delete" | "clear">("none");
  let pickedCount = $derived(picked.size);

  function togglePick(id: string): void {
    const next = new Set(picked);
    next.has(id) ? next.delete(id) : next.add(id);
    picked = next;
  }
  function pickAllShown(): void {
    picked = new Set(rows.map((e) => e.id));
  }
  function stopSelecting(): void {
    selecting = false;
    picked = new Set();
    confirm = "none";
  }
  async function deletePicked(): Promise<void> {
    const ids = [...picked];
    if (!ids.length) return;
    await api.delete_history(ids);
    if (selectedId && ids.includes(selectedId)) selectedId = null;
    stopSelecting();
    await load();
  }
  async function clearAll(): Promise<void> {
    await api.clear_history();
    selectedId = null;
    stopSelecting();
    await load();
  }
  let today = $state(false);
  let rawOnly = $state(false);
  let taughtOnly = $state(false);
  let q = $state("");
  let search = $state<HTMLInputElement>();
  let list = $state<HTMLOListElement>();
  let reduced = $state(false);
  // The tray's "Fix a word in it…" opens `/?select=<id>&teach=1`: that row, with the teach form open.
  const asked = new URLSearchParams(location.search);
  let teachId = $state<string | null>(asked.get("teach") ? asked.get("select") : null);

  const taught = $derived(taughtIds(entries));
  const states = $derived(new Map(entries.map((e) => [e.id, rowState(e, taught)])));
  // SEQ: position in the whole history, oldest = 1.
  const seqs = $derived(new Map(entries.map((e, i) => [e.id, entries.length - i])));
  const latestDictation = $derived(entries.find((e) => e.mode !== "learn")?.id);
  const tday = todayStr();

  const rows = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    return entries.filter((e) => {
      const s = states.get(e.id)!;
      if (today && day(e.ts) !== tday) return false;
      if (rawOnly && !e.fallback) return false;
      if (taughtOnly && s !== "LEARNED" && s !== "TAUGHT") return false;
      if (!needle) return true;
      return [e.raw, e.text, e.pasted, e.corrected].some((t) => t?.toLowerCase().includes(needle));
    });
  });
  const counts = $derived({
    today: entries.filter((e) => day(e.ts) === tday).length,
    raw: entries.filter((e) => e.fallback).length,
    taught: entries.filter((e) => ["LEARNED", "TAUGHT"].includes(states.get(e.id)!)).length,
  });
  const filtered = $derived(today || rawOnly || taughtOnly || q.trim() !== "");
  const selected = $derived(entries.find((e) => e.id === selectedId) ?? null);
  const hotkey = $derived(live.status ? hotkeyLabel(live.status.hotkey) : "fn");
  const verb = $derived(live.status?.mode === "Toggle" ? "Tap" : "Hold");

  async function load() {
    const fetched = await api.list_history(500, 0, null);
    // Keep local acknowledgements if a reload races an acknowledge.
    const acked = new Set(entries.filter((e) => e.acknowledged).map((e) => e.id));
    entries = fetched.map((e) => (acked.has(e.id) ? { ...e, acknowledged: true } : e));
    loaded = true;
    const wanted = asked.get("select");
    if (selectedId === null && wanted && entries.some((e) => e.id === wanted)) {
      const e = entries.find((x) => x.id === wanted)!;
      select(e);
      await tick();
      list?.querySelector<HTMLButtonElement>(`[data-id="${CSS.escape(e.id)}"]`)?.scrollIntoView({ block: "nearest" });
    }
    if (selectedId === null) selectedId = (entries.find((e) => !e.acknowledged) ?? entries[0])?.id ?? null;
  }

  onMount(() => {
    loadCols();
    const mq = matchMedia("(prefers-reduced-motion: reduce)");
    reduced = mq.matches;
    mq.onchange = () => (reduced = mq.matches);
    load();
    const subs = [
      api.onHistoryAdded((e) => {
        if (entries.some((x) => x.id === e.id)) return;
        entries = [e, ...entries];
      }),
      api.onHistoryUpdated((e) => {
        entries = entries.map((x) => (x.id === e.id ? e : x));
      }),
      api.onLearned(() => load()),
      api.onHistoryRemoved(() => load()),
    ];
    return () => subs.forEach((p) => p.then((un) => un()));
  });

  function select(e: HistoryEntry) {
    selectedId = e.id;
    if (!e.acknowledged) {
      e.acknowledged = true;
      api.acknowledge(e.id);
    }
  }

  async function move(delta: number, from: HistoryEntry) {
    const i = rows.findIndex((r) => r.id === from.id);
    const next = rows[Math.max(0, Math.min(rows.length - 1, i + delta))];
    if (!next || next.id === from.id) return;
    select(next);
    await tick();
    list?.querySelector<HTMLButtonElement>(`[data-id="${next.id}"]`)?.focus();
  }

  function rowKey(ev: KeyboardEvent, e: HistoryEntry) {
    if (ev.key === "ArrowDown") { ev.preventDefault(); move(1, e); }
    else if (ev.key === "ArrowUp") { ev.preventDefault(); move(-1, e); }
  }

  function windowKey(ev: KeyboardEvent) {
    const t = ev.target as HTMLElement;
    const typing = t.matches("input, textarea, select, [contenteditable]");
    if (ev.key === "/" && !typing) {
      ev.preventDefault();
      search?.focus();
    } else if (ev.key === "Escape") {
      if (t === search && q) q = "";
      else if (!typing) selectedId = null;
    }
  }

  function clearFilters() {
    today = rawOnly = taughtOnly = false;
    q = "";
  }

  const one = (s: string) => s.replace(/\s*\n+\s*/g, " ");
  function heard(e: HistoryEntry): string {
    return one(e.raw) || "(silence)";
  }
  /** A learn row shows its first pair: what was pasted, and what it becomes. */
  function learnPair(e: HistoryEntry): [string, string] {
    const c = e.corrections?.[0] ?? e.removed?.[0] ?? e.kept?.[0] ?? e.unkept?.[0];
    if (c) return c.split("->").map((x) => x.trim()) as [string, string];
    return [one(e.pasted ?? ""), one(e.corrected ?? "")];
  }
  function pasted(e: HistoryEntry): string {
    return e.mode === "learn" ? learnSummary(e) : one(e.text) || "(nothing pasted)";
  }
  function took(e: HistoryEntry): string {
    return e.mode === "learn" ? "—" : secs(e.asr_ms + e.clean_ms);
  }
  const tone = (s: RowState) => (s === "RAW" || s === "EMPTY" ? "muted" : s === "CORRECTED" || s === "LEARNED" ? "hot" : "ok");
</script>

<svelte:window onkeydown={windowKey} />

<div class="page" class:open={selected}>
  <section class="left" aria-label="Dictation board">
    <div class="filters">
      <div class="chips" role="group" aria-label="Filters">
        <button class="chip" aria-pressed={today} onclick={() => (today = !today)}>Today <span class="num">{counts.today}</span></button>
        <button class="chip" aria-pressed={rawOnly} onclick={() => (rawOnly = !rawOnly)}>Fell back to raw <span class="num">{counts.raw}</span></button>
        <button class="chip" aria-pressed={taughtOnly} onclick={() => (taughtOnly = !taughtOnly)}>Taught <span class="num">{counts.taught}</span></button>
      </div>
      <label class="search">
        <span class="sr-only">Search dictations</span>
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.5" /><path d="M10.5 10.5L14 14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        <input bind:this={search} bind:value={q} type="search" placeholder="Search what was heard or pasted" />
        <kbd aria-hidden="true">/</kbd>
      </label>
    </div>

    <div class="manage" role="group" aria-label="Manage history">
      {#if confirm === "delete"}
        <p class="ask">Delete {pickedCount} {pickedCount === 1 ? "dictation" : "dictations"}? This cannot be undone.</p>
        <button class="btn btn-danger" onclick={deletePicked}>Delete</button>
        <button class="btn btn-quiet" onclick={() => (confirm = "none")}>Cancel</button>
      {:else if confirm === "clear"}
        <p class="ask">Delete all {entries.length} dictations? This cannot be undone.</p>
        <button class="btn btn-danger" onclick={clearAll}>Delete everything</button>
        <button class="btn btn-quiet" onclick={() => (confirm = "none")}>Cancel</button>
      {:else if selecting}
        <p class="ask num">{pickedCount} selected</p>
        <button class="btn btn-quiet" onclick={pickAllShown} disabled={rows.length === 0}>Select all shown</button>
        <button class="btn btn-danger" onclick={() => (confirm = "delete")} disabled={pickedCount === 0}>Delete {pickedCount || ""}</button>
        <button class="btn btn-quiet" onclick={stopSelecting}>Done</button>
      {:else if entries.length > 0}
        <button class="btn btn-quiet" onclick={() => (selecting = true)}>Select…</button>
        <button class="btn btn-quiet" onclick={() => (confirm = "clear")}>Clear all…</button>
      {/if}
    </div>

    <div class="board" style:--cols={colsCss}>
      <div class="hd label" aria-hidden="true">
        <span>Time<i class="rz" role="separator" aria-orientation="vertical" aria-label="Resize the Time column" onpointerdown={(e) => startResize("t", e)}></i></span><span>Heard<i class="rz" role="separator" aria-orientation="vertical" aria-label="Resize the Heard column" onpointerdown={(e) => startResize("h", e)}></i></span><span>Pasted</span><span class="r">Took<i class="rz" role="separator" aria-orientation="vertical" aria-label="Resize the Took column" onpointerdown={(e) => startResize("k", e)}></i></span><span>State<i class="rz" role="separator" aria-orientation="vertical" aria-label="Resize the State column" onpointerdown={(e) => startResize("s", e)}></i></span>
      </div>

      {#if loaded && entries.length === 0}
        <div class="empty">
          <p class="display big">Nothing dictated yet.</p>
          <p>{verb} <kbd>{hotkey}</kbd> and speak. Each dictation lands here with what was heard and what was pasted.</p>
        </div>
      {:else if loaded && rows.length === 0}
        <div class="empty">
          <p>No dictations match these filters.</p>
          <button class="btn btn-quiet" onclick={clearFilters}>Clear filters</button>
        </div>
      {:else}
        <ol class="rows" bind:this={list}>
          {#each rows as e (e.id)}
            {@const s = states.get(e.id)!}
            <li
              animate:flip={{ duration: reduced ? 0 : 240, easing: cubicOut }}
              in:fly={{ y: reduced ? 0 : -16, duration: reduced ? 0 : 240, easing: cubicOut, opacity: 0 }}
            >
              <button
                class="row {tone(s)}"
                class:lit={!e.acknowledged}
                class:sel={e.id === selectedId}
                class:learn={e.mode === "learn"}
                class:selecting
                data-id={e.id}
                aria-current={e.id === selectedId ? "true" : undefined}
                onclick={() => (selecting ? togglePick(e.id) : select(e))}
                aria-pressed={selecting ? picked.has(e.id) : undefined}
                onkeydown={(ev) => rowKey(ev, e)}
              >
                {#if selecting}<span class="box" class:on={picked.has(e.id)} aria-hidden="true">{picked.has(e.id) ? "✓" : ""}</span>{/if}
                <span class="t num">{hhmm(e.ts)}</span>
                {#if e.mode === "learn"}
                  {@const [a, b] = learnPair(e)}
                  <span class="h pair"><span class="pa">{a}</span><Becomes /><span class="pb">{b}</span></span>
                {:else}
                  <span class="h">{heard(e)}</span>
                {/if}
                <span class="p">{#if e.continued}<span class="cont" title="Dictated in pieces: continues the dictation before it">↳ continues</span>{/if}{#if e.mode !== "learn" && e.changes.length}<span class="ed num">{editsLabel(e.changes.length)}</span>{/if}{pasted(e)}</span>
                <span class="k num r">{took(e)}</span>
                <span class="s"><span class="stamp">{s}</span>{#if !e.acknowledged}<span class="sr-only"> (new, not yet looked at)</span>{/if}</span>
              </button>
            </li>
          {/each}
        </ol>
      {/if}
    </div>
    <p class="foot label" aria-live="polite">
      {#if filtered}{rows.length} of {entries.length} shown{:else}{entries.length} dictations · newest first{/if}
    </p>
  </section>

  {#if selected}
    <Pass
      entry={selected}
      seq={seqs.get(selected.id) ?? 0}
      latest={selected.id === latestDictation}
      onclose={() => (selectedId = null)}
      onlearned={() => select(selected)}
      teach={selected.id === teachId}
      onteach={() => (teachId = null)}
    />
  {/if}
</div>

<style>
  .page {
    height: 100%;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 24px;
    padding: 24px var(--gutter) 20px;
  }
  .page.open {
    grid-template-columns: minmax(0, 1fr) 380px;
  }
  .left {
    min-height: 0;
    display: grid;
    grid-template-rows: auto 1fr auto;
    gap: 14px;
  }

  .filters {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .chips {
    display: flex;
    gap: 8px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 12px;
    border: 1px solid var(--line-strong);
    border-radius: 999px;
    font-size: 13px;
    font-weight: 500;
    color: var(--muted);
    transition: color 160ms var(--ease), border-color 160ms var(--ease), background-color 160ms var(--ease);
  }
  .chip .num {
    font-size: 11px;
    color: var(--muted);
  }
  .chip:hover {
    color: var(--text);
    border-color: var(--muted);
  }
  .chip[aria-pressed="true"] {
    color: var(--text);
    border-color: var(--hot);
    background: var(--hot-wash-2);
  }
  .chip[aria-pressed="true"] .num {
    color: var(--hot);
  }
  .search {
    margin-left: auto;
    flex: 0 1 340px;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 8px 0 12px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    color: var(--muted);
    transition: border-color 160ms var(--ease), box-shadow 160ms var(--ease);
  }
  .search:focus-within {
    border-color: var(--hot);
    box-shadow: 0 0 0 3px rgba(251, 146, 60, 0.2);
  }
  .search input {
    flex: 1;
    min-width: 0;
    background: none;
    border: 0;
    outline: none;
    font-size: 13px;
    color: var(--text);
  }
  .search input::placeholder {
    color: var(--muted);
  }
  .search input::-webkit-search-cancel-button {
    filter: invert(0.6);
  }
  kbd {
    font: 500 11px/1 var(--mono);
    padding: 3px 6px;
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    color: var(--muted);
  }

  .board {
    min-height: 0;
    display: grid;
    grid-template-rows: auto 1fr;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .hd,
  .row {
    display: grid;
    grid-template-columns: var(--cols, 76px 420px minmax(0, 1fr) 84px 124px);
    align-items: center;
  }
  .hd {
    position: relative;
    height: 40px;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
  }
  .hd span {
    position: relative;
  }
  .rz {
    position: absolute;
    top: 0;
    right: -4px;
    width: 9px;
    height: 100%;
    cursor: col-resize;
    z-index: 1;
  }
  .rz:hover {
    background: var(--hot-wash);
  }
  .hd span,
  .row > span {
    padding: 0 16px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .hd span + span,
  .row > span + span {
    border-left: 1px solid var(--line);
  }
  .r {
    text-align: right;
  }
  .rows {
    list-style: none;
    padding: 0;
    overflow-y: auto;
    min-height: 0;
  }
  .rows li {
    border-bottom: 1px solid var(--line);
  }
  .row {
    width: 100%;
    height: calc(var(--row) - 1px);
    text-align: left;
    background: transparent;
    transition: background-color var(--move) var(--ease);
  }
  .row > span {
    display: block;
    line-height: calc(var(--row) - 1px);
  }
  .row:hover {
    background: rgba(226, 232, 240, 0.035);
  }
  .row:focus-visible {
    outline-offset: -2px;
    border-radius: 0;
  }
  .t,
  .k {
    font-size: 13px;
    color: var(--muted);
  }
  .h {
    color: var(--muted);
  }
  .s {
    font: 600 11px/1 var(--mono);
    letter-spacing: 0.1em;
    color: var(--ok);
  }
  .row.muted .s {
    color: var(--muted);
  }
  .row.hot .s {
    color: var(--hot);
  }
  .ed {
    margin-right: 10px;
    font: 600 10px/1 var(--mono);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--hot);
  }
  .cont {
    margin-right: 10px;
    font: 600 10px/1 var(--mono);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .row.muted .ed {
    color: var(--muted);
  }
  .row.learn .h {
    color: var(--text);
  }

  .row.learn .pair {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pair .pa,
  .pair .pb {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pair .pa {
    color: var(--muted);
    text-decoration: line-through;
    text-decoration-color: rgba(139, 150, 174, 0.6);
  }

  /* the hold: an unacknowledged row carries its state as an inverted stamp until it is opened */
  .stamp {
    display: inline-block;
    padding: 5px 7px;
    margin-left: -7px;
    border-radius: 3px;
    line-height: 1;
    letter-spacing: 0.08em;
  }
  .row.lit .stamp {
    background: var(--hot);
    color: var(--hot-ink);
  }
  .row.lit .t {
    color: var(--hot);
  }
  .row.sel {
    background: var(--panel-2);
  }
  .row.sel:not(.lit) .t {
    color: var(--text);
  }
  .rows:has(.sel) .row:not(.sel):not(.lit) .p {
    color: #b9c2d3;
  }

  .empty {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 14px;
    padding: 48px;
    text-align: center;
    color: var(--muted);
  }
  .empty .big {
    font-size: 28px;
    color: var(--text);
  }
  .empty kbd {
    font-size: 13px;
    color: var(--text);
  }
  .foot {
    font-size: 10px;
  }
  .manage {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 36px;
    padding: 4px 0 10px;
  }
  .manage .ask {
    color: var(--muted);
    font-size: 13px;
    margin-right: auto;
  }
  .btn-danger {
    background: var(--rec);
    color: #1a0606;
    border: 0;
  }
  .btn-danger:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .row {
    position: relative;
  }
  .row.selecting > .t {
    padding-left: 40px;
  }
  .box {
    position: absolute;
    left: 14px;
    top: 50%;
    transform: translateY(-50%);
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    font: 600 11px/1 var(--mono);
    color: var(--hot-ink);
  }
  .box.on {
    background: var(--hot);
    border-color: var(--hot);
  }
</style>
