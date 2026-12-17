<script lang="ts">
  // A small on/off button of the rack and the channel window (CantorConsoleB): lit in its
  // colour while on.
  let {
    label,
    on,
    color = "#4a3fa8",
    disabled = false,
    title = undefined,
    testid = undefined,
    onclick,
  }: { label: string; on: boolean; color?: string; disabled?: boolean; title?: string; testid?: string; onclick: () => void } = $props();
</script>

<button type="button" class="tog" class:on aria-pressed={on} style:--c={color} {disabled} {title} data-testid={testid} {onclick}>{label}</button>

<style>
  .tog {
    padding: 3px 8px;
    min-height: 24px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: #a3a7b3;
    cursor: pointer;
    font-size: 11px;
    font-weight: 800;
    white-space: nowrap;
  }
  .tog.on {
    background: var(--c);
    border-color: color-mix(in srgb, var(--c) 70%, white);
    color: #fff;
  }
  .tog:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
