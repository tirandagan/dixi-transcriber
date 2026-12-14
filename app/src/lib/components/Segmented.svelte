<script lang="ts" generics="T extends string">
  let {
    value = $bindable(),
    options,
    label,
    onchange,
  }: { value: T; options: [T, string][]; label: string; onchange?: (v: T) => void } = $props();
</script>

<div class="seg-ctl" role="radiogroup" aria-label={label}>
  <!-- A value none of the options shows (a hand-edited settings.toml) leaves the first one tabbable. -->
  {#each options as [v, text], i}
    <button
      role="radio"
      aria-checked={value === v}
      tabindex={value === v || (i === 0 && !options.some(([o]) => o === value)) ? 0 : -1}
      onclick={() => {
        value = v;
        onchange?.(v);
      }}
      onkeydown={(e) => {
        if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
        e.preventDefault();
        const i = options.findIndex(([o]) => o === value);
        const next = options[(i + (e.key === "ArrowRight" ? 1 : options.length - 1)) % options.length][0];
        value = next;
        onchange?.(next);
        requestAnimationFrame(() => (e.target as HTMLElement).parentElement?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
      }}>{text}</button
    >
  {/each}
</div>

<style>
  .seg-ctl {
    display: inline-flex;
    padding: 3px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--board);
  }
  button {
    height: 28px;
    padding: 0 14px;
    border-radius: 5px;
    font-size: 13px;
    font-weight: 500;
    color: var(--muted);
    transition: background-color 160ms var(--ease), color 160ms var(--ease);
  }
  button:hover {
    color: var(--text);
  }
  button[aria-checked="true"] {
    background: var(--panel-2);
    color: var(--text);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.4);
  }
</style>
