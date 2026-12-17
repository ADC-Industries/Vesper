<script lang="ts">
  // A labelled control of the rack and the channel window: a slider (across, or `vertical`) with
  // its value in words; a frequency slides on a log scale (`log`). Double-click puts it back to
  // `reset` when given.
  let {
    label,
    value,
    min,
    max,
    step = 1,
    log = false,
    vertical = false,
    format,
    reset = undefined,
    disabled = false,
    testid = undefined,
    onchange,
  }: {
    label: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    log?: boolean;
    vertical?: boolean;
    format: (v: number) => string;
    reset?: number;
    disabled?: boolean;
    testid?: string;
    onchange: (v: number) => void;
  } = $props();

  const STEPS = 1000;
  const toT = (v: number) => {
    const c = Math.min(max, Math.max(min, v));
    return Math.round((log ? Math.log(c / min) / Math.log(max / min) : (c - min) / (max - min)) * STEPS);
  };
  const fromT = (t: number) => {
    const f = t / STEPS;
    const v = log ? min * Math.pow(max / min, f) : min + f * (max - min);
    const s = log ? (v >= 1000 ? 100 : v >= 100 ? 5 : 1) : step;
    return Math.min(max, Math.max(min, Math.round(v / s) * s));
  };
  function input(e: Event) {
    onchange(fromT(Number((e.currentTarget as HTMLInputElement).value)));
  }
</script>

<label class="param" class:vertical title={reset !== undefined ? `${label} · double-click to reset` : label} data-testid={testid}>
  <span class="top"><span class="name">{label}</span><span class="val">{format(value)}</span></span>
  <input type="range" min="0" max={STEPS} value={toT(value)} {disabled} aria-label={label} aria-valuetext={format(value)} oninput={input} ondblclick={() => reset !== undefined && !disabled && onchange(reset)} />
</label>

<style>
  .param {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .top {
    display: flex;
    justify-content: space-between;
    gap: 6px;
    font-size: 12px;
  }
  .name {
    color: #c5c8d1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .val {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  input {
    width: 100%;
    min-width: 0;
    margin: 0;
    accent-color: #6e5ce6;
  }
  .vertical {
    align-items: center;
    height: 100%;
  }
  .vertical .top {
    flex-direction: column;
    align-items: center;
    gap: 0;
  }
  .vertical input {
    flex: 1;
    min-height: 0;
    width: 22px;
    writing-mode: vertical-lr;
    direction: rtl;
  }
</style>
