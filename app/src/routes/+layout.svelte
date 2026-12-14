<script lang="ts">
  import { api } from "$lib/api";
  import "$lib/tokens.css";
  import { page } from "$app/state";
  import { live, startStatus, chip } from "$lib/app.svelte";

  let { children } = $props();

  const TABS = [
    ["/", "Board"],
    ["/words", "Words"],
    ["/rules", "Rules"],
    ["/settings", "Settings"],
  ] as const;

  const bare = $derived(page.url.pathname.startsWith("/pill") || page.url.pathname.startsWith("/onboarding") || page.url.pathname.startsWith("/about"));
  const c = $derived(chip(live.status, live.reason));

  $effect(() => {
    if (!page.url.pathname.startsWith("/pill")) startStatus();
  });
</script>

{#if bare}
  {@render children()}
{:else}
  <div class="shell">
    <header class="top">
      <a class="brand" href="/">dixi</a>
      <nav aria-label="Pages">
        {#each TABS as [href, name]}
          <a {href} aria-current={page.url.pathname === href ? "page" : undefined}>{name}</a>
        {/each}
      </nav>
      <p class="chip {c.tone}" role="status" aria-live="polite">
        <span class="dot {c.tone === 'ok' ? '' : c.tone}" aria-hidden="true"></span>{c.text}
      </p>
      <button class="help" type="button" aria-label="About Dixi" title="About Dixi" onclick={() => api.open_about()}>?</button>
    </header>
    <main>{@render children()}</main>
  </div>
{/if}

<style>
  .shell {
    height: 100vh;
    display: grid;
    grid-template-rows: 56px 1fr;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 28px;
    padding: 0 var(--gutter);
    border-bottom: 1px solid var(--line);
  }
  .help {
    margin-left: 12px;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    border: 1px solid var(--line-strong);
    background: transparent;
    color: var(--muted);
    font: 600 14px/1 var(--mono);
    cursor: pointer;
  }
  .help:hover {
    color: var(--hot);
    border-color: var(--hot);
  }
  .help:focus-visible {
    outline: 2px solid var(--ok);
    outline-offset: 2px;
  }
  .brand {
    font: 700 19px/1 var(--display);
    letter-spacing: -0.02em;
    text-decoration: none;
    margin-right: 8px;
  }
  nav {
    display: flex;
    gap: 4px;
    height: 100%;
  }
  nav a {
    display: flex;
    align-items: center;
    padding: 0 12px;
    color: var(--muted);
    font-weight: 500;
    text-decoration: none;
    box-shadow: inset 0 -2px 0 transparent;
    transition: color 160ms var(--ease), box-shadow 160ms var(--ease);
  }
  nav a:hover {
    color: var(--text);
  }
  nav a[aria-current="page"] {
    color: var(--text);
    box-shadow: inset 0 -2px 0 var(--hot);
  }
  nav a:focus-visible {
    outline-offset: -4px;
  }
  .chip {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 10px;
    font: 500 11px/1 var(--mono);
    letter-spacing: 0.12em;
    color: var(--ok);
    font-variant-numeric: tabular-nums;
  }
  .chip.hot {
    color: var(--hot);
  }
  .chip.off {
    color: var(--muted);
  }
  .chip.rec {
    color: var(--rec);
  }
  main {
    min-height: 0;
    overflow: hidden;
  }
</style>
