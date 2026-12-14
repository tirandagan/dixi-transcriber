<script lang="ts">
  import { onMount } from "svelte";
  import { api, backendLabel, bytesLabel, type Footprint, type Memory } from "$lib/api";
  import { live } from "$lib/app.svelte";

  let version = $state("");
  let footprint = $state<Footprint | null>(null);
  let memory = $state<Memory | null>(null);

  async function measure() {
    try {
      footprint = await api.get_footprint();
    } catch {
      footprint = null;
    }
  }

  // Re-read when the cleanup model is freed or loaded, and every few seconds while this page is open.
  $effect(() => {
    void live.status?.llm;
    measure();
  });

  onMount(() => {
    api.get_settings().then((s) => (memory = s.memory)).catch(() => {});
    const timer = window.setInterval(measure, 5000);
    return () => window.clearInterval(timer);
  });

  const llmState = $derived.by(() => {
    const s = live.status?.llm;
    if (s === "Loaded") return "in memory";
    if (s === "Loading") return "loading";
    if (s === "Present") return "freed until the next press";
    return "not loaded";
  });

  onMount(async () => {
    try {
      const { getVersion } = await import("@tauri-apps/api/app");
      version = await getVersion();
    } catch {
      version = "dev";
    }
  });

  async function close(): Promise<void> {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch {
      history.length > 1 ? history.back() : window.location.assign("/");
    }
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key === "Escape") close();
  }

  async function open(url: string): Promise<void> {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    } catch {
      window.open(url, "_blank", "noopener");
    }
  }

  type Credit = { name: string; role: string; license: string; url: string };

  const MODELS: Credit[] = [
    { name: "Cohere Transcribe 2 Nano", role: "Speech to text. GGUF build by handy-computer.", license: "See model card", url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf" },
    { name: "Qwen3-4B-Instruct-2507", role: "Transcript cleanup. GGUF build by Unsloth.", license: "Apache-2.0", url: "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF" },
  ];

  const ENGINES: Credit[] = [
    { name: "transcribe.cpp", role: "Runs the speech model (transcribe-cpp crate).", license: "MIT", url: "https://github.com/handy-computer/transcribe.cpp" },
    { name: "llama.cpp and ggml", role: "Runs the cleanup model (llama-cpp-2 crate).", license: "MIT", url: "https://github.com/ggml-org/llama.cpp" },
    { name: "OpenWhispr", role: "Ideas for the cleanup prompt and tone.", license: "MIT", url: "https://github.com/OpenWhispr/openwhispr" },
  ];

  const RUST: Credit[] = [
    { name: "Tauri", role: "App shell, tray, windows; plus the autostart, opener and single-instance plugins.", license: "MIT or Apache-2.0", url: "https://github.com/tauri-apps/tauri" },
    { name: "rdev", role: "Global hotkey listener.", license: "MIT", url: "https://github.com/Narsil/rdev" },
    { name: "enigo", role: "Pastes into the focused app.", license: "MIT", url: "https://github.com/enigo-rs/enigo" },
    { name: "arboard", role: "Clipboard.", license: "MIT or Apache-2.0", url: "https://github.com/1Password/arboard" },
    { name: "cpal", role: "Microphone capture.", license: "Apache-2.0", url: "https://github.com/RustAudio/cpal" },
    { name: "rubato", role: "Resampling to 16 kHz.", license: "MIT or Apache-2.0", url: "https://github.com/HEnquist/rubato" },
    { name: "rodio", role: "Start and stop cues.", license: "MIT or Apache-2.0", url: "https://github.com/RustAudio/rodio" },
    { name: "hound", role: "WAV files.", license: "Apache-2.0", url: "https://github.com/ruuda/hound" },
    { name: "similar", role: "Diffs for learning corrections.", license: "Apache-2.0", url: "https://github.com/mitsuhiko/similar" },
    { name: "reqwest", role: "Model downloads.", license: "MIT or Apache-2.0", url: "https://github.com/seanmonstar/reqwest" },
    { name: "serde, serde_json, toml", role: "Settings and history.", license: "MIT or Apache-2.0", url: "https://github.com/serde-rs/serde" },
    { name: "regex, chrono, ulid, dirs, log, oneshot", role: "Small helpers.", license: "MIT or Apache-2.0", url: "https://crates.io" },
    { name: "objc2 (AppKit, AVFoundation), core-foundation", role: "macOS permissions and windows.", license: "MIT or Apache-2.0 or Zlib", url: "https://github.com/madsmtm/objc2" },
  ];

  const WEB: Credit[] = [
    { name: "Svelte and SvelteKit", role: "The screens.", license: "MIT", url: "https://github.com/sveltejs/svelte" },
    { name: "Vite", role: "Builds the screens.", license: "MIT", url: "https://github.com/vitejs/vite" },
    { name: "marked", role: "Renders the rules editor preview.", license: "MIT", url: "https://github.com/markedjs/marked" },
    { name: "DOMPurify", role: "Keeps that preview safe.", license: "Apache-2.0 or MPL-2.0", url: "https://github.com/cure53/DOMPurify" },
    { name: "Space Grotesk, Inter, JetBrains Mono", role: "Typefaces.", license: "SIL Open Font License", url: "https://fonts.google.com" },
  ];

  const GROUPS: [string, Credit[]][] = [
    ["Models", MODELS],
    ["Inference engines", ENGINES],
    ["Rust crates", RUST],
    ["Interface", WEB],
  ];
</script>

<svelte:head><title>About · Dixi</title></svelte:head>
<svelte:window onkeydown={onKey} />

<div class="frame">
<div class="grip" data-tauri-drag-region aria-hidden="true"></div>
<button class="close" type="button" aria-label="Close" onclick={close}>×</button>
<div class="page">
<div class="inner">
  <section class="hero">
    <p class="kicker">Push-to-talk dictation, all on this machine</p>
    <h1>Dixi <span class="ver">{version}</span></h1>
    <p class="lede">
      Made by <button class="link" onclick={() => open("https://github.com/tirandagan")}>Tiran Dagan</button>.
      Open source under the MIT license; the code, the issues and the releases live at
      <button class="link" onclick={() => open("https://github.com/tirandagan/dixi-transcriber")}>github.com/tirandagan/dixi-transcriber</button>.
    </p>
    <p class="why">Nothing you say leaves your computer. Both models run locally, and there is no account, no server and no telemetry.</p>
  </section>

  <section class="panel" aria-labelledby="mem-h">
    <h2 id="mem-h">On this machine</h2>
    <dl class="mem" aria-live="polite">
      <div><dt class="label">Memory in use</dt><dd class="num">{footprint?.bytes != null ? bytesLabel(footprint.bytes) : "—"}{footprint?.ram != null ? ` of ${Math.round(footprint.ram / 2 ** 30)} GB` : ""}</dd></div>
      <div><dt class="label">Mode</dt><dd>{memory === "Light" ? "Light" : memory === "Ready" ? "Keep ready" : "—"}</dd></div>
      <div><dt class="label">Cleanup model</dt><dd>{llmState}</dd></div>
      <div><dt class="label">Backend</dt><dd>{backendLabel(live.status?.backend)}</dd></div>
    </dl>
    {#if live.status?.backend?.detail}
      <p class="why">On the processor: {live.status.backend.detail}.</p>
    {/if}
    <p class="why">The same figure as Activity Monitor's Memory column. The 2.5 GB of model weights are read from disk on demand and not counted in it. Change the mode in Settings.</p>
  </section>

  {#each GROUPS as [title, items]}
    <section class="panel" aria-labelledby={"g-" + title}>
      <h2 id={"g-" + title}>{title}</h2>
      <ul class="credits">
        {#each items as c}
          <li>
            <button class="link name" onclick={() => open(c.url)}>{c.name}</button>
            <span class="role">{c.role}</span>
            <span class="lic">{c.license}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/each}

  <p class="foot">Thank you to everyone who maintains these projects. If Dixi helps you, a star on GitHub helps others find it.</p>
</div>
</div>
<div class="bar" data-tauri-drag-region>
  <button class="btn btn-primary" type="button" onclick={close}>Close</button>
</div>
</div>

<style>
  :global(html), :global(body) {
    background: transparent;
    height: 100%;
    margin: 0;
    overflow: hidden;
  }
  /* The window is transparent and borderless: this frame is the dialog, with its own corners
     and a two-layer shadow (a soft drop below, a hairline highlight on the edge). */
  .frame {
    position: fixed;
    inset: 32px;
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    background: var(--board);
    border-radius: 18px;
    /* The window ends 32px outside the frame on every side; the shadow stays within that. */
    box-shadow:
      0 8px 18px -4px rgba(0, 0, 0, 0.65),
      0 2px 6px rgba(0, 0, 0, 0.4),
      inset 0 0 0 1px rgba(226, 232, 240, 0.1);
    overflow: hidden;
  }
  .page {
    min-height: 0;
    overflow-y: auto;
    padding: 56px var(--gutter) 24px;
  }
  /* The top strip moves the window; the X and the bottom bar close it. */
  .grip {
    position: absolute;
    inset: 0 0 auto 0;
    height: 48px;
    z-index: 2;
  }
  .close {
    position: absolute;
    top: 14px;
    right: 16px;
    z-index: 3;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    border: 1px solid var(--line-strong);
    background: var(--panel);
    color: var(--text);
    font: 400 30px/1 var(--display);
    cursor: pointer;
  }
  .close:hover {
    color: var(--hot);
    border-color: var(--hot);
  }
  .close:focus-visible {
    outline: 2px solid var(--ok);
    outline-offset: 2px;
  }
  .bar {
    display: flex;
    justify-content: flex-end;
    padding: 12px var(--gutter);
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  .hero {
    padding: 8px 0 4px;
  }
  .kicker {
    font: 500 11px/1 var(--mono);
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--hot);
  }
  h1 {
    margin-top: 10px;
    font: 700 34px/1.1 var(--display);
    letter-spacing: -0.03em;
  }
  .ver {
    margin-left: 10px;
    font: 500 13px/1 var(--mono);
    color: var(--muted);
    vertical-align: middle;
  }
  .lede {
    margin-top: 12px;
    max-width: 62ch;
    font-size: 15px;
    line-height: 1.55;
  }
  .why {
    margin-top: 8px;
    color: var(--muted);
    font-size: 13px;
    max-width: 62ch;
  }
  .panel {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    padding: 18px 24px;
  }
  h2 {
    font: 600 16px/1.3 var(--sans);
  }
  .mem {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 16px;
    margin-top: 12px;
  }
  .mem dt {
    margin-bottom: 4px;
  }
  .mem dd {
    font-size: 15px;
  }
  .credits {
    list-style: none;
    margin-top: 10px;
  }
  .credits li {
    display: grid;
    grid-template-columns: minmax(170px, 1fr) 2fr auto;
    gap: 16px;
    align-items: baseline;
    padding: 9px 0;
    border-bottom: 1px dashed var(--line-strong);
    font-size: 13px;
  }
  .credits li:last-child {
    border-bottom: 0;
  }
  .role {
    color: var(--muted);
  }
  .lic {
    font: 500 11px/1.4 var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    font: inherit;
    color: var(--text);
    text-decoration: underline;
    text-decoration-color: var(--line-strong);
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .link:hover {
    color: var(--hot);
    text-decoration-color: var(--hot);
  }
  .name {
    font-weight: 600;
    text-align: left;
  }
  .foot {
    color: var(--muted);
    font-size: 13px;
  }
</style>
