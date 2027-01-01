<script lang="ts">
  // One level: a bar to drag along (upright on a tablet, lying on a phone), with its meter. A
  // drag moves it from where it is, so touching it never makes the level jump; a tap (or Enter)
  // opens what else the channel has. Scrolling the list across the bars goes on working.
  import { dbOf, dbText, meterOf, travelOf } from "./levels";

  let {
    name,
    label = name,
    level,
    on = true,
    meter = null,
    mine = false,
    upright = false,
    onhold,
    onletgo,
    onlevel,
    ontap,
  }: {
    name: string;
    /** For a screen reader. */
    label?: string;
    /** dB. */
    level: number;
    on?: boolean;
    /** dBFS; null: no sound. */
    meter?: number | null;
    mine?: boolean;
    upright?: boolean;
    onhold: () => void;
    onletgo: () => void;
    onlevel: (db: number) => void;
    ontap?: () => void;
  } = $props();

  /** A finger that moved less than this tapped, px. */
  const TAP = 6;
  let el: HTMLDivElement;
  let drag: { id: number; at: number; travel: number; moves: boolean } | null = null;
  /** The finger that came down last dragged: the click after it is no tap. */
  let dragged = false;
  let travel = $derived(travelOf(level));
  let text = $derived(dbText(level, on));
  let heard = $derived(on ? meterOf(meter) : 0);

  function down(e: PointerEvent) {
    if (e.button > 0 || drag) return;
    dragged = false;
    drag = { id: e.pointerId, at: upright ? e.clientY : e.clientX, travel, moves: false };
    el.setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (e.pointerId !== drag?.id) return;
    const by = upright ? drag.at - e.clientY : e.clientX - drag.at;
    if (!drag.moves) {
      if (Math.abs(by) < TAP) return;
      drag.moves = dragged = true;
      // (From here on, not from where the finger came down: no jump.)
      drag.at = upright ? e.clientY : e.clientX;
      onhold();
      return;
    }
    const length = upright ? el.clientHeight : el.clientWidth;
    onlevel(dbOf(Math.max(0, Math.min(100, drag.travel + (by / length) * 100))));
  }
  function up(e: PointerEvent) {
    if (e.pointerId !== drag?.id) return;
    const { moves } = drag;
    drag = null;
    if (moves) onletgo();
  }
  // (On the click, not when the finger lifts: the click comes after that, and would land on the
  // panel the tap has just opened and close it.)
  function click() {
    if (!dragged) ontap?.();
  }
  function key(e: KeyboardEvent) {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 6, PageDown: -6 }[e.key];
    if (by) onlevel(dbOf(travelOf(Math.max(-60, level) + by)));
    else if (e.key === "Home") onlevel(dbOf(0));
    else if (e.key === "Enter" && ontap) ontap();
    else return;
    e.preventDefault();
  }
</script>

<div
  bind:this={el}
  class="fader"
  class:upright
  class:mine
  class:off={!on}
  role="slider"
  tabindex="0"
  aria-label={label}
  aria-orientation={upright ? "vertical" : "horizontal"}
  aria-valuemin="0"
  aria-valuemax="100"
  aria-valuenow={Math.round(travel)}
  aria-valuetext={text === "Off" ? "Off" : `${text} dB`}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  onclick={click}
  onkeydown={key}
>
  <span class="fill" style:--at={`${travel}%`}></span>
  <span class="meter" style:--at={`${heard}%`}></span>
  {#if !upright}<span class="name">{name}</span>{/if}
  <span class="db">{text}{!upright && text !== "Off" ? " dB" : ""}</span>
</div>

<style>
  .fader {
    position: relative;
    flex: 1;
    min-width: 0;
    height: 52px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 0 14px 2px;
    border-radius: 12px;
    border: 1px solid #2c2f37;
    background: #1a1c21;
    overflow: hidden;
    cursor: ew-resize;
    touch-action: pan-y;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
  }
  .fader:focus-visible {
    outline: 2px solid #c9c0ff;
    outline-offset: 2px;
  }
  .mine {
    border-color: #6e5ce6;
  }
  .fill,
  .meter {
    position: absolute;
    left: 0;
    bottom: 0;
    pointer-events: none;
  }
  .fill {
    top: 0;
    width: var(--at);
    background: #30333c;
  }
  .mine .fill {
    background: #4a3fa3;
  }
  .off .fill {
    background: #22252b;
  }
  .meter {
    height: 4px;
    width: var(--at);
    background: #5fcb82;
    transition: width 0.12s linear;
  }
  .name,
  .db {
    position: relative;
    pointer-events: none;
    white-space: nowrap;
  }
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 16px;
    font-weight: 700;
  }
  .off .name {
    color: #a3a7b3;
  }
  .db {
    flex: none;
    font-size: 14px;
    font-variant-numeric: tabular-nums;
    color: #d5d7de;
  }
  .upright {
    height: auto;
    align-items: flex-end;
    justify-content: center;
    padding: 0 0 12px;
    cursor: ns-resize;
    touch-action: pan-x;
  }
  .upright .fill {
    top: auto;
    right: 0;
    width: auto;
    height: var(--at);
  }
  .upright .meter {
    width: 5px;
    height: var(--at);
    transition: height 0.12s linear;
  }
  .upright .db {
    font-size: 13px;
  }
</style>
