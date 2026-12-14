<script lang="ts">
  import { api, type HistoryEntry, type LearnResult } from "$lib/api";
  import { hhmmss, day, todayStr, secs, scan, learnSummary } from "$lib/board";
  import { tick } from "svelte";
  import Becomes from "./Becomes.svelte";

  let {
    entry,
    seq,
    latest,
    onclose,
    onlearned,
  }: { entry: HistoryEntry; seq: number; latest: boolean; onclose: () => void; onlearned?: () => void } = $props();

  const SOURCE = { Correction: "your corrections", Dictionary: "your dictionary", Cleanup: "the cleanup rules" } as const;

  let editing = $state(false);
  let draft = $state("");
  let busy = $state(false);
  let error = $state("");
  let learned = $state<LearnResult | null>(null);
  let flash = $state<"" | "copied" | "pasted">("");
  let editor = $state<HTMLTextAreaElement>();

  // A different row resets the pass.
  let lastId = "";
  $effect.pre(() => {
    if (entry.id !== lastId) {
      lastId = entry.id;
      editing = false;
      learned = null;
      error = "";
      flash = "";
    }
  });

  const isLearn = $derived(entry.mode === "learn");
  // Real microphone levels when the entry recorded them; otherwise an abstract scan block keyed from the id.
  const levels = $derived(entry.levels?.length ? entry.levels : null);
  const code = $derived(scan(entry.id));
  const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
  const when = $derived(
    day(entry.ts) === todayStr() ? "TODAY" : `${MONTHS[Number(entry.ts.slice(5, 7)) - 1]} ${Number(entry.ts.slice(8, 10))}`,
  );

  async function openEditor() {
    draft = entry.text;
    editing = true;
    learned = null;
    error = "";
    await tick();
    editor?.focus();
  }

  async function submit(ev: SubmitEvent) {
    ev.preventDefault();
    busy = true;
    error = "";
    try {
      learned = await api.teach(entry.text, draft);
      editing = false;
      onlearned?.();
    } catch (e) {
      error = `Could not learn from this: ${e}. Your text is still here; try again.`;
    } finally {
      busy = false;
    }
  }

  async function copy() {
    await api.copy_text(entry.id);
    show("copied");
  }
  async function pasteAgain() {
    await api.paste_again();
    show("pasted");
  }
  function show(f: "copied" | "pasted") {
    flash = f;
    setTimeout(() => (flash = ""), 1400);
  }

  function onkey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    e.stopPropagation();
    if (editing) editing = false;
    else onclose();
  }

  function fallbackWhy(r: string): string {
    if (r === "empty") return "The cleanup returned nothing.";
    if (r === "runaway") return "The cleanup ran on far longer than what was said.";
    if (r === "duplicated") return "The cleanup repeated itself.";
    return `The cleanup failed (${r}).`;
  }

  const arrow = (pair: string) => pair.split(" -> ");
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="pass" aria-label="Selected dictation" onkeydown={onkey}>
  <div class="seg head">
    <div class="when">
      <p class="display time">{hhmmss(entry.ts)}</p>
    </div>
    <button class="close" onclick={onclose} aria-label="Close (Esc)">
      <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
    </button>
    <dl class="fields">
      <div><dt class="label">Seq</dt><dd class="num">{String(seq).padStart(3, "0")}</dd></div>
      <div><dt class="label">Day</dt><dd class="num">{when}</dd></div>
      {#if !isLearn}
        <div><dt class="label">Hear</dt><dd class="num">{secs(entry.asr_ms)}</dd></div>
        <div><dt class="label">Clean</dt><dd class="num">{entry.clean_ms ? secs(entry.clean_ms) : "off"}</dd></div>
      {/if}
    </dl>
    {#if levels}
      <div class="strip" role="img" aria-label="Microphone level during the recording">
        {#each levels as h, i (i)}<span style="--h:{Math.max(0.06, Math.min(1, h * 1.4))}"></span>{/each}
      </div>
    {:else}
      <svg class="scan" viewBox="0 0 120 10" preserveAspectRatio="none" aria-hidden="true">
        {#each code as b (b.x)}<rect x={b.x} y="0" width={b.w} height="10" />{/each}
      </svg>
    {/if}
  </div>

  {#if isLearn}
    <section class="seg">
      <h3 class="label">Pasted</h3>
      <p class="text">{entry.pasted}</p>
    </section>
    <section class="seg">
      <h3 class="label">Corrected to</h3>
      <p class="text">{entry.corrected}</p>
    </section>
    <section class="seg ok">
      <h3 class="label">{learnSummary(entry)}</h3>
      {#if entry.corrections?.length || entry.terms?.length}
        <ul class="changes">
          {#each entry.corrections ?? [] as c}
            {@const [a, b] = arrow(c)}
            <li><span class="from">{a}</span><Becomes /><b>{b}</b></li>
          {/each}
          {#each entry.terms ?? [] as t}
            <li><b>{t}</b><span class="src">added to your dictionary</span></li>
          {/each}
        </ul>
      {/if}
    </section>
    <div class="actions">
      <a class="btn btn-quiet wide" href="/words">Edit in Words</a>
    </div>
  {:else}
    <section class="seg">
      <h3 class="label">Heard</h3>
      <p class="text heard">{entry.raw || "(silence)"}</p>
    </section>

    {#if entry.changes.length}
      <section class="seg hot">
        <h3 class="label">Changed</h3>
        <ul class="changes">
          {#each entry.changes as c}
            <li>
              <span class="from">{c.from}</span><Becomes /><b>{c.to}</b>
              <span class="src">from {SOURCE[c.source]}</span>
            </li>
          {/each}
        </ul>
      </section>
    {:else if entry.fallback}
      <section class="seg">
        <h3 class="label">Fell back to raw</h3>
        <p class="text muted">{fallbackWhy(entry.fallback)} The transcript was pasted as heard.</p>
      </section>
    {:else if entry.mode === "raw"}
      <section class="seg">
        <h3 class="label">Changed</h3>
        <p class="text muted">Cleanup was off; the transcript was pasted as heard.</p>
      </section>
    {:else}
      <section class="seg">
        <h3 class="label">Changed</h3>
        <p class="text muted">No corrections applied.</p>
      </section>
    {/if}

    <section class="seg">
      <h3 class="label">Pasted</h3>
      <p class="text">{entry.text || "(nothing pasted)"}</p>
    </section>

    {#if learned}
      <section class="seg ok" aria-live="polite">
        <h3 class="label">{learned.corrections.length || learned.terms.length ? "Learned" : "Nothing new"}</h3>
        {#if learned.corrections.length || learned.terms.length}
          <ul class="changes">
            {#each learned.corrections as c}
              {@const [a, b] = arrow(c)}
              <li><span class="from">{a}</span><Becomes /><b>{b}</b></li>
            {/each}
            {#each learned.terms as t}
              <li><b>{t}</b><span class="src">added to your dictionary</span></li>
            {/each}
          </ul>
          <p class="note">Next time it is written your way.</p>
        {:else}
          <p class="text muted">The corrected text matched what was pasted.</p>
        {/if}
      </section>
    {/if}

    {#if editing}
      <form class="seg teach" onsubmit={submit}>
        <label class="label" for="teach-text">Corrected text</label>
        <textarea id="teach-text" class="field" bind:this={editor} bind:value={draft} rows="5"></textarea>
        <p class="note">Fix the words that came out wrong. Names, emails and jargon you fix are learned.</p>
        {#if error}<p class="err" role="alert">{error}</p>{/if}
        <div class="row">
          <button class="btn btn-primary" type="submit" disabled={busy || draft.trim() === entry.text.trim()}>
            {busy ? "Learning…" : "Learn this correction"}
          </button>
          <button class="btn btn-quiet" type="button" onclick={() => (editing = false)}>Cancel</button>
        </div>
      </form>
    {:else}
      <div class="actions">
        {#if entry.text}
          <button class="btn btn-primary wide" onclick={openEditor}>Teach a correction</button>
          <div class="row">
            <button class="btn btn-quiet" onclick={copy}>{flash === "copied" ? "Copied" : "Copy again"}</button>
            {#if latest}
              <button class="btn btn-quiet" onclick={pasteAgain}>{flash === "pasted" ? "Pasted" : "Paste again"}</button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</aside>

<style>
  .pass {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: auto;
    max-height: 100%;
    align-self: start;
  }
  .seg {
    padding: 16px 20px;
    border-bottom: 1px dashed var(--line-strong);
  }
  .seg .label {
    margin-bottom: 8px;
  }
  .head {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 4px 12px;
    padding-top: 18px;
  }
  .time {
    font-size: 34px;
    line-height: 1.05;
  }
  .fields {
    grid-column: 1 / -1;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    margin-top: 12px;
  }
  .fields div {
    padding: 0 12px;
  }
  .fields div:first-child {
    padding-left: 0;
  }
  .fields div + div {
    border-left: 1px solid var(--line);
  }
  .fields dt {
    font-size: 10px;
    margin-bottom: 6px;
  }
  .fields dd {
    font-size: 13px;
    font-weight: 500;
  }
  .close {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    color: var(--muted);
    border-radius: var(--radius-s);
    transition: color 160ms var(--ease), background-color 160ms var(--ease);
  }
  .close:hover {
    color: var(--text);
    background: rgba(226, 232, 240, 0.06);
  }
  .strip {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 28px;
    margin-top: 12px;
  }
  .strip span {
    flex: 1;
    height: calc(var(--h) * 100%);
    background: rgba(226, 232, 240, 0.22);
    border-radius: 1px;
  }
  .scan {
    grid-column: 1 / -1;
    display: block;
    width: 100%;
    height: 22px;
    margin-top: 14px;
    fill: rgba(226, 232, 240, 0.2);
    shape-rendering: crispEdges;
  }
  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .heard,
  .muted {
    color: var(--muted);
  }
  .seg.hot {
    background: var(--hot-wash-2);
  }
  .seg.hot .label {
    color: var(--hot);
  }
  .seg.ok .label {
    color: var(--ok);
  }
  .changes {
    list-style: none;
    padding: 0;
    display: grid;
    gap: 6px;
  }
  .changes li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 8px;
  }
  .from {
    color: var(--muted);
    text-decoration: line-through;
    text-decoration-color: rgba(139, 150, 174, 0.6);
  }
  .changes b {
    font-weight: 600;
  }
  .seg.hot b {
    color: var(--hot);
  }
  .seg.ok b {
    color: var(--ok);
  }
  .src {
    flex-basis: 100%;
    font: 500 11px/1.4 var(--mono);
    letter-spacing: 0.06em;
    color: var(--muted);
  }
  .note {
    margin-top: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .err {
    margin-top: 8px;
    font-size: 13px;
    color: var(--hot);
  }
  .actions {
    padding: 16px 20px 20px;
    display: grid;
    gap: 10px;
  }
  .row {
    display: flex;
    gap: 10px;
  }
  .row > .btn {
    flex: 1;
  }
  .wide {
    width: 100%;
  }
  .teach {
    display: grid;
    gap: 8px;
    border-bottom: 0;
  }
  .teach .label {
    margin: 0;
  }
  textarea.field {
    height: auto;
    padding: 10px 12px;
    resize: vertical;
    line-height: 1.5;
  }
  .teach .row {
    margin-top: 6px;
  }
</style>
