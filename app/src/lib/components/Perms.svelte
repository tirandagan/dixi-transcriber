<script lang="ts">
  import { onMount } from "svelte";
  import { api, permLabel, type Permissions, type PermState } from "$lib/api";

  let { poll = true, perms = $bindable(null) }: { poll?: boolean; perms?: Permissions | null } = $props();

  const ITEMS: { key: keyof Permissions; name: string; why: string }[] = [
    { key: "accessibility", name: "Accessibility", why: "Lets it paste into the app you are typing in." },
    { key: "input_monitoring", name: "Input Monitoring", why: "Lets it notice the hotkey while another app has focus." },
    { key: "microphone", name: "Microphone", why: "Lets it hear you while the key is held. Audio never leaves this computer." },
  ];

  async function check() {
    perms = await api.check_permissions();
  }

  onMount(() => {
    check();
    if (!poll) return;
    const t = setInterval(check, 2000);
    return () => clearInterval(t);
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
        {:else}
          <button class="btn btn-quiet" onclick={() => api.open_permission_settings(it.key)}>Open settings</button>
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
</style>
