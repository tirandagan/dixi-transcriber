<script lang="ts">
  import { onMount } from "svelte";
  import { api, backendLabel, hotkeyLabel, sharedWithApps, SHARED_NOTE, LANGUAGES, type Settings, type Outcome } from "$lib/api";
  import { live } from "$lib/app.svelte";
  import { secs } from "$lib/board";
  import Switch from "$lib/components/Switch.svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import Models from "$lib/components/Models.svelte";
  import Perms from "$lib/components/Perms.svelte";

  let s = $state<Settings | null>(null);
  let capturing = $state(false);
  let saved = $state("");
  let testing = $state(false);
  let outcome = $state<Outcome | null>(null);
  let testError = $state("");

  // Saves in flight: a status change meanwhile is (or races) our own, so it is not re-read then.
  let saving = 0;

  onMount(() => {
    api.get_settings().then((v) => (s = v));
    // The tray's Settings flyout changes the mode, cleanup and quiet audio too. Re-read on every
    // status change so this page shows them, and so the next save here does not put them back.
    const un = api.onStatusChanged(() => {
      if (saving === 0 && !capturing) api.get_settings().then((v) => saving === 0 && (s = v));
    });
    return () => un.then((f) => f());
  });

  async function save(what: string) {
    if (!s) return;
    saving++;
    try {
      s = await api.set_settings($state.snapshot(s));
      saved = `${what} saved`;
    } catch (e) {
      saved = `Could not save ${what.toLowerCase()}: ${e}`;
    } finally {
      saving--;
    }
    setTimeout(() => saved.startsWith(what) && (saved = ""), 2400);
  }

  async function changeKey() {
    if (!s) return;
    capturing = true;
    try {
      s.hotkey = await api.capture_hotkey();
      await save("Hotkey");
    } catch (e) {
      saved = `Hotkey unchanged: ${e}`;
    } finally {
      capturing = false;
    }
  }

  const TEST_MS = 4000;
  let testPct = $state(0);
  let testLeft = $state(0);
  let testPhase = $state<"idle" | "recording" | "transcribing">("idle");

  async function test() {
    testing = true;
    outcome = null;
    testError = "";
    testPhase = "recording";
    testPct = 0;
    testLeft = TEST_MS / 1000;
    const began = performance.now();
    const tick = window.setInterval(() => {
      const gone = Math.min(performance.now() - began, TEST_MS);
      testPct = (gone / TEST_MS) * 100;
      testLeft = Math.max(0, (TEST_MS - gone) / 1000);
      if (gone >= TEST_MS) {
        testPhase = "transcribing";
        window.clearInterval(tick);
      }
    }, 50);
    try {
      outcome = await api.test_recording();
    } catch (e) {
      testError = `The test failed: ${e}. Check the microphone permission below.`;
    } finally {
      window.clearInterval(tick);
      testing = false;
      testPhase = "idle";
    }
  }

  // paste.rs sends CmdEnter as Ctrl+Enter off macOS, OptionEnter as Alt+Enter.
  const mac = typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent);
  const BREAKS: [Settings["paragraph_key"], string][] = mac
    ? [["CmdEnter", "⌘ Return"], ["ShiftEnter", "⇧ Return"], ["OptionEnter", "⌥ Return"], ["CtrlJ", "Control J"], ["Plain", "Paste as is"]]
    : [["CmdEnter", "Ctrl+Enter"], ["ShiftEnter", "Shift+Enter"], ["OptionEnter", "Alt+Enter"], ["CtrlJ", "Ctrl+J"], ["Plain", "Paste as is"]];

  const label = $derived(s ? hotkeyLabel(s.hotkey) : "");
  const shared = $derived(!!s && sharedWithApps(s.hotkey));
</script>

