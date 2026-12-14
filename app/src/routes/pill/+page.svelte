<script lang="ts">
  import { onMount } from "svelte";
  import { api, hotkeyLabel, type PillNote, type Reason, type Status } from "$lib/api";
  import { pillView, meter, bars, QUIET, BARS } from "$lib/pill";

  let phase = $state("Idle");
  let text = $state("");
  // "Loading models… your words are saved", "Transcribing… 1 more waiting", "Listening · 1 in progress",
  // or an error's message.
  let detail = $state("");
  let reason = $state<Reason | null>(null);
  // Recent levels on a speech scale (0..1), newest last, 50 ms apart.
  let levels = $state<number[]>([]);
  let status = $state<Status | null>(null);
  // Edits in the dictation just pasted (its history line arrives just before "Pasted").
  let edits = $state(0);
  let note = $state<PillNote | null>(null);
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  // The running time while recording, counted here from when "Recording" arrived.
  let since = 0;
  let seconds = $state(0);
  let clockTimer: ReturnType<typeof setInterval> | undefined;

  onMount(() => {
    document.documentElement.classList.add("pill");
    const subs = [
      api.onDictationState((e) => {
        if (e.state === "Recording" && phase !== "Recording") {
          since = performance.now();
          seconds = 0;
          levels = [];
          clearInterval(clockTimer);
          clockTimer = setInterval(() => (seconds = (performance.now() - since) / 1000), 250);
        }
        if (e.state !== "Recording") {
          clearInterval(clockTimer);
          levels = [];
        }
        phase = e.state;
        detail = e.detail ?? "";
        reason = e.reason ?? null;
        if (e.state === "Recording") note = null;
        if (e.state === "Pasted") text = e.text ?? "";
      }),
      api.onAudioLevel((rms) => {
        if (phase === "Recording") levels = [...levels.slice(-(BARS + 2)), meter(rms)];
      }),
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
    return () => {
      clearInterval(clockTimer);
      subs.forEach((p) => p.then((un) => un()));
    };
  });

  const key = $derived(status ? hotkeyLabel(status.hotkey).toUpperCase() : "FN");
  const noting = $derived(note !== null && phase !== "Recording" && phase !== "Transcribing");
  const view = $derived(
    pillView({ phase, text, detail, reason, note: noting ? note : null, key, toggle: status?.mode === "Toggle", edits, seconds }),
  );
  const heights = $derived(bars(levels));
  // The speaker paused: the bars settle and breathe, so the pill still reads as listening.
  const quiet = $derived(levels.slice(-3).every((l) => l < QUIET));
</script>

<div class="pill {view.tone}" class:wide={view.wide} role="status" aria-live="polite">
  <span class="dot {view.tone}" aria-hidden="true"></span>
  {#if phase === "Recording"}
    <span class="bars" class:quiet aria-hidden="true">
      {#each heights as h, i}<span style="transform: scaleY({h}); animation-delay: {i * 120}ms"></span>{/each}
    </span>
  {/if}
  <span class="body">
    <span class="line">{view.line}</span>
    {#if view.sub}<span class="sub">{view.sub}</span>{/if}
  </span>
  {#if view.tag}<span class="tag {view.tone}">{view.tag}</span>{/if}
</div>

<style>
  :global(html.pill),
  :global(html.pill body) {
    background: transparent;
    overflow: hidden;
  }
  /* The window is 360 px wide and ignores the mouse; the strip sits centred in it. */
  :global(html.pill body) {
    display: flex;
    justify-content: center;
  }
  .pill {
    width: 280px;
    height: 44px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 16px;
    background: var(--panel);
    border: 1px solid var(--line-strong);
    border-radius: 12px;
    user-select: none;
    -webkit-user-select: none;
    cursor: default;
    transition: width var(--move) var(--ease), border-color 160ms var(--ease);
  }
  .pill.wide {
    width: 360px;
  }
  .pill.rec {
    border-color: rgba(248, 113, 113, 0.45);
  }
  .pill.ok {
    border-color: rgba(45, 212, 191, 0.45);
  }
  .pill.hot.wide {
    border-color: rgba(251, 146, 60, 0.45);
  }
  .dot {
    flex: none;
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
  /* The level meter: five red bars that follow the voice and, in a pause, settle low and breathe. */
  .bars {
    flex: none;
    height: 16px;
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .bars span {
    width: 3px;
    height: 16px;
    border-radius: 2px;
    background: var(--rec);
    transition: transform 80ms linear;
  }
  .bars.quiet span {
    animation: breathe 0.9s ease-in-out infinite alternate;
  }
  @keyframes breathe {
    from {
      opacity: 0.55;
    }
    to {
      opacity: 1;
      scale: 1 1.6;
    }
  }
  .body {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .line,
  .sub {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .line {
    font-size: 13px;
    line-height: 16px;
    font-weight: 500;
  }
  .sub {
    font-size: 12px;
    line-height: 15px;
    color: var(--muted);
  }
  .tag {
    flex: none;
    font: 600 10px/1 var(--mono);
    font-variant-numeric: tabular-nums;
    letter-spacing: 0.12em;
    color: var(--muted);
  }
  .tag.ok {
    color: var(--ok);
  }
  .tag.hot {
    color: var(--hot);
  }
  @media (prefers-reduced-motion: reduce) {
    .pill,
    .bars span {
      transition: none;
    }
    .dot.rec,
    .bars.quiet span {
      animation: none;
    }
  }
</style>
