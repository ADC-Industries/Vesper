<script lang="ts">
  // A value changed by dragging it up or down (the channel window's EQ bands, CantorConsoleB):
  // `per` pixels a step; the arrow keys step it; double-click resets it.
  let {
    label,
    value,
    min,
    max,
    step,
    per = 3,
    log = false,
    format,
    disabled = false,
    onchange,
    onreset,
  }: {
    label: string;
    value: number;
    min: number;
    max: number;
    step: number;
    /** Pixels a step. */
    per?: number;
    /** Steps multiply (a frequency: `step` is the ratio a step, e.g. 1.03). */
    log?: boolean;
    format: (v: number) => string;
    disabled?: boolean;
    onchange: (v: number) => void;
    onreset: () => void;
  } = $props();

  let grab: { y: number; v: number } | null = $state(null);
  const clamp = (v: number) => Math.min(max, Math.max(min, v));
  const moved = (v: number, steps: number) => clamp(log ? v * Math.pow(step, steps) : Math.round((v + steps * step) / step) * step);

  function down(e: PointerEvent) {
    if (disabled || e.button > 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    grab = { y: e.clientY, v: value };
  }
  function move(e: PointerEvent) {
    if (!grab) return;
    const steps = Math.round((grab.y - e.clientY) / per);
    const next = moved(grab.v, steps);
    if (next !== value) onchange(next);
  }
  function key(e: KeyboardEvent) {
    const d = e.key === "ArrowUp" ? 1 : e.key === "ArrowDown" ? -1 : 0;
    if (!d || disabled) return;
    e.preventDefault();
    e.stopPropagation();
    onchange(moved(value, d * (e.shiftKey ? 5 : 1)));
  }
</script>

<span
  class="dv"
  class:drag={!!grab}
  role="slider"
  tabindex={disabled ? -1 : 0}
  aria-label={label}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={Math.round(value * 100) / 100}
  aria-valuetext={format(value)}
  aria-disabled={disabled}
  title={`${label} · drag up or down, double-click to reset`}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={() => (grab = null)}
  onpointercancel={() => (grab = null)}
  ondblclick={() => !disabled && onreset()}
  onkeydown={key}>{format(value)}</span
>

<style>
  .dv {
    display: block;
    padding: 4px 2px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #0f1014;
    text-align: center;
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    cursor: ns-resize;
    user-select: none;
    touch-action: none;
    white-space: nowrap;
    overflow: hidden;
  }
  .dv.drag,
  .dv:focus-visible {
    border-color: #a99bff;
    outline: none;
  }
  .dv[aria-disabled="true"] {
    opacity: 0.5;
    cursor: default;
  }
</style>
