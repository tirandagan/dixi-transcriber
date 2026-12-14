<script lang="ts">
  let { checked = $bindable(false), label, onchange }: { checked?: boolean; label: string; onchange?: (v: boolean) => void } = $props();
</script>

<button
  class="switch"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  onclick={() => {
    checked = !checked;
    onchange?.(checked);
  }}
>
  <span class="knob"></span>
  <span class="txt label">{checked ? "On" : "Off"}</span>
</button>

<style>
  .switch {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 10px;
    height: 28px;
  }
  .switch::before {
    content: "";
    width: 40px;
    height: 22px;
    border-radius: 999px;
    background: var(--board);
    border: 1px solid var(--line-strong);
    transition: background-color var(--move) var(--ease), border-color var(--move) var(--ease);
  }
  .knob {
    position: absolute;
    left: 4px;
    top: 50%;
    width: 16px;
    height: 16px;
    margin-top: -8px;
    border-radius: 50%;
    background: var(--muted);
    transition: transform var(--move) var(--ease), background-color var(--move) var(--ease);
  }
  .switch[aria-checked="true"]::before {
    background: var(--ok-wash);
    border-color: var(--ok);
  }
  .switch[aria-checked="true"] .knob {
    transform: translateX(18px);
    background: var(--ok);
  }
  .switch[aria-checked="true"] .txt {
    color: var(--ok);
  }
  .txt {
    width: 3ch;
  }
</style>
