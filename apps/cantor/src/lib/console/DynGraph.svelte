<script lang="ts">
  // A gate's or compressor's curve (CantorConsoleB): input across, output up, the threshold
  // as a line; grey while it is off.
  let { path, thresholdX, on, color, label }: { path: string; thresholdX: number; on: boolean; color: string; label: string } = $props();
</script>

<div class="dg" role="img" aria-label={label} style:--c={on ? color : "#6b6f7a"}>
  <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
    <path d="M25 0 V100 M50 0 V100 M75 0 V100 M0 25 H100 M0 50 H100 M0 75 H100" class="grid" />
    <path d="M0 100 L100 0" class="unity" />
    <path d={`M${thresholdX} 0 V100`} class="thr" />
    <path d={path} class="curve" />
  </svg>
</div>

<style>
  .dg {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 0;
    height: 100%;
    border-radius: 6px;
    background: #0f1014;
    border: 1px solid #2c2f37;
    overflow: hidden;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  path {
    fill: none;
    vector-effect: non-scaling-stroke;
  }
  .grid {
    stroke: #22252b;
    stroke-width: 1;
  }
  .unity {
    stroke: #8a8e9a;
    stroke-width: 1;
    stroke-dasharray: 2 3;
  }
  .thr {
    stroke: var(--c);
    stroke-width: 1;
    opacity: 0.6;
  }
  .curve {
    stroke: var(--c);
    stroke-width: 2;
  }
</style>
