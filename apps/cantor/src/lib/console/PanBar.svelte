<script lang="ts">
  // A channel's pan (CantorConsoleB): a bar from the middle; drag it (the value shows while
  // dragging), double-click to centre, Left/Right when it has the focus.
  import { nudgePan, panText } from "./commands";

  let { pan, name, disabled = false, onchange }: { pan: number; name: string; disabled?: boolean; onchange: (pan: number) => void } = $props();

  let dragging = $state(false);
  let rect: DOMRect | null = null;
  let x = $derived(50 + pan * 48);
  let words = $derived(panText(pan));

  function at(e: PointerEvent) {
    if (!rect) return;
    const p = ((e.clientX - rect.left) / rect.width - 0.5) / 0.48;
    onchange(Math.round(Math.max(-1, Math.min(1, p)) * 50) / 50);
  }
  function down(e: PointerEvent) {
    if (disabled || e.button > 0) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture?.(e.pointerId);
    el.focus();
    rect = el.getBoundingClientRect();
    dragging = true;
    at(e);
  }
  function move(e: PointerEvent) {
    if (dragging) at(e);
  }
  function up() {
    dragging = false;
  }
  function key(e: KeyboardEvent) {
    const dir = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
    if (!dir || disabled) return;
    e.preventDefault();
    e.stopPropagation();
    onchange(nudgePan(pan, dir));
  }
</script>

<span
  class="pan"
  class:dragging
  role="slider"
  tabindex={disabled ? -1 : 0}
  aria-label={`${name} pan`}
  aria-valuemin={-50}
  aria-valuemax={50}
  aria-valuenow={Math.round(pan * 50)}
  aria-valuetext={`Pan: ${words.long}`}
  title={`Pan: ${words.long} · drag to change, double-click to centre`}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  ondblclick={() => !disabled && onchange(0)}
  onkeydown={key}
>
  <span class="fill" style:left={`${Math.min(50, x)}%`} style:width={`${Math.abs(x - 50)}%`}></span>
  <span class="mid"></span>
  <span class="pos" style:left={`${x}%`}></span>
  {#if dragging}<span class="bubble" aria-hidden="true">{words.short}</span>{/if}
</span>

<style>
  .pan {
    position: relative;
    flex: none;
    width: 62px;
    height: 16px;
    box-sizing: border-box;
    border-radius: 3px;
    border: 1px solid var(--line);
    background: #0b0c0f;
    cursor: ew-resize;
    touch-action: none;
    outline: none;
  }
  .pan:focus-visible,
  .pan.dragging {
    border-color: #4fc4be;
  }
  .fill,
  .mid,
  .pos {
    pointer-events: none;
    position: absolute;
    top: 0;
    bottom: 0;
  }
  .fill {
    background: #1f7f7b;
  }
  .mid {
    left: 50%;
    width: 1px;
    margin-left: -0.5px;
    background: #6b6f7a;
  }
  .pos {
    width: 2px;
    margin-left: -1px;
    background: #fff;
  }
  .bubble {
    position: absolute;
    left: 50%;
    bottom: 20px;
    transform: translateX(-50%);
    min-width: 34px;
    padding: 3px 8px;
    border-radius: 5px;
    border: 1px solid #4fc4be;
    background: #1f2127;
    color: #fff;
    font-size: 14px;
    font-weight: 800;
    line-height: 16px;
    text-align: center;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.6);
    z-index: 5;
  }
</style>
