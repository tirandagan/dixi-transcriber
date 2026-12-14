<script lang="ts">
  import { onMount } from "svelte";
  import { marked } from "marked";
  import DOMPurify from "dompurify";
  import { api, type EvalCase } from "$lib/api";
  import { secs } from "$lib/board";

  const TOTAL = 18; // cleanup.rs: 14 EVAL_CASES + 4 CONTINUATION_CASES (both lengths are asserted there)

  let text = $state("");
  let saved = $state("");
  let view = $state<"edit" | "preview">("edit");
  let note = $state("");
  let saving = $state(false);
  let running = $state(false);
  let cases = $state<EvalCase[]>([]);
  let error = $state("");

  const dirty = $derived(text !== saved);
  const html = $derived(view === "preview" ? DOMPurify.sanitize(marked.parse(text, { async: false })) : "");
  const words = $derived(text.trim() ? text.trim().split(/\s+/).length : 0);
  const fellBack = $derived(cases.filter((c) => c.fallback).length);
  const avg = $derived(cases.length ? cases.reduce((a, c) => a + c.ms, 0) / cases.length : 0);

  onMount(() => {
    api.get_prompt().then((p) => (text = saved = p));
    const un = api.onEvalProgress((c) => {
      if (running) cases.push(c);
    });
    return () => un.then((f) => f());
  });

  async function save() {
    saving = true;
    try {
      await api.set_prompt(text);
      saved = text;
      note = "Saved. The next dictation and the checks use this version.";
    } catch (e) {
      note = `Could not save: ${e}`;
    } finally {
      saving = false;
    }
  }

  async function run() {
    running = true;
    error = "";
    cases = [];
    try {
      const all = await api.run_eval();
      if (cases.length < all.length) cases = all;
    } catch (e) {
      error = `The checks stopped: ${e}`;
    } finally {
      running = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key === "s") {
      e.preventDefault();
      if (dirty) save();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="page">
  <header class="head">
    <h1 class="display">Rules</h1>
    <p class="sub">The cleanup prompt: everything the model is told before it sees what you said.</p>
  </header>

  <div class="split">
    <section class="editor" aria-label="Cleanup prompt">
      <div class="bar">
        <div class="seg-ctl" role="group" aria-label="View">
          <button aria-pressed={view === "edit"} onclick={() => (view = "edit")}>Edit</button>
          <button aria-pressed={view === "preview"} onclick={() => (view = "preview")}>Preview</button>
        </div>
        <span class="label num">{words} words</span>
        <span class="state label" class:hot={dirty}>{dirty ? "Unsaved" : "Saved"}</span>
        <button class="btn btn-primary" onclick={save} disabled={!dirty || saving}>{saving ? "Saving…" : "Save prompt"}</button>
      </div>
      {#if view === "edit"}
        <label class="sr-only" for="prompt">Cleanup prompt, Markdown</label>
        <textarea id="prompt" bind:value={text} spellcheck="false"></textarea>
      {:else}
        <!-- Sanitized with DOMPurify above. -->
        <article class="md">{@html html}</article>
      {/if}
      {#if note}<p class="note" role="status">{note}</p>{/if}
    </section>

    <section class="checks" aria-labelledby="checks-h">
      <div class="checks-head">
        <div class="score">
          <p class="display big num" aria-label="{cases.length ? `${cases.length - fellBack} of ${TOTAL} cleaned` : `${TOTAL} checks, not run yet`}">{cases.length ? cases.length - fellBack : "—"}<span class="of">/{TOTAL}</span></p>
          <h2 id="checks-h">Regression checks</h2>
        </div>
        <p class="what">Eighteen sentences that each once went wrong: corrections, lists, paragraph breaks, questions that must not be answered, spoken punctuation, and dictations made in pieces. Run them after a change to see nothing broke.</p>
        <div class="run">
          <button class="btn btn-primary" onclick={run} disabled={running || dirty}>
            {running ? `Running ${cases.length}/${TOTAL}…` : `Run the ${TOTAL} checks`}
          </button>
          {#if dirty}
            <p class="hint">Save the prompt first: the checks run the saved version.</p>
          {:else if cases.length && !running}
            <p class="hint num">{fellBack ? `${fellBack} fell back to raw` : "None fell back"} · {secs(avg)} average</p>
          {/if}
        </div>
        {#if error}<p class="err" role="alert">{error}</p>{/if}
      </div>

      <div class="board">
        <div class="hd label" aria-hidden="true"><span>#</span><span>Said</span><span>Written</span><span class="r">Took</span></div>
        {#if cases.length === 0}
          <p class="empty">{running ? "Starting the model…" : "No run yet. Results stream in here, one row per sentence."}</p>
        {:else}
          <ol class="rows" aria-live="polite">
            {#each cases as c, i (i)}
              <li class="row" class:fb={c.fallback}>
                <span class="n num">{String(i + 1).padStart(2, "0")}</span>
                <span class="in">{#if c.previous}<span class="prev">after “{c.previous}”</span>{/if}{c.input}</span>
                <span class="out">
                  {#if c.fallback}<span class="tag">RAW · {c.fallback}</span>{/if}
                  {c.output || "(nothing: filler only)"}
                </span>
                <span class="ms num r">{secs(c.ms)}</span>
              </li>
            {/each}
          </ol>
        {/if}
      </div>
    </section>
  </div>
</div>

<style>
  .page {
    height: 100%;
    display: grid;
    grid-template-rows: auto 1fr;
    gap: 20px;
    padding: 24px var(--gutter) 20px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 20px;
  }
  h1 {
    font-size: 28px;
  }
  .sub {
    color: var(--muted);
  }
  .split {
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 24px;
  }
  .editor,
  .checks {
    min-height: 0;
    display: grid;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .editor {
    grid-template-rows: auto 1fr auto;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 12px 14px 12px 12px;
    border-bottom: 1px dashed var(--line-strong);
  }
  .bar .state {
    margin-left: auto;
  }
  .bar .state.hot {
    color: var(--hot);
  }
  .seg-ctl {
    display: flex;
    padding: 3px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
  }
  .seg-ctl button {
    height: 28px;
    padding: 0 14px;
    border-radius: 5px;
    font-size: 13px;
    font-weight: 500;
    color: var(--muted);
  }
  .seg-ctl button[aria-pressed="true"] {
    background: var(--panel-2);
    color: var(--text);
  }
  textarea {
    width: 100%;
    height: 100%;
    resize: none;
    padding: 18px 22px;
    background: var(--board);
    border: 0;
    outline: none;
    font: 400 13px/1.7 var(--mono);
    color: var(--text);
    tab-size: 2;
  }
  textarea:focus-visible {
    box-shadow: inset 0 0 0 2px rgba(251, 146, 60, 0.5);
  }
  .md {
    overflow-y: auto;
    padding: 20px 26px;
    background: var(--board);
    line-height: 1.6;
  }
  .md :global(h1),
  .md :global(h2),
  .md :global(h3) {
    font-family: var(--display);
    letter-spacing: -0.01em;
    margin: 1.4em 0 0.5em;
  }
  .md :global(h1:first-child) {
    margin-top: 0;
  }
  .md :global(p),
  .md :global(ul),
  .md :global(ol) {
    margin: 0 0 0.9em;
    max-width: 72ch;
  }
  .md :global(li) {
    margin: 0.3em 0;
  }
  .md :global(code) {
    font: 12px var(--mono);
    padding: 1px 5px;
    background: var(--panel-2);
    border-radius: 4px;
  }
  .note {
    padding: 10px 16px;
    border-top: 1px solid var(--line);
    color: var(--ok);
    font-size: 13px;
  }

  .checks {
    grid-template-rows: auto 1fr;
  }
  .checks-head {
    padding: 18px 20px;
    border-bottom: 1px dashed var(--line-strong);
    display: grid;
    gap: 10px;
  }
  .score {
    display: flex;
    align-items: baseline;
    gap: 14px;
  }
  .big {
    font-size: 44px;
    line-height: 1;
  }
  .of {
    color: var(--muted);
    font-size: 24px;
  }
  h2 {
    font: 600 16px/1.3 var(--sans);
  }
  .what {
    color: var(--muted);
    font-size: 13px;
    max-width: 64ch;
  }
  .run {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-top: 4px;
  }
  .hint {
    font-size: 13px;
    color: var(--muted);
  }
  .err {
    color: var(--hot);
    font-size: 13px;
  }
  .board {
    min-height: 0;
    display: grid;
    grid-template-rows: auto 1fr;
  }
  .hd,
  .row {
    display: grid;
    grid-template-columns: 48px minmax(0, 1fr) minmax(0, 1fr) 76px;
  }
  .hd {
    height: 36px;
    align-items: center;
    background: var(--board);
    border-bottom: 1px solid var(--line);
    font-size: 10px;
  }
  .hd span,
  .row > span {
    padding: 0 12px;
  }
  .r {
    text-align: right;
  }
  .rows {
    list-style: none;
    padding: 0;
    overflow-y: auto;
  }
  .row {
    min-height: var(--row);
    padding: 11px 0;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
    animation: arrive var(--move) var(--ease);
  }
  @keyframes arrive {
    from {
      transform: translateY(-8px);
      opacity: 0;
    }
  }
  .n,
  .ms {
    color: var(--muted);
    font-size: 12px;
  }
  .in {
    color: var(--muted);
  }
  .prev {
    display: block;
    margin-bottom: 4px;
    font: 600 10px/1.4 var(--mono);
    letter-spacing: 0.04em;
    color: var(--muted);
    opacity: 0.8;
  }
  .out {
    white-space: pre-wrap;
  }
  .tag {
    display: block;
    margin-bottom: 4px;
    font: 600 10px/1.4 var(--mono);
    letter-spacing: 0.1em;
    color: var(--muted);
  }
  .row.fb .out {
    color: var(--muted);
  }
  .empty {
    padding: 28px 20px;
    color: var(--muted);
  }
</style>
