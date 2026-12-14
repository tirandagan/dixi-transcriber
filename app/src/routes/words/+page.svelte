<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api } from "$lib/api";
  import Becomes from "$lib/components/Becomes.svelte";

  let terms = $state<string[]>([]);
  let pairs = $state<[string, string][]>([]);
  let savedTerms = $state("");
  let savedPairs = $state("");
  let newTerm = $state("");
  let newWrong = $state("");
  let newRight = $state("");
  let note = $state("");
  let busy = $state(false);
  let termList = $state<HTMLUListElement>();
  /** Edits rejected from the Board ("That edit was wrong"): [heard, written]. */
  let kept = $state<[string, string][]>([]);
  /** The pair just removed, offered back until the next removal. */
  let undoPair = $state<[string, string] | null>(null);
  let pairList = $state<HTMLUListElement>();

  const clean = (t: string[]) => t.map((s) => s.trim()).filter(Boolean);
  const cleanPairs = (p: [string, string][]) =>
    p.map(([a, b]) => [a.trim(), b.trim()] as [string, string]).filter(([a, b]) => a && b);
  const termsDirty = $derived(JSON.stringify(clean(terms)) !== savedTerms);
  const pairsDirty = $derived(JSON.stringify(cleanPairs(pairs)) !== savedPairs);

  onMount(async () => {
    const [t, p, k] = await Promise.all([api.get_dictionary(), api.get_corrections(), api.get_kept()]);
    kept = k;
    terms = t;
    pairs = p;
    savedTerms = JSON.stringify(clean(t));
    savedPairs = JSON.stringify(cleanPairs(p));
  });

  function say(s: string) {
    note = s;
    setTimeout(() => note === s && (note = ""), 3000);
  }

  async function addTerm(e: SubmitEvent) {
    e.preventDefault();
    const t = newTerm.trim();
    if (!t) return;
    if (!terms.includes(t)) terms.push(t);
    newTerm = "";
  }
  async function addPair(e: SubmitEvent) {
    e.preventDefault();
    if (!newWrong.trim() || !newRight.trim()) return;
    pairs.push([newWrong.trim(), newRight.trim()]);
    newWrong = newRight = "";
    await tick();
    pairList?.lastElementChild?.scrollIntoView({ block: "nearest" });
  }

  /** A saved pair goes at once (file rewritten, rules reloaded, recorded in history), with an undo;
   *  a pair added or edited here and not saved yet is only dropped from the list. */
  async function removePair(i: number) {
    const [a, b] = pairs[i].map((x) => x.trim());
    const saved: [string, string][] = JSON.parse(savedPairs || "[]");
    if (!saved.some(([x, y]) => x === a && y === b)) {
      pairs.splice(i, 1);
      return;
    }
    try {
      await api.remove_correction(a, b);
      pairs.splice(i, 1);
      savedPairs = JSON.stringify(saved.filter(([x, y]) => !(x === a && y === b)));
      undoPair = [a, b];
    } catch (e) {
      say(`Could not remove ${a} → ${b}: ${e}`);
    }
  }
  async function restorePair() {
    if (!undoPair) return;
    const [a, b] = undoPair;
    try {
      await api.restore_correction(a, b);
      pairs.push([a, b]);
      savedPairs = JSON.stringify([...JSON.parse(savedPairs || "[]"), [a, b]]);
      undoPair = null;
      say(`Restored ${a} → ${b}.`);
    } catch (e) {
      say(`Could not restore ${a} → ${b}: ${e}`);
    }
  }
  async function forget(i: number) {
    const [f, t] = kept[i];
    try {
      await api.forget_kept(f, t);
      kept.splice(i, 1);
      say(`"${f || t}" is no longer kept as spoken.`);
    } catch (e) {
      say(`Could not change that: ${e}`);
    }
  }

  // Saving also reloads the rules (set_dictionary / set_corrections), so the next dictation uses them.
  async function saveTerms() {
    const t = clean(terms);
    try {
      await api.set_dictionary(t);
      terms = t;
      savedTerms = JSON.stringify(t);
      say(`Dictionary saved: ${t.length} terms. The next dictation uses them.`);
    } catch (e) {
      say(`Could not save the dictionary: ${e}`);
    }
  }
  async function savePairs() {
    const p = cleanPairs(pairs);
    try {
      await api.set_corrections(p);
      pairs = p;
      savedPairs = JSON.stringify(p);
      say(`Corrections saved: ${p.length} pairs. The next dictation uses them.`);
    } catch (e) {
      say(`Could not save the corrections: ${e}`);
    }
  }
  async function reload() {
    busy = true;
    try {
      await api.reload_rules();
      say("In use. The next dictation uses these words and corrections.");
    } catch (e) {
      say(`Could not apply these lists: ${e}. Save them, then try again.`);
    } finally {
      busy = false;
    }
  }
