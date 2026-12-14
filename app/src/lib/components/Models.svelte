<script lang="ts">
  import { onMount } from "svelte";
  import { api, modelReady, pct, type ModelStatus, type ModelKind } from "$lib/api";
  import { live } from "$lib/app.svelte";

  const MODELS: { kind: ModelKind; name: string; job: string; size: number }[] = [
    { kind: "Asr", name: "Cohere Transcribe 2 Nano", job: "Hears you: speech to text", size: 528 * 1024 ** 2 },
    { kind: "Llm", name: "Qwen3 4B Instruct", job: "Cleans up: punctuation, lists, your spellings", size: 2.5 * 1024 ** 3 },
  ];

  let progress = $state<Record<string, { bytes: number; total: number }>>({});
  let error = $state("");
  let starting = $state(false);

  onMount(() => {
    const subs = [
      api.onModelProgress((p) => (progress[p.kind] = { bytes: p.bytes, total: p.total })),
      // The core announces the status when a download ends, finished or failed; drop the last
      // progress so a stopped download does not keep the button disabled at its last percent.
      // While one is running, the next progress event puts it back within moments.
      api.onStatusChanged(() => (progress = {})),
    ];
    return () => subs.forEach((p) => p.then((f) => f()));
  });

  function statusOf(kind: ModelKind): ModelStatus | null {
    const s = live.status;
    return s ? (kind === "Asr" ? s.asr : s.llm) : null;
  }
  function prog(kind: ModelKind): { bytes: number; total: number } | null {
    const s = statusOf(kind);
    if (s && typeof s === "object" && "Downloading" in s) return s.Downloading;
    const p = progress[kind];
    return p && p.bytes < p.total ? p : null;
  }
  const allReady = $derived(!!live.status && modelReady(live.status.asr) && modelReady(live.status.llm));
  const busy = $derived(starting || MODELS.some((m) => prog(m.kind)));

  function size(b: number) {
    return b >= 1024 ** 3 ? `${(b / 1024 ** 3).toFixed(2)} GB` : `${Math.round(b / 1024 ** 2)} MB`;
  }
  function word(kind: ModelKind): { text: string; tone: string } {
    const s = statusOf(kind);
    if (prog(kind)) return { text: `${pct(prog(kind)!.bytes, prog(kind)!.total)}%`, tone: "hot" };
    if (!s) return { text: "…", tone: "muted" };
    if (s === "Loaded") return { text: "LOADED", tone: "ok" };
    if (s === "Present") return { text: "READY", tone: "ok" };
    if (s === "Loading") return { text: "LOADING", tone: "hot" };
    if (s === "Missing") return { text: "MISSING", tone: "hot" };
    if (typeof s === "object" && "Failed" in s) return { text: "FAILED", tone: "hot" };
    return { text: "", tone: "muted" };
  }

  async function download() {
    starting = true;
    error = "";
    try {
      await api.download_models();
    } catch (e) {
      error = `Download stopped: ${e}. It resumes where it left off when you try again.`;
    } finally {
      starting = false;
    }
  }
</script>

<div class="models">
  {#each MODELS as m}
    {@const w = word(m.kind)}
    {@const p = prog(m.kind)}
    {@const s = statusOf(m.kind)}
    <div class="model">
      <div class="who">
        <p class="name">{m.name}</p>
        <p class="job">{m.job}</p>
      </div>
      <p class="size num">{p ? `${size(p.bytes)} / ${size(p.total)}` : size(m.size)}</p>
      <p class="state {w.tone}">{w.text}</p>
      {#if p}
        <div class="bar" role="progressbar" aria-label="{m.name} download" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct(p.bytes, p.total)}>
          <span style="transform: scaleX({p.bytes / p.total})"></span>
        </div>
      {/if}
      {#if s && typeof s === "object" && "Failed" in s}<p class="err">{s.Failed}</p>{/if}
    </div>
  {/each}
  <div class="act">
    {#if allReady}
      <p class="ok-note">Both models are on this computer. Nothing is sent anywhere.</p>
    {:else}
      <p class="note">About 3 GB, downloaded once from Hugging Face and kept in ~/voice-dictate/models.</p>
      <button class="btn btn-primary" onclick={download} disabled={busy}>{busy ? "Downloading…" : "Download models"}</button>
    {/if}
  </div>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
</div>

<style>
  .model {
    display: grid;
    grid-template-columns: 1fr auto 96px;
    align-items: center;
    gap: 6px 20px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .name {
    font-weight: 600;
  }
  .job {
    color: var(--muted);
    font-size: 13px;
  }
  .size {
    font-size: 13px;
    color: var(--muted);
  }
  .state {
    font: 600 11px/1 var(--mono);
    letter-spacing: 0.1em;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .ok {
    color: var(--ok);
  }
  .hot {
    color: var(--hot);
  }
  .muted {
    color: var(--muted);
  }
  .bar {
    grid-column: 1 / -1;
    height: 4px;
    border-radius: 2px;
    background: rgba(226, 232, 240, 0.08);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--hot);
    transform-origin: left;
    transition: transform 120ms linear;
  }
  .act {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    padding-top: 14px;
  }
  .note {
    color: var(--muted);
    font-size: 13px;
  }
  .ok-note {
    color: var(--ok);
    font-size: 13px;
  }
  .err {
    grid-column: 1 / -1;
    color: var(--hot);
    font-size: 13px;
  }
</style>
