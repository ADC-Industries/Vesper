<script lang="ts">
  // A strip's EQ thumbnail: the EQ's curve, "EQ" lit while it is on and changes the sound, and
  // (channels) "HP" lit while the low cut is on.
  import type { EqView } from "./desk";
  import { EQ_H, EQ_W, eqActive, eqPath } from "./eqCurve";

  let { eq, hp = false, height = 52 }: { eq: EqView; hp?: boolean; height?: number } = $props();
  let path = $derived(eqPath(eq));
  let on = $derived(eq.on && eqActive(eq));
</script>

<span class="eq" class:on style:height={`${height}px`} aria-hidden="true">
  <svg viewBox={`0 0 ${EQ_W} ${EQ_H}`} preserveAspectRatio="none">
    <path d={`M0 ${EQ_H / 2} L${EQ_W} ${EQ_H / 2}`} class="zero" />
    <path d={path} class="curve" />
  </svg>
  <span class="tag eqt">EQ</span>
  {#if hp}<span class="tag hp" class:lit={eq.hpf > 0}>HP</span>{/if}
</span>

<style>
  .eq {
    position: relative;
    display: block;
    width: 100%;
    box-sizing: border-box;
    border-radius: 4px;
    border: 1px solid var(--line);
    background: #0f1014;
    overflow: hidden;
  }
  .eq.on {
    border-color: #1f7f7b;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .zero {
    stroke: #2c2f37;
    stroke-width: 2;
    fill: none;
    vector-effect: non-scaling-stroke;
  }
  .curve {
    stroke: #6b6f7a;
    stroke-width: 1.5;
    fill: none;
    vector-effect: non-scaling-stroke;
  }
  .on .curve {
    stroke: #4fc4be;
  }
  .tag {
    position: absolute;
    top: 1px;
    font-size: 11px;
    font-weight: 800;
    line-height: 12px;
    color: #6b6f7a;
  }
  .eqt {
    left: 3px;
  }
  .on .eqt {
    color: #6fd8d2;
  }
  .hp {
    right: 3px;
  }
  .hp.lit {
    color: #8dbbf2;
  }
</style>