</script>

<div class="page">
  <header class="head">
    <h1 class="display">Words</h1>
    <p class="note" role="status" aria-live="polite">{note}</p>
    <button class="btn btn-quiet" onclick={reload} disabled={busy} title="Saving already applies a list. This re-reads both files, for edits made outside Dixi.">{busy ? "Applying…" : "Use these now"}</button>
  </header>

  <div class="cols">
    <section class="col" aria-labelledby="dict-h">
      <div class="col-head">
        <p class="display count num">{clean(terms).length}</p>
        <div>
          <h2 id="dict-h">Dictionary</h2>
          <p class="what">Names and terms spelled exactly the way you want them written. The cleanup uses these spellings when it hears them.</p>
        </div>
      </div>
      <ul class="list" bind:this={termList}>
        {#each terms as _, i (i)}
          <li class="line">
            <input class="cell" bind:value={terms[i]} aria-label="Term {i + 1}" spellcheck="false" />
            <button class="rm" onclick={() => terms.splice(i, 1)} aria-label="Remove {terms[i]}">
              <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
            </button>
          </li>
        {/each}
      </ul>
      <form class="add" onsubmit={addTerm}>
        <input class="field" bind:value={newTerm} placeholder="Add a term, e.g. Supabase" aria-label="New term" spellcheck="false" />
        <button class="btn btn-quiet" type="submit" disabled={!newTerm.trim()}>Add</button>
      </form>
      <div class="foot">
        <span class="label">{termsDirty ? "Unsaved changes" : "Saved"}</span>
        <button class="btn btn-primary" onclick={saveTerms} disabled={!termsDirty}>Save dictionary</button>
      </div>
    </section>

    <section class="col" aria-labelledby="corr-h">
      <div class="col-head">
        <p class="display count num">{cleanPairs(pairs).length}</p>
        <div>
          <h2 id="corr-h">Corrections</h2>
          <p class="what">Exact fixes: the left side is replaced by the right, whole words, any capitalization. Teaching from the Board adds them here.</p>
        </div>
      </div>
      <div class="pair-hd label" aria-hidden="true"><span>Heard as</span><span></span><span>Write as</span></div>
      <ul class="list" bind:this={pairList}>
        {#each pairs as _, i (i)}
          <li class="line pair">
            <input class="cell" bind:value={pairs[i][0]} aria-label="Correction {i + 1}, heard as" spellcheck="false" />
            <span class="arrow"><Becomes label={false} /></span>
            <input class="cell" bind:value={pairs[i][1]} aria-label="Correction {i + 1}, write as" spellcheck="false" />
            <button class="rm" onclick={() => removePair(i)} aria-label="Remove correction {pairs[i][0]}" title="Remove now (you can undo)">
              <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
            </button>
          </li>
        {/each}
      </ul>
      <form class="add pair-add" onsubmit={addPair}>
        <input class="field" bind:value={newWrong} placeholder="Heard as" aria-label="New correction, heard as" spellcheck="false" />
        <span class="arrow"><Becomes label={false} /></span>
        <input class="field" bind:value={newRight} placeholder="Write as" aria-label="New correction, write as" spellcheck="false" />
        <button class="btn btn-quiet" type="submit" disabled={!newWrong.trim() || !newRight.trim()}>Add</button>
      </form>
      <div class="foot">
        {#if undoPair}
          <span class="undo" aria-live="polite">
            Removed {undoPair[0]} → {undoPair[1]}
            <button class="link" onclick={restorePair}>Undo</button>
          </span>
        {:else}
          <span class="label">{pairsDirty ? "Unsaved changes" : "Saved"}</span>
        {/if}
        <button class="btn btn-primary" onclick={savePairs} disabled={!pairsDirty}>Save corrections</button>
      </div>
    </section>
  </div>

  {#if kept.length}
    <section class="kept" aria-labelledby="kept-h">
      <h2 id="kept-h">Kept as spoken <span class="num">{kept.length}</span></h2>
      <p class="what">Edits you marked wrong on the Board. The cleanup is told to leave these words as you said them.</p>
      <ul>
        {#each kept as [from, to], i (from + "\u0000" + to)}
          <li>
            {#if !from}
              <span class="k-not">never add</span><span class="k-from">{to}</span>
            {:else}
              <span class="k-from">{from}</span><span class="k-not">{to ? `not ${to}` : "never dropped"}</span>
            {/if}
            <button class="rm" onclick={() => forget(i)} aria-label="Stop keeping {from || to}">
              <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
            </button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

<style>
  .page {
    height: 100%;
    display: grid;
    grid-template-rows: auto 1fr auto;
    gap: 20px;
    padding: 24px var(--gutter) 20px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 20px;
  }
  h1 {
    font-size: 28px;
  }
  .note {
    margin-left: auto;
    color: var(--ok);
    font-size: 13px;
  }
  .cols {
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 7fr);
    gap: 24px;
  }
  .col {
    min-height: 0;
    display: grid;
    grid-template-rows: auto auto 1fr auto auto;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .col-head {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 18px;
    align-items: start;
    padding: 18px 20px;
    border-bottom: 1px dashed var(--line-strong);
  }
  .count {
    font-family: var(--display);
    font-size: 44px;
    line-height: 1;
    min-width: 2ch;
  }
  h2 {
    font: 600 16px/1.3 var(--sans);
  }
  .what {
    margin-top: 4px;
    color: var(--muted);
    font-size: 13px;
    max-width: 56ch;
  }
  .pair-hd {
    display: grid;
    grid-template-columns: 1fr 20px 1fr 36px;
    gap: 8px;
    padding: 12px 20px 8px;
    font-size: 10px;
  }
  .col:first-child .list {
    grid-row: 2 / 4;
  }
  .list {
    list-style: none;
    padding: 0;
    overflow-y: auto;
    min-height: 0;
  }
  .line {
    display: grid;
    grid-template-columns: 1fr 36px;
    align-items: center;
    height: var(--row);
    padding: 0 12px 0 8px;
    border-bottom: 1px solid var(--line);
  }
  .line.pair {
    grid-template-columns: 1fr 20px 1fr 36px;
    gap: 8px;
  }
  .cell {
    height: 32px;
    min-width: 0;
    padding: 0 12px;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 6px;
    font: 500 13px/1 var(--mono);
  }
  .cell:hover {
    border-color: var(--line);
  }
  .cell:focus-visible {
    outline: none;
    border-color: var(--hot);
    background: var(--board);
  }
  .arrow {
    display: grid;
    color: var(--muted);
    justify-self: center;
  }
  .rm {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    color: var(--muted);
    border-radius: 6px;
    opacity: 0.6;
    transition: opacity 160ms var(--ease), color 160ms var(--ease), background-color 160ms var(--ease);
  }
  .line:hover .rm,
  .rm:focus-visible {
    opacity: 1;
  }
  .rm:hover {
    color: var(--hot);
    background: var(--hot-wash-2);
  }
  .add {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 14px 20px;
    border-top: 1px dashed var(--line-strong);
  }
  .add .field {
    flex: 1;
    min-width: 0;
    font: 500 13px/1 var(--mono);
  }
  .undo {
    font-size: 13px;
    color: var(--muted);
  }
  .link {
    margin-left: 6px;
    font: 500 13px/1.4 var(--sans);
    color: var(--text);
    text-decoration: underline;
    text-decoration-color: var(--line-strong);
    text-underline-offset: 3px;
  }
  .link:hover {
    text-decoration-color: currentColor;
  }
  .kept {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 18px;
    align-items: baseline;
    padding: 14px 20px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }
  .kept h2 .num {
    margin-left: 6px;
    font: 500 12px/1 var(--mono);
    color: var(--muted);
  }
  .kept ul {
    grid-column: 1 / -1;
    list-style: none;
    padding: 0;
    margin-top: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    max-height: 96px;
    overflow-y: auto;
  }
  .kept li {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 4px 0 12px;
    border: 1px solid var(--line-strong);
    border-radius: 999px;
    font: 500 12px/1 var(--mono);
  }
  .k-not {
    color: var(--muted);
  }
  .kept .rm {
    width: 24px;
    height: 24px;
    border-radius: 999px;
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 20px 16px;
    border-top: 1px solid var(--line);
  }
</style>
