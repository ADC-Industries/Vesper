<script lang="ts">
  // A program's icon in the Launcher (packages/ui/src/icons), in the drawing for its size; a letter
  // for a program without one.
  import { tile } from "./logic";

  let { product, size = 76 }: { product: string; size?: number } = $props();
  const FILES = import.meta.glob<string>("../../../../packages/ui/src/icons/*.svg", { eager: true, query: "?url", import: "default" });
  const NAMES: Record<string, string> = {
    "vesper-oriel": "oriel",
    "vesper-transept": "transept",
    "vesper-cantor": "cantor",
    "vesper-site-manager": "site-manager",
    vesper: "server",
    "vesper-mosaic-display": "mosaic-display",
    "vesper-launcher": "launcher",
  };
  let src = $derived(NAMES[product] && FILES[`../../../../packages/ui/src/icons/${NAMES[product]}${size <= 24 ? "-small" : size <= 64 ? "-48" : ""}.svg`]);
</script>

{#if src}
  <img class="app-icon" {src} width={size} height={size} alt="" draggable="false" />
{:else}
  <span class="app-icon" style="width:{size}px;height:{size}px;border-radius:{size * 0.22}px;background:{tile(product)[1]}" aria-hidden="true">{tile(product)[0]}</span>
{/if}

<style>
  .app-icon {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #fff;
    font-weight: 800;
  }
</style>