<div class="page">
  {#if s}
    <div class="grid">
      <div class="col">
        <section class="panel gate" aria-labelledby="hk-h">
          <div class="code" aria-live="polite">
            {#if capturing}
              <p class="press">Press a key or key combination</p>
            {:else}
              <p class="display big" class:long={label.length > 5}>{label}</p>
            {/if}
          </div>
          <div class="gate-side">
            <h2 id="hk-h">Hotkey</h2>
            <p class="what">
              {s.mode === "Hold" ? `Hold ${label}, speak, release.` : `Tap ${label} to start, tap again to stop.`} Escape cancels.
            </p>
            <div class="gate-acts">
              <button class="btn btn-quiet" onclick={changeKey} disabled={capturing}>{capturing ? "Listening for a key…" : "Change…"}</button>
              <Segmented label="Mode" bind:value={s.mode} options={[["Hold", "Hold to talk"], ["Toggle", "Tap to toggle"]]} onchange={() => save("Mode")} />
            </div>
            {#if shared && !capturing}
              <p class="note">{SHARED_NOTE}{s.mode === "Hold" ? " Tap to toggle suits a chord better than holding it." : ""}</p>
            {/if}
          </div>
        </section>

        <section class="panel" aria-labelledby="dict-h">
          <h2 id="dict-h">Dictation</h2>
          <div class="rows">
            <div class="row">
              <div><p class="name">Clean up with AI</p><p class="why">Punctuation, lists, self-corrections and your spellings. Off pastes exactly what was heard.</p></div>
              <Switch label="Clean up with AI" bind:checked={s.cleanup} onchange={() => save("Cleanup")} />
            </div>
            <div class="row">
              <div><p class="name">Transcript style</p><p class="why">Clean drops fillers like “um”; Verbatim keeps every word.</p></div>
              <Segmented label="Transcript style" bind:value={s.transcript_style} options={[["Clean", "Clean"], ["Verbatim", "Verbatim"]]} onchange={() => save("Style")} />
            </div>
            <div class="row">
              <div><p class="name">Paragraph breaks</p><p class="why">A paste keeps its blank lines in Claude Code and most editors, so "Paste as is" is right there. Pick a key chord only for an app that drops them; ⌘ Return sends the message in a terminal.</p></div>
              <select class="field" bind:value={s.paragraph_key} onchange={() => save("Paragraph breaks")} aria-label="Paragraph breaks">
                <option value="Plain">Paste as is</option>
                <option value="ShiftEnter">⇧ Return</option>
                <option value="OptionEnter">⌥ Return</option>
                <option value="CtrlJ">Control J</option>
                <option value="CmdEnter">⌘ Return</option>
              </select>
            </div>
            <div class="row">
              <div><p class="name">Language</p><p class="why">The language you speak. Auto-detect works, a fixed choice is a little more accurate.</p></div>
              <select class="field" bind:value={s.language} onchange={() => save("Language")} aria-label="Language">
                {#each LANGUAGES as [code, name]}<option value={code}>{name}</option>{/each}
              </select>
            </div>
            <div class="row">
              <div><p class="name">After transcribing</p><p class="why">Either way the text stays on the clipboard.</p></div>
              <Segmented
                label="After transcribing"
                value={s.paste ? "paste" : "clip"}
                options={[["paste", "Paste it"], ["clip", "Clipboard only"]]}
                onchange={(v) => { s!.paste = v === "paste"; save("Output"); }}
              />
            </div>
            <div class="row">
              <div><p class="name">Dictate in pieces</p><p class="why">A dictation started soon after the last one carries it on: it is pasted with the right space or line break, and the cleanup keeps its "and" or "or" and its list numbers.</p></div>
              <Segmented
                label="Dictate in pieces"
                value={String(s.join_seconds)}
                options={[["0", "Off"], ["10", "10 s"], ["20", "20 s"], ["60", "1 min"]]}
                onchange={(v) => { s!.join_seconds = Number(v); save("Joining"); }}
              />
            </div>
            <div class="row">
              <div><p class="name">Sound cues</p><p class="why">A short tone when recording starts and stops.</p></div>
              <Switch label="Sound cues" bind:checked={s.cues} onchange={() => save("Cues")} />
            </div>
            <div class="row">
              <div><p class="name">Quiet other audio while dictating</p><p class="why">Mutes the speakers and pauses Music or Spotify while you talk, then puts both back. Turn it off to transcribe what is playing, such as a video or a conference call.</p></div>
              <Switch label="Quiet other audio" bind:checked={s.quiet_others} onchange={() => save("Quiet other audio")} />
            </div>
            <div class="row">
              <div><p class="name">Floating pill</p><p class="why">A small strip at the bottom of the screen while it listens and transcribes.</p></div>
              <Switch label="Floating pill" bind:checked={s.pill} onchange={() => save("Pill")} />
            </div>
            <div class="row">
              <div><p class="name">Memory</p><p class="why">Keep ready holds the 2.5 GB cleanup model in memory so every dictation is cleaned at once; Light frees it after 10 idle minutes and reloads it while you speak, so the first dictation after a break may paste uncleaned.</p></div>
              <Segmented label="Memory" bind:value={s.memory} options={[["Ready", "Keep ready"], ["Light", "Light"]]} onchange={() => save("Memory")} />
            </div>
            {#if live.status?.gpu_build}
              <div class="row">
                <div><p class="name">Use the graphics card</p><p class="why">Runs both models on the GPU ({backendLabel(live.status.backend)}). Off keeps them on the processor, slower but steady, for a card that misbehaves or whose memory you need; switching reloads the models.</p></div>
                <Segmented label="Graphics card" bind:value={s.gpu} options={[["Auto", "Use GPU"], ["Off", "Off"]]} onchange={() => save("Graphics card")} />
              </div>
            {/if}
            <div class="row">
              <div><p class="name">Start at login</p><p class="why">Lives in the menu bar, ready when you are.</p></div>
              <Switch label="Start at login" bind:checked={s.autostart} onchange={() => save("Start at login")} />
            </div>
          </div>
        </section>
      </div>

      <div class="col">
        <section class="panel" aria-labelledby="mic-h">
          <div class="head-row">
            <h2 id="mic-h">Test the microphone</h2>
            <button class="btn btn-quiet" onclick={test} disabled={testing}>{testing ? "Recording 4 s… speak now" : "Test microphone"}</button>
          </div>
          <p class="why">Records four seconds, transcribes and cleans them, and shows the result here. Nothing is pasted.</p>
          {#if testPhase !== "idle"}
            <div class="progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(testPct)} aria-label="Microphone test">
              <div class="track"><div class="fill" class:busy={testPhase === "transcribing"} style:width="{testPct}%"></div></div>
              <p class="num">{testPhase === "recording" ? `Speak now · ${testLeft.toFixed(1)} s left` : "Transcribing…"}</p>
            </div>
          {/if}
          {#if outcome}
            <dl class="outcome" aria-live="polite">
              <div><dt class="label">Heard</dt><dd class="muted">{outcome.raw || "(silence)"}</dd></div>
              <div><dt class="label">Would paste</dt><dd>{outcome.text || "(nothing)"}</dd></div>
              <div class="t"><dt class="label">Took</dt><dd class="num">{secs(outcome.asr_ms)} hear · {secs(outcome.clean_ms)} clean{outcome.fallback ? ` · fell back: ${outcome.fallback}` : ""}</dd></div>
            </dl>
          {/if}
          {#if testError}<p class="err" role="alert">{testError}</p>{/if}
        </section>

        <section class="panel" aria-labelledby="models-h">
          <h2 id="models-h">Models</h2>
          <Models />
        </section>

        <section class="panel" aria-labelledby="perm-h">
          <h2 id="perm-h">Permissions</h2>
          <Perms />
        </section>

        <p class="version label">Dixi <span class="num">{live.status?.version ?? ""}</span> · MIT · Tiran Dagan</p>
      </div>
    </div>
  {/if}
  <p class="saved label" role="status" aria-live="polite">{saved}</p>
</div>

<style>
  .page {
    height: 100%;
    overflow-y: auto;
    padding: 24px var(--gutter) 32px;
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 7fr) minmax(0, 6fr);
    gap: 24px;
    align-items: start;
    max-width: 1440px;
  }
  .col {
    display: grid;
    gap: 24px;
  }
  .panel {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    padding: 20px 24px;
  }
  h2 {
    font: 600 16px/1.3 var(--sans);
  }
  .gate {
    display: grid;
    grid-template-columns: minmax(180px, auto) 1fr;
    gap: 28px;
    align-items: center;
    padding: 24px 28px;
  }
  .code {
    min-height: 120px;
    display: grid;
    align-items: center;
    padding-right: 28px;
    border-right: 1px dashed var(--line-strong);
  }
  .big {
    font-size: 104px;
    line-height: 0.9;
    letter-spacing: -0.03em;
    text-transform: uppercase;
  }
  .big.long {
    font-size: 56px;
    line-height: 1;
  }
  .note {
    margin-top: 14px;
    font-size: 13px;
    color: var(--hot);
  }
  .press {
    font: 600 22px/1.2 var(--display);
    color: var(--hot);
    animation: blink 1.2s var(--ease) infinite alternate;
  }
  @keyframes blink {
    to {
      opacity: 0.45;
    }
  }
  .what {
    margin-top: 6px;
    color: var(--muted);
  }
  .gate-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    margin-top: 18px;
  }
  .rows {
    margin-top: 6px;
  }
  .row {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: center;
    gap: 24px;
    min-height: 64px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line);
  }
  .row:last-child {
    border-bottom: 0;
  }
  .name {
    font-weight: 600;
  }
  .why {
    color: var(--muted);
    font-size: 13px;
    max-width: 60ch;
  }
  .panel > .why {
    margin-top: 6px;
  }
  select.field {
    min-width: 180px;
    appearance: none;
    padding-right: 32px;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 12 12'%3E%3Cpath d='M3 4.5l3 3 3-3' fill='none' stroke='%238B96AE' stroke-width='1.5' stroke-linecap='round'/%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 12px center;
  }
  .head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }
  .progress {
    margin-top: 14px;
    display: grid;
    gap: 8px;
  }
  .track {
    height: 6px;
    border-radius: 3px;
    background: var(--panel-2);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--rec);
    border-radius: 3px;
    transition: width 60ms linear;
  }
  .fill.busy {
    background: var(--hot);
    animation: pulse 1s ease-in-out infinite;
  }
  @keyframes pulse {
    50% { opacity: 0.45; }
  }
  .progress .num {
    font-size: 12px;
    color: var(--muted);
  }
  .outcome {
    margin-top: 16px;
    border-top: 1px dashed var(--line-strong);
  }
  .outcome div {
    padding: 12px 0;
    border-bottom: 1px dashed var(--line-strong);
  }
  .outcome div:last-child {
    border-bottom: 0;
    padding-bottom: 0;
  }
  .outcome dt {
    margin-bottom: 6px;
  }
  .outcome .muted {
    color: var(--muted);
  }
  .outcome .t dd {
    font-size: 13px;
    color: var(--muted);
  }
  .err {
    margin-top: 10px;
    color: var(--hot);
    font-size: 13px;
  }
  .version {
    font-size: 10px;
    padding: 0 4px;
  }
  .saved {
    position: fixed;
    right: var(--gutter);
    bottom: 16px;
    color: var(--ok);
  }
</style>
