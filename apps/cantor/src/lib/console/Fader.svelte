<script lang="ts">
  // A fader (CantorConsoleB): the printed scale, the track with its meter (one bar, or two for
  // a stereo bus) and the cap. Drag the cap (or anywhere on the track: it jumps there first);
  // the keys nudge it when it has the focus (Up/Down 1 dB, with Shift 0.1 dB, Home: 0 dB);
  // double-click puts it at 0 dB. It fills the height it is given.
  import { SCALE, TICKS, dbText, dbToTravel, nudgeDb, travelToDb } from "./law";
  import { meterBar } from "./meters";

  let {
    db,
    label,
    meters = [],
    grKey = null,
    dim = false,
    sends = false,
    disabled = false,
    onchange,
  }: {
    db: number;
    /** What it sets, for screen readers ("Kick level"). */
    label: string;
    /** Meter keys: one bar, or two (left, right). */
    meters?: string[];
    /** A gain-reduction bar's key (channels). */
    grKey?: string | null;
    /** Muted: shown faded. */
    dim?: boolean;
    /** Showing a send (sends on faders): the track is outlined in the sends' colour. */
    sends?: boolean;
    disabled?: boolean;
    onchange: (db: number) => void;
  } = $props();

  let travel = $derived(dbToTravel(db));
  // A short fader prints fewer marks (they would run into each other at the bottom).
  let height = $state(400);
  let marks = $derived(SCALE.filter((m) => height >= 300 || !["40", "50"].includes(m.text)).filter((m) => height >= 190 || !["+5", "25", "15"].includes(m.text)));
  let ticks = $derived(height >= 190 ? TICKS : []);
  let track = $state<HTMLElement>();
  let grab: { id: number; y: number; t: number } | null = null;

  /** The travel at a pointer's height on the track. */
  function travelAt(clientY: number): number {
    const r = track!.getBoundingClientRect();
    const inner = r.height - 18;
    return Math.max(0, Math.min(100, ((r.bottom - 9 - clientY) / inner) * 100));
  }

  function down(e: PointerEvent) {
    if (disabled || !track || e.button > 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).focus();
    track.setPointerCapture?.(e.pointerId);
    const onCap = (e.target as HTMLElement).classList.contains("cap");
    let t = travel;
    if (!onCap) {
      t = travelAt(e.clientY);
      onchange(travelToDb(t));
    }
    grab = { id: e.pointerId, y: e.clientY, t };
  }

  function move(e: PointerEvent) {
    if (!grab || grab.id !== e.pointerId || !track) return;
    const r = track.getBoundingClientRect();
    const t = Math.max(0, Math.min(100, grab.t + ((grab.y - e.clientY) / (r.height - 18)) * 100));
    onchange(travelToDb(t));
  }

  function up(e: PointerEvent) {
    if (grab?.id === e.pointerId) grab = null;
  }

  function key(e: KeyboardEvent) {
    if (disabled) return;
    const step = e.shiftKey ? 0.1 : 1;
    if (e.key === "ArrowUp" || e.key === "ArrowRight") onchange(nudgeDb(db, step));
    else if (e.key === "ArrowDown" || e.key === "ArrowLeft") onchange(nudgeDb(db, -step));
    else if (e.key === "Home") onchange(0);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  const at = (t: number) => `calc(9px + (100% - 18px) * ${t / 100})`;
</script>

<div class="fader" class:dim bind:clientHeight={height}>
  <span class="scale" aria-hidden="true">
    {#each ticks as t (t)}<span class="tick" style:bottom={at(t)}></span>{/each}
    {#each marks as m (m.text)}
      <span class="mark" class:zero={m.zero} style:bottom={`calc(${at(m.travel)} - 6px)`}>{m.text}<span class="line"></span></span>
    {/each}
  </span>
  <span
    class="track"
    class:sends
    bind:this={track}
    role="slider"
    tabindex={disabled ? -1 : 0}
    aria-label={label}
    aria-valuemin={-144}
    aria-valuemax={10}
    aria-valuenow={Math.round(db * 10) / 10}
    aria-valuetext={`${dbText(db)} dB`}
    aria-disabled={disabled}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    ondblclick={() => !disabled && onchange(0)}
    onkeydown={key}
  >
    <span class="bars" aria-hidden="true">
      {#each meters as m (m)}<span class="bar"><span class="cover" use:meterBar={{ key: m, look: "cover" }}></span></span>{/each}
      {#if grKey}<span class="gr" use:meterBar={{ key: grKey, look: "gr" }}></span>{/if}
    </span>
    <span class="cap" style:bottom={`calc(${at(travel)} - 10px)`}></span>
  </span>
</div>

<style>
  .fader {
    flex: 1 1 auto;
    min-height: 110px;
    display: flex;
    align-items: stretch;
    gap: 3px;
  }
  .fader.dim {
    opacity: 0.4;
  }
  .scale {
    position: relative;
    flex: none;
    width: 28px;
  }
  .tick {
    position: absolute;
    right: 0;
    width: 3px;
    height: 1px;
    background: #4a4e58;
  }
  .mark {
    position: absolute;
    right: 0;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 12px;
    font-size: 11px;
    line-height: 12px;
    color: var(--text-label);
    font-variant-numeric: tabular-nums;
  }
  .mark .line {
    width: 5px;
    height: 1px;
    background: #8a8e9a;
  }
  .mark.zero {
    color: var(--text);
  }
  .mark.zero .line {
    width: 8px;
    background: var(--text);
  }
  .track {
    position: relative;
    flex: none;
    width: 14px;
    border-radius: 4px;
    background: #0b0c0f;
    box-shadow: inset 0 0 0 1px var(--line);
    cursor: ns-resize;
    touch-action: none;
    outline: none;
  }
  .track.sends {
    box-shadow: inset 0 0 0 1px #2e8a86;
  }
  .track:focus-visible .cap {
    outline: 2px solid var(--accent-bright, #a99bff);
    outline-offset: 1px;
  }
  .bars {
    position: absolute;
    inset: 3px;
    display: flex;
    gap: 2px;
    align-items: flex-end;
    pointer-events: none;
  }
  .bar {
    position: relative;
    flex: 1;
    height: 100%;
    border-radius: 1px;
    overflow: hidden;
    /* Green to −16.8 dBFS, yellow to −7.2, red above (the design's 72 % / 88 %); the unlit
       part is covered from the top. */
    background: linear-gradient(to top, #5fcb82 0%, #5fcb82 72%, #e4d27a 72%, #e4d27a 88%, #e5484d 88%);
  }
  .cover {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    height: 100%;
    background: #0b0c0f;
  }
  .gr {
    position: absolute;
    top: 0;
    right: -1px;
    width: 2px;
    height: 0;
    background: #e4a23a;
    border-radius: 1px;
  }
  .cap {
    position: absolute;
    left: -9px;
    width: 32px;
    height: 20px;
    border-radius: 3px;
    background: #ecedf1;
    border: 1px solid #121317;
    box-shadow:
      0 1px 3px rgba(0, 0, 0, 0.6),
      inset 0 -3px 0 #a3a7b3;
    box-sizing: border-box;
    cursor: grab;
  }
  .cap::after {
    content: "";
    position: absolute;
    left: 4px;
    right: 4px;
    top: 8px;
    height: 1px;
    background: #121317;
  }
</style>
