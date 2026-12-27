<script lang="ts">
  // The top of the Displays side panel: the display's name, where it is, and Close.
  import X from "lucide-svelte/icons/x";
  import { ICON_SIZE, ICON_STROKE } from "@vesper/ui";

  let { title, place, onclose }: { title: string; place: string; onclose: () => void } = $props();
</script>

<div class="head">
  <div class="st-two">
    <h2>{title}</h2>
    <span class="st-meta">{place}</span>
  </div>
  <button type="button" onclick={onclose} aria-label="Close the display's panel" title="Close"><X size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" /></button>
</div>

<style>
  .head {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .st-two {
    flex: 1;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 15px;
    overflow-wrap: anywhere;
  }
  button {
    padding: 4px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text-label);
    cursor: pointer;
  }
  button:hover {
    background: var(--surface-raised);
    color: var(--text);
  }
</style>
