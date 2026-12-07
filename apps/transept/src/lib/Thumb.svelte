<script lang="ts">
  // A live thumbnail: its tile cut from the multiview picture (the video socket's `inputs`
  // stream, laid out by `TranseptStatus.multiview`), else a neutral tile with what it shows.
  import type { Snippet } from "svelte";
  import type { MultiviewTile } from "$protocol";
  import type { VideoClient } from "./videoClient.svelte";
  import { tilePixels } from "./library";

  let {
    client,
    tile,
    label,
    children,
  }: {
    client: VideoClient | null;
    tile: MultiviewTile | null;
    label: string;
    /** The neutral tile's content (an icon, a colour). */
    children?: Snippet;
  } = $props();

  let live = $state(false);

  function draw(node: HTMLCanvasElement) {
    const c = client;
    const t = tile;
    live = false;
    if (!c || !t) return;
    const off = c.onDraw("inputs", (src) => {
      const [sx, sy, sw, sh] = tilePixels(t, src.width, src.height);
      if (node.width !== sw || node.height !== sh) {
        node.width = sw;
        node.height = sh;
      }
      node.getContext("2d")?.drawImage(src, sx, sy, sw, sh, 0, 0, sw, sh);
      live = true;
    });
    return off;
  }
</script>

<span class="thumb" aria-label={label} role="img">
  {#key tile}
    <canvas {@attach draw} class:hidden={!live}></canvas>
  {/key}
  {#if !live}<span class="neutral">{@render children?.()}</span>{/if}
</span>

<style>
  .thumb {
    position: relative;
    display: block;
    aspect-ratio: 16 / 9;
    border-radius: var(--r-sm);
    overflow: hidden;
    background: #000;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  canvas.hidden {
    display: none;
  }
  .neutral {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--text-faint);
    background: linear-gradient(135deg, var(--surface-raised), var(--surface-sunk));
  }
</style>
