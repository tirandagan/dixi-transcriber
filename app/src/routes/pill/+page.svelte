<script lang="ts">
  import { onMount } from "svelte";
  import { api, hotkeyLabel, editsLabel, type PillNote, type Status } from "$lib/api";

  let phase = $state("Idle");
  let text = $state("");
  // "Loading models… your words are saved", "Transcribing… 1 more waiting", "Listening · 1 in progress".
  let detail = $state("");
  let level = $state(0);
  let status = $state<Status | null>(null);
  // Edits in the dictation just pasted (its history line arrives just before "Pasted").
  let edits = $state(0);
  let note = $state<PillNote | null>(null);
  let noteTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    document.documentElement.classList.add("pill");
    const subs = [
      api.onDictationState((e) => {
        phase = e.state;
        detail = e.state === "Recording" || e.state === "Transcribing" ? (e.detail ?? "") : "";
        if (e.state === "Recording") note = null;
        if (e.state === "Pasted") text = e.text ?? "";
        if (e.state !== "Recording") level = 0;
      }),
      api.onAudioLevel((rms) => (level = rms)),
      api.onHistoryAdded((e) => {
        if (e.mode !== "learn") edits = e.changes.length;
      }),
      api.onPillNote((n) => {
        note = n;
        clearTimeout(noteTimer);
        noteTimer = setTimeout(() => (note = null), 1600);
      }),
      api.onStatusChanged((v) => (status = v)),
    ];
    api.get_status().then((v) => (status = v));
    return () => subs.forEach((p) => p.then((un) => un()));
  });

  const noting = $derived(note !== null && phase !== "Recording" && phase !== "Transcribing");
  const tone = $derived(
    phase === "Recording" ? "rec" : phase === "Transcribing" ? "hot" : phase === "Pasted" || noting ? "ok" : "off",
  );
  const key = $derived(status ? hotkeyLabel(status.hotkey).toUpperCase() : "FN");
  const hint = $derived(status?.mode === "Toggle" ? `TAP ${key} TO STOP` : `RELEASE ${key}`);
  const line = $derived(
    noting ? note!.text : detail ? detail : phase === "Recording" ? "Listening…" : phase === "Transcribing" ? "Transcribing…" : phase === "Pasted" ? text || "Pasted" : phase === "Paused" ? "Paused" : "Ready",
  );
</script>

<div class="pill {tone}" role="status" aria-live="polite">
  <span class="dot {tone}" aria-hidden="true"></span>
  <span class="body">
    <span class="line">{line}</span>
    {#if phase === "Recording"}
      <span class="meter" aria-hidden="true"><span style="transform: scaleX({Math.min(1, level * 1.4)})"></span></span>
    {/if}
  </span>
  {#if phase === "Recording"}
    <span class="tag hint">{hint}</span>
  {:else if noting}
    {#if note?.tag}<span class="tag">{note.tag}</span>{/if}
  {:else if phase === "Pasted"}
    <span class="tag">PASTED{edits ? ` · ${editsLabel(edits).toUpperCase()}` : ""}</span>
  {/if}
</div>

<style>
  :global(html.pill),
  :global(html.pill body) {
    background: transparent;
    overflow: hidden;
  }
  .pill {
    width: 280px;
    height: 44px;
    display: grid;
    grid-template-columns: 8px minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px;
    padding: 0 16px;
    background: var(--panel);
    border: 1px solid var(--line-strong);
    border-radius: 12px;
    user-select: none;
    -webkit-user-select: none;
    cursor: default;
  }
  .pill.rec {
    border-color: rgba(248, 113, 113, 0.45);
  }
  .pill.ok {
    border-color: rgba(45, 212, 191, 0.45);
  }
  .dot.rec {
    animation: pulse 0.9s ease-in-out infinite alternate;
  }
  @keyframes pulse {
    from {
      box-shadow: 0 0 0 0 rgba(248, 113, 113, 0.6);
    }
    to {
      box-shadow: 0 0 0 5px rgba(248, 113, 113, 0);
      opacity: 0.6;
    }
  }
  .body {
    min-width: 0;
    display: grid;
    gap: 5px;
  }
  .line {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: 13px;
    font-weight: 500;
  }
  .meter {
    width: 100%;
    height: 2px;
    border-radius: 2px;
    background: rgba(226, 232, 240, 0.1);
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    background: var(--rec);
    transform-origin: left;
    transition: transform 50ms linear;
  }
  .tag {
    font: 600 10px/1 var(--mono);
    letter-spacing: 0.12em;
    color: var(--ok);
  }
  .tag.hint {
    color: var(--muted);
  }
</style>
