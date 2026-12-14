<script lang="ts">
  import { onMount } from "svelte";
  import { api, permLabel, type Permissions, type PermState } from "$lib/api";

  let { poll = true, perms = $bindable(null) }: { poll?: boolean; perms?: Permissions | null } = $props();

  const ITEMS: { key: keyof Permissions; name: string; why: string }[] = [
    { key: "accessibility", name: "Accessibility", why: "Lets it see the hotkey and paste into the app you are typing in. If System Settings already shows Dixi on after an update, remove it with the minus button and add it again: macOS ties the grant to each build." },
    { key: "input_monitoring", name: "Input Monitoring", why: "Optional: Accessibility already covers the hotkey. Turn this on only if the key stays dead." },
    { key: "microphone", name: "Microphone", why: "Lets it hear you while the key is held. Audio never leaves this computer." },
  ];

  // The row the user just sent to System Settings; it shows "then come back" until it is granted.
  // It gives the button back when the answer was no (the microphone prompt's Don't Allow turns
  // Unknown into Denied) or after the 90 s of fast polling, so the row is never left without one.
  let waiting = $state<keyof Permissions | null>(null);
  let waitingFrom: PermState | null = null;
  let fastUntil = 0;

  async function check() {
    perms = await api.check_permissions();
    if (!waiting || !perms) return;
    const now = perms[waiting];
    if (now === "Granted" || now !== waitingFrom || Date.now() > fastUntil) waiting = null;
  }

  async function open(key: keyof Permissions) {
    waiting = key;
    waitingFrom = perms?.[key] ?? "Unknown";
    fastUntil = Date.now() + 90_000;
    await api.open_permission_settings(key);
  }

  onMount(() => {
    check();
    if (!poll) return;
    // WebKit slows timers while the window is in the background, so the state would lag behind
    // System Settings; re-check the moment the window is back, and poll fast after a click.
    const t = setInterval(() => { if (Date.now() < fastUntil || document.hasFocus()) check(); }, 500);
    const slow = setInterval(check, 2000);
    const back = () => check();
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      clearInterval(t);
      clearInterval(slow);
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  });

  const tone = (p: PermState) => (p === "Granted" || p === "NotNeeded" ? "ok" : p === "Denied" ? "hot" : "muted");
</script>

<ul class="perms">
  {#each ITEMS as it}
    {@const st = perms?.[it.key] ?? "Unknown"}
    {#if st !== "NotNeeded"}
      <li>
        <span class="dot {tone(st) === 'ok' ? '' : tone(st) === 'hot' ? 'hot' : 'off'}" aria-hidden="true"></span>
        <div>
          <p class="name">{it.name}</p>
          <p class="why">{it.why}</p>
        </div>
        <p class="state {tone(st)}">{permLabel(st).toUpperCase()}</p>
        {#if st === "Granted"}
          <span></span>
        {:else if waiting === it.key}
          <p class="wait">Turn it on in System Settings, then come back.</p>
        {:else}
          <button class="btn btn-quiet" onclick={() => open(it.key)}>Open settings</button>
        {/if}
      </li>
    {/if}
  {/each}
</ul>

<style>
  .perms {
    list-style: none;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: 8px 1fr 96px 128px;
    align-items: center;
    gap: 16px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .name {
    font-weight: 600;
  }
  .why {
    color: var(--muted);
    font-size: 13px;
  }
  .state {
    font: 600 11px/1 var(--mono);
    letter-spacing: 0.1em;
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
  .wait {
    color: var(--hot);
    font-size: 12px;
    line-height: 1.3;
  }
</style>
