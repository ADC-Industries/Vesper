<script lang="ts">
  // A scene drawn small from its layers (where no live tile shows it): each layer a box, a
  // colour layer in its colour.
  import type { SceneLayer, TranseptInputEntry } from "$protocol";
  import { fullLayer } from "./library";

  let { layers, globals, inputs }: { layers: SceneLayer[]; globals: SceneLayer[]; inputs: TranseptInputEntry[] } = $props();

  const TINT: Record<string, string> = { camera: "#3b3560", input: "#24425c", scene: "#28473a" };
  function colour(l: SceneLayer): string {
    if (l.source.kind === "colour") return l.source.colour;
    if (l.source.kind === "input") {
      const id = l.source.input;
      const i = inputs.find((x) => x.id === id);
      if (i?.source.kind === "colour") return i.source.colour;
    }
    return TINT[l.source.kind] ?? "#333";
  }
</script>

<span class="mini" aria-hidden="true">
  {#each [...layers, ...globals].map(fullLayer) as l, i (i)}
    {#if l.visible}
      <span class="b" style:left={`${l.rect[0] * 100}%`} style:top={`${l.rect[1] * 100}%`} style:width={`${l.rect[2] * 100}%`} style:height={`${l.rect[3] * 100}%`} style:background={colour(l)} style:opacity={l.opacity}></span>
    {/if}
  {/each}
</span>

<style>
  .mini {
    position: absolute;
    inset: 0;
    background: #000;
    overflow: hidden;
  }
  .b {
    position: absolute;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.18);
  }
</style>
