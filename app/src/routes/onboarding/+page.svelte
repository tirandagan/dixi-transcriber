<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { api, inTauri, hotkeyLabel, sharedWithApps, SHARED_NOTE, modelReady, type Permissions, type Settings, type HistoryEntry, type Reason } from "$lib/api";
  import { nextStep } from "$lib/pill";
  import { live } from "$lib/app.svelte";
  import { secs } from "$lib/board";
  import Models from "$lib/components/Models.svelte";
  import Perms from "$lib/components/Perms.svelte";

  let step = $state(Math.max(0, Math.min(3, Number(new URLSearchParams(location.search).get("step") ?? 1) - 1)));
  let perms = $state<Permissions | null>(null);
  let s = $state<Settings | null>(null);
  let capturing = $state(false);
  let dictState = $state("Idle");
  // The last dictation's outcome when it was not a plain paste: a reason, or an error's message.
  let reason = $state<Reason | null>(null);
  let failure = $state("");
  let tried = $state<HistoryEntry | null>(null);
  let finishing = $state(false);

  const permsNow = $derived(perms ?? live.status?.permissions ?? null);
  const permsOk = $derived(
    !!permsNow && (["accessibility", "microphone"] as const).every((k) => ["Granted", "NotNeeded"].includes(permsNow[k])),
  );
  const modelsOk = $derived(!!live.status && modelReady(live.status.asr) && modelReady(live.status.llm));
  const key = $derived(s ? hotkeyLabel(s.hotkey) : "fn");
  const shared = $derived(!!s && sharedWithApps(s.hotkey));
  const verb = $derived(s?.mode === "Toggle" ? "Tap" : "Hold");

  const steps = $derived([
    { title: "Permissions", done: permsOk },
    { title: "Models", done: modelsOk },
    { title: "Hotkey", done: step > 2 || !!tried },
    { title: "Try it", done: !!tried },
  ]);

  onMount(() => {
    api.get_settings().then((v) => (s = v));
    const subs = [
      api.onDictationState((e) => {
        dictState = e.state;
        if (e.state === "Recording") {
          reason = null;
          failure = "";
        }
        // Reasons stay up here (the pill's go after 1.5 s) until the next try.
        if (e.reason) reason = e.reason;
        if (e.state === "Error" && !e.reason) failure = e.detail ?? "Something went wrong";
      }),
      api.onHistoryAdded((e) => {
        if (e.mode !== "learn") tried = e;
      }),
    ];
    return () => subs.forEach((p) => p.then((un) => un()));
  });

  async function changeKey() {
    if (!s) return;
    capturing = true;
    try {
      s.hotkey = await api.capture_hotkey();
      s = await api.set_settings($state.snapshot(s));
    } catch {
      // Timed out with no key: keep the current one.
    } finally {
      capturing = false;
    }
  }

  async function finish() {
    if (!s) return;
    finishing = true;
    try {
      s = await api.set_settings({ ...$state.snapshot(s), onboarded: true });
      goto("/");
    } catch {
      // Not saved: stay here with the button back, so setup is not marked done by mistake.
      finishing = false;
    }
  }

  function simulate() {
    (window as unknown as { __mock: { dictate: () => void } }).__mock.dictate();
  }

  const live_line = $derived(
    dictState === "Recording"
      ? "Listening…"
      : dictState === "Transcribing"
        ? "Transcribing…"
        : reason
          ? reason.text
          : failure
            ? failure
            : dictState === "Pasted" || tried
              ? "Pasted"
              : dictState === "Paused"
                ? "Paused"
                : `Waiting for ${key}`,
  );
  const busy = $derived(dictState === "Recording" || dictState === "Transcribing");
  const next = $derived(reason && !busy ? nextStep(reason, key, s?.mode === "Toggle") : null);
  const tone = $derived(
    dictState === "Recording" ? "rec" : dictState === "Transcribing" ? "hot" : reason ? reason.tone : failure ? "hot" : tried ? "" : "off",
  );
</script>

