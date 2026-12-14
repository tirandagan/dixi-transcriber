<script lang="ts">
  // The "becomes" relation (heard -> written), drawn once and used everywhere a pair is shown.
  let { label = true }: { label?: boolean } = $props();
</script>

<svg
  class="becomes"
  viewBox="0 0 16 16"
  width="14"
  height="14"
  role={label ? "img" : undefined}
  aria-label={label ? "becomes" : undefined}
  aria-hidden={label ? undefined : "true"}
><path d="M2 8h11M9 4l4 4-4 4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>

<style>
  .becomes {
    flex: none;
    align-self: center;
    color: var(--muted);
  }
</style>
