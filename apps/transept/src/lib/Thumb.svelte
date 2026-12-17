<script lang="ts">
  // A live thumbnail: its tile cut from the multiview picture (the video socket's `inputs`
  // stream, laid out by `TranseptStatus.multiview`); else, for a scene (`still`), its picture
  // drawn by the engine every few seconds (./SceneStill); else a neutral tile with what it shows;
  // a red border while it is on program (on air), green on preview (the engine's tally).
  import type { Snippet } from "svelte";
  import type { MultiviewTile } from "$protocol";
  import type { VideoClient } from "./videoClient.svelte";
  import { tilePixels } from "./library";
  import SceneStill from "./SceneStill.svelte";
  import type { Tally } from "./switcher";

  let {
    client,
    tile,
    label,
    still = null,
    tally = null,
    children,
  }: {
    client: VideoClient | null;
    tile: MultiviewTile | null;
    label: string;
    /** A scene with no live tile: its ID and look (`sceneLook`), for the engine's drawing of it. */
    still?: { id: string; look: string } | null;
    /** Its tally light (`tallyOf`). */
    tally?: Tally;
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

<span class="thumb" aria-label={tally ? `${label}, on ${tally}` : label} role="img" data-tally={tally ?? undefined}>
  {#key tile}
    <canvas {@attach draw} class:hidden={!live}></canvas>
  {/key}
  {#if !live}
    <span class="neutral">
      {#if still}
        <SceneStill id={still.id} look={still.look}>{@render children?.()}</SceneStill>
      {:else}
        {@render children?.()}
      {/if}
    </span>
  {/if}
  {#if tally}<span class="tally {tally}" aria-hidden="true"></span>{/if}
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
  .tally {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    pointer-events: none;
  }
  .tally.program {
    box-shadow: inset 0 0 0 3px var(--danger);
  }
  .tally.preview {
    box-shadow: inset 0 0 0 3px var(--ok);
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