<div class="wrap">
  <aside class="rail">
    <p class="brand">dixi</p>
    <p class="intro">Four steps, about five minutes, most of it the download.</p>
    <ol class="steps">
      {#each steps as st, i}
        <li>
          <button class:on={i === step} aria-current={i === step ? "step" : undefined} onclick={() => (step = i)}>
            <span class="n num">{i + 1}</span>
            <span class="t">{st.title}</span>
            <span class="s" class:ok={st.done}>{st.done ? "DONE" : i === step ? "NOW" : ""}</span>
          </button>
        </li>
      {/each}
    </ol>
    <p class="local label"><span class="dot" aria-hidden="true"></span>Runs on this computer. Nothing is uploaded.</p>
  </aside>

  <main class="stage">
    {#if step === 0}
      <header>
        <h1 class="display">Let it hear you and type for you.</h1>
        <p class="lead">Your computer asks before an app may use the microphone or type into other apps. Open each setting, switch Dixi on, and come back: this page notices by itself.</p>
      </header>
      <section class="proof" aria-label="Permission status, checked every 2 seconds">
        <Perms bind:perms poll />
        <p class="foot label">{permsOk ? "All set" : "Checking every 2 seconds"}</p>
      </section>
    {:else if step === 1}
      <header>
        <h1 class="display">Two models, downloaded once.</h1>
        <p class="lead">One turns speech into text, the other tidies it into a clean message. Both run on this computer, so dictation works offline and stays private.</p>
      </header>
      <section class="proof" aria-label="Model downloads">
        <Models />
      </section>
    {:else if step === 2}
      <header>
        <h1 class="display">{verb === "Tap" ? `Tap ${key}, speak, tap again.` : `Hold ${key}, speak, release.`}</h1>
        <p class="lead">This is the key you {verb === "Tap" ? "tap to start and stop" : "hold while talking"}. The default suits most keyboards; pick another if {key} already does something for you.</p>
      </header>
      <section class="proof gate" aria-label="Hotkey">
        <p class="display code" class:long={!capturing && key.length > 5} aria-live="polite">{capturing ? "…" : key}</p>
        <div>
          <p class="hint">{capturing ? "Press a key or key combination." : `${verb} ${key} anywhere to dictate. Escape cancels.`}</p>
          {#if shared && !capturing}
            <p class="hint note">{SHARED_NOTE}{s?.mode === "Hold" ? " Tap to toggle (Settings) suits a chord better than holding it." : ""}</p>
          {/if}
          <button class="btn btn-quiet" onclick={changeKey} disabled={capturing}>{capturing ? "Listening for a key…" : "Change…"}</button>
        </div>
      </section>
    {:else}
      <header>
        <h1 class="display">Try it now.</h1>
        <p class="lead">Click into any text box, {verb.toLowerCase()} <kbd>{key}</kbd>, say a sentence, and release. What you said appears here and is pasted where your cursor is.</p>
      </header>
      <section class="proof try" aria-live="polite">
        <p class="state">
          <span class="dot {tone}" aria-hidden="true"></span>
          <span class="label">{live_line}</span>
        </p>
        {#if next}
          <div class="next" class:hot={reason?.tone === "hot"}>
            <p>{next.text}</p>
            {#if next.fix === "permissions"}
              <button class="btn btn-quiet" onclick={() => (step = 0)}>Go to permissions</button>
            {/if}
          </div>
        {:else if failure && !busy}
          <div class="next hot"><p>{verb} {key} to try again. If it keeps failing, quit Dixi from the menu bar and open it again.</p></div>
        {/if}
        {#if tried}
          <dl>
            <div><dt class="label">Heard</dt><dd class="muted">{tried.raw}</dd></div>
            <div><dt class="label">Pasted</dt><dd>{tried.text}</dd></div>
            <div><dt class="label">Took</dt><dd class="num muted">{secs(tried.asr_ms + tried.clean_ms)}</dd></div>
          </dl>
        {:else if !inTauri}
          <button class="btn btn-quiet" onclick={simulate}>Simulate a dictation (browser preview)</button>
        {/if}
      </section>
    {/if}

    <nav class="nav" aria-label="Setup steps">
      {#if step > 0}<button class="btn btn-quiet" onclick={() => step--}>Back</button>{/if}
      <span class="spacer"></span>
      {#if step < 3}
        <button class="btn {steps[step].done || step === 2 ? 'btn-primary' : 'btn-quiet'}" onclick={() => step++}>
          {steps[step].done || step === 2 ? "Continue" : "Skip for now"}
        </button>
      {:else}
        <button class="btn btn-primary" onclick={finish} disabled={finishing}>Done, open the Board</button>
      {/if}
    </nav>
  </main>
</div>

<style>
  .wrap {
    height: 100vh;
    display: grid;
    grid-template-columns: 340px 1fr;
  }
  .rail {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 32px 28px;
    background: var(--panel);
    border-right: 1px solid var(--line);
  }
  .brand {
    font: 700 19px/1 var(--display);
    letter-spacing: -0.02em;
  }
  .intro {
    color: var(--muted);
    font-size: 13px;
    margin-bottom: 20px;
  }
  .steps {
    list-style: none;
    padding: 0;
    border-top: 1px solid var(--line);
  }
  .steps li {
    border-bottom: 1px solid var(--line);
  }
  .steps button {
    width: 100%;
    height: 52px;
    display: grid;
    grid-template-columns: 32px 1fr auto;
    align-items: center;
    padding: 0 10px;
    text-align: left;
    color: var(--muted);
    transition: background-color var(--move) var(--ease), color var(--move) var(--ease);
  }
  .steps button:hover {
    color: var(--text);
  }
  .steps button.on {
    color: var(--text);
    background: var(--hot-wash);
  }
  .n {
    font-size: 13px;
  }
  .on .n {
    color: var(--hot);
  }
  .t {
    font-weight: 600;
  }
  .s {
    font: 600 11px/1 var(--mono);
    letter-spacing: 0.1em;
    color: var(--hot);
  }
  .s.ok {
    color: var(--ok);
  }
  .local {
    margin-top: auto;
    display: flex;
    gap: 10px;
    align-items: center;
    color: var(--ok);
    font-size: 10px;
    line-height: 1.4;
  }

  .stage {
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 32px;
    padding: 64px 72px 32px;
    max-width: 920px;
  }
  h1 {
    font-size: 44px;
    line-height: 1.05;
    text-wrap: balance;
  }
  .lead {
    margin-top: 16px;
    max-width: 62ch;
    color: var(--muted);
    font-size: 16px;
    line-height: 1.6;
  }
  .proof {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    padding: 8px 24px 20px;
  }
  .proof .foot {
    margin-top: 14px;
    font-size: 10px;
  }
  .gate {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    gap: 36px;
    padding: 28px 32px;
  }
  .code {
    font-size: 120px;
    line-height: 0.9;
    letter-spacing: -0.03em;
    text-transform: uppercase;
    padding-right: 36px;
    border-right: 1px dashed var(--line-strong);
    min-width: 180px;
  }
  .code.long {
    font-size: 64px;
    line-height: 1;
  }
  .note {
    color: var(--hot);
    font-size: 13px;
  }
  .hint {
    color: var(--muted);
    margin-bottom: 14px;
  }
  kbd {
    font: 500 13px/1 var(--mono);
    padding: 3px 7px;
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    color: var(--text);
  }
  .try {
    padding: 20px 24px;
  }
  .try .state {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
  }
  .try .state .label {
    color: var(--text);
  }
  .next {
    display: grid;
    justify-items: start;
    gap: 12px;
    margin-bottom: 14px;
    padding: 12px 14px;
    border-radius: var(--radius-s);
    background: rgba(226, 232, 240, 0.04);
    color: var(--muted);
  }
  .next.hot {
    background: var(--hot-wash-2);
    color: var(--text);
  }
  .try dl div {
    padding: 12px 0;
    border-top: 1px dashed var(--line-strong);
  }
  .try dt {
    margin-bottom: 6px;
  }
  .muted {
    color: var(--muted);
  }
  .dot.rec {
    animation: pulse 1s ease-in-out infinite alternate;
  }
  @keyframes pulse {
    to {
      opacity: 0.35;
    }
  }
  .nav {
    display: flex;
    gap: 12px;
  }
  .spacer {
    flex: 1;
  }
</style>
