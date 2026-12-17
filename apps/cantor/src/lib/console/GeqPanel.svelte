<script lang="ts">
  // A bus's 31-band graphic EQ (the bus editor; IDN's third-octave GEQ, ±15 dB): the response
  // above, a slider a band below. Drag on the sliders to set a band, or sweep across to draw a
  // curve over several; Up/Down step the focused band 0.5 dB (Page Up/Down 3 dB), Home or a
  // double-click puts it at 0 dB. "Flat" puts every band at 0 dB; the switch bypasses it.
  import type { BusKind } from "./desk";
  import { EQ_H, EQ_W } from "./eqCurve";
  import { xOfFreq, yOfGain, gainText, freqText } from "./channel";
  import type { Ctl } from "./channel";
  import { GEQ_BANDS, GEQ_RANGE, type GeqView, geqBandCmd, geqGainOfY, geqLabel, geqOnCmd, geqPath, geqStep, geqYOfGain } from "./bus";
  import Tog from "./Tog.svelte";

  let { kind, index, name, geq, ctl, keyBase }: { kind: BusKind; index: number; name: string; geq: GeqView; ctl: Ctl; keyBase: string } = $props();

  const bandKey = (k: number) => `${keyBase}:geq${k}`;
  let on = $derived(ctl.shownOn(`${keyBase}:geq.on`, geq.on));
  /** The gains as shown: a band on its way at where it was moved to. */
  let gains = $derived(geq.gains.map((g, k) => ctl.shown(bandKey(k), g)));
  let path = $derived(geqPath({ on, gains }));
  let flat = $derived(gains.every((g) => Math.abs(g) < 0.05));
  let armed = $state(false);

  let lanes = $state<HTMLElement>();
  let drawing: { id: number; last: number } | null = null;

  function setBand(k: number, db: number) {
    const v = geqStep(db);
    if (v === gains[k]) return;
    ctl.send(bandKey(k), geqBandCmd(kind, index, k, v), v);
  }
  function at(e: PointerEvent): { k: number; db: number } {
    const r = lanes!.getBoundingClientRect();
    const k = Math.min(GEQ_BANDS.length - 1, Math.max(0, Math.floor(((e.clientX - r.left) / r.width) * GEQ_BANDS.length)));
    // The slider's travel: 10 px of room above and below the track's ends.
    const y = (e.clientY - r.top - 10) / Math.max(1, r.height - 20);
    return { k, db: geqGainOfY(y) };
  }
  function down(e: PointerEvent) {
    if (e.button > 0 || !lanes) return;
    e.preventDefault();
    lanes.setPointerCapture?.(e.pointerId);
    const p = at(e);
    (lanes.querySelectorAll<HTMLElement>("[role=slider]")[p.k])?.focus();
    drawing = { id: e.pointerId, last: p.k };
    setBand(p.k, p.db);
  }
  function move(e: PointerEvent) {
    if (!drawing || drawing.id !== e.pointerId) return;
    const p = at(e);
    // Sweeping across fills every band passed with the same level.
    const from = Math.min(drawing.last, p.k);
    const to = Math.max(drawing.last, p.k);
    for (let k = from; k <= to; k++) setBand(k, p.db);
    drawing.last = p.k;
  }
  function up() {
    drawing = null;
  }
  function key(e: KeyboardEvent, k: number) {
    const g = gains[k] ?? 0;
    let v: number | null = null;
    if (e.key === "ArrowUp") v = g + 0.5;
    else if (e.key === "ArrowDown") v = g - 0.5;
    else if (e.key === "PageUp") v = g + 3;
    else if (e.key === "PageDown") v = g - 3;
    else if (e.key === "Home" || e.key === "0") v = 0;
    else if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
      e.preventDefault();
      e.stopPropagation();
      const next = Math.min(GEQ_BANDS.length - 1, Math.max(0, k + (e.key === "ArrowRight" ? 1 : -1)));
      (lanes?.querySelectorAll<HTMLElement>("[role=slider]")[next])?.focus();
      return;
    }
    if (v === null) return;
    e.preventDefault();
    e.stopPropagation();
    setBand(k, v);
  }
  function flatten() {
    if (!armed) {
      armed = true;
      setTimeout(() => (armed = false), 3000);
      return;
    }
    armed = false;
    // Each band not at 0 dB, so each shows 0 at once (one command a band).
    gains.forEach((g, k) => {
      if (Math.abs(g) >= 0.05) ctl.send(bandKey(k), geqBandCmd(kind, index, k, 0), 0);
    });
  }
  const GRID_DB = [12, 6, -6, -12];
</script>

<section class="geq" class:off={!on} aria-label={`${name} graphic EQ`} data-testid="geq">
  <header>
    <h3>Graphic EQ · 31 bands</h3>
    <Tog label={on ? "On" : "Off"} color="#1f7f7b" {on} title="The graphic EQ on, or bypassed" testid="geq-on" onclick={() => ctl.send(`${keyBase}:geq.on`, geqOnCmd(kind, index, !on), on ? 0 : 1)} />
    <button type="button" class="btn" class:armed disabled={flat && !armed} onclick={flatten} title="Every band back to 0 dB">{armed ? "Flat? Click again" : "Flat"}</button>
  </header>
  <div class="curve">
    <svg viewBox={`0 0 ${EQ_W} ${EQ_H}`} preserveAspectRatio="none" aria-hidden="true">
      {#each GEQ_BANDS as f (f)}<path d={`M${xOfFreq(f) * EQ_W} 0 V${EQ_H}`} class="grid" />{/each}
      {#each GRID_DB as g (g)}<path d={`M0 ${yOfGain(g) * EQ_H} H${EQ_W}`} class="grid" />{/each}
      <path d={`M0 ${EQ_H / 2} H${EQ_W}`} class="zero" />
      <path d={`${path} L${EQ_W} ${EQ_H} L0 ${EQ_H} Z`} class="fill" />
      <path d={path} class="line" />
    </svg>
  </div>
  <div class="scale" aria-hidden="true"><span>+{GEQ_RANGE}</span><span>0</span><span>−{GEQ_RANGE}</span></div>
  <div class="lanes" bind:this={lanes} role="group" aria-label={`${name} graphic EQ bands`} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
    {#each GEQ_BANDS as f, k (f)}
      {@const g = gains[k] ?? 0}
      <div class="lane">
        <span class="track" aria-hidden="true"></span>
        <span class="mid" aria-hidden="true"></span>
        <span class="bar" class:cut={g < 0} aria-hidden="true" style:top={`calc(10px + (100% - 20px) * ${Math.min(geqYOfGain(g), 0.5)})`} style:height={`calc((100% - 20px) * ${Math.abs(geqYOfGain(g) - 0.5)})`}></span>
        <span
          class="cap"
          class:zero={Math.abs(g) < 0.05}
          role="slider"
          tabindex="0"
          aria-label={`${freqText(f)} band`}
          aria-valuemin={-GEQ_RANGE}
          aria-valuemax={GEQ_RANGE}
          aria-valuenow={g}
          aria-valuetext={gainText(g)}
          title={`${freqText(f)}: ${gainText(g)} · drag, or double-click for 0 dB`}
          style:top={`calc(10px + (100% - 20px) * ${geqYOfGain(g)})`}
          onkeydown={(e) => key(e, k)}
          ondblclick={() => setBand(k, 0)}
        ></span>
      </div>
    {/each}
  </div>
  <div class="vals" aria-hidden="true">
    {#each GEQ_BANDS as f, k (f)}<span class:lit={Math.abs(gains[k] ?? 0) >= 0.05}>{Math.abs(gains[k] ?? 0) < 0.05 ? "0" : `${(gains[k] ?? 0) > 0 ? "+" : "−"}${Math.abs(gains[k] ?? 0)}`}</span>{/each}
  </div>
  <div class="freqs" aria-hidden="true">
    {#each GEQ_BANDS as f (f)}<span>{geqLabel(f)}</span>{/each}
  </div>
  <p class="hint">Drag a band up or down, or sweep across the bands to draw a curve. Double-click a band for 0 dB.</p>
</section>

<style>
  .geq {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr);
    grid-template-rows: auto 120px minmax(200px, 1fr) auto auto auto;
    gap: 6px 6px;
    min-height: 0;
    height: 100%;
    box-sizing: border-box;
    padding: 10px 12px;
    border-radius: 8px;
    background: #15161a;
    border: 1px solid var(--line);
  }
  header {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  h3 {
    flex: 1;
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-label);
  }
  .btn {
    padding: 4px 10px;
    min-height: 24px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .btn.armed {
    background: #5a1f24;
    border-color: #e5484d;
  }
  .curve {
    grid-column: 2;
    position: relative;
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
  .grid {
    stroke: #1d2025;
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .zero {
    stroke: #3a3d46;
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .fill {
    fill: rgba(79, 196, 190, 0.12);
  }
  .line {
    stroke: #4fc4be;
    stroke-width: 2;
    fill: none;
    vector-effect: non-scaling-stroke;
  }
  .off .line {
    stroke: #6b6f7a;
  }
  .off .fill {
    fill: rgba(107, 111, 122, 0.06);
  }
  .scale {
    grid-column: 1;
    grid-row: 3;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    align-items: flex-end;
    padding: 4px 0;
    font-size: 11px;
    color: #a3a7b3;
    font-variant-numeric: tabular-nums;
  }
  .lanes {
    grid-column: 2;
    grid-row: 3;
    display: grid;
    grid-template-columns: repeat(31, minmax(0, 1fr));
    border-radius: 6px;
    background: #0f1014;
    border: 1px solid #2c2f37;
    touch-action: none;
    cursor: ns-resize;
    user-select: none;
  }
  .lane {
    position: relative;
    min-width: 0;
  }
  .lane:nth-child(odd) {
    background: rgba(255, 255, 255, 0.015);
  }
  .track {
    position: absolute;
    left: 50%;
    top: 10px;
    bottom: 10px;
    width: 4px;
    margin-left: -2px;
    border-radius: 2px;
    background: #22252b;
  }
  .mid {
    position: absolute;
    left: 15%;
    right: 15%;
    top: 50%;
    height: 1px;
    background: #3a3d46;
  }
  .bar {
    position: absolute;
    left: 50%;
    width: 4px;
    margin-left: -2px;
    border-radius: 2px;
    background: #4fc4be;
  }
  .bar.cut {
    background: #e4a23a;
  }
  .off .bar {
    background: #6b6f7a;
  }
  .cap {
    position: absolute;
    left: 50%;
    width: min(26px, 86%);
    height: 12px;
    transform: translate(-50%, -50%);
    border-radius: 3px;
    background: #d9dbe2;
    border: 1px solid #f2f3f6;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.5);
    box-sizing: border-box;
  }
  .cap.zero {
    background: #8a8e9a;
    border-color: #a3a7b3;
  }
  .cap:focus-visible {
    outline: 2px solid #6e5ce6;
    outline-offset: 1px;
  }
  .vals,
  .freqs {
    grid-column: 2;
    display: grid;
    grid-template-columns: repeat(31, minmax(0, 1fr));
    text-align: center;
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .vals span {
    color: #6b6f7a;
  }
  .vals span.lit {
    color: var(--text);
    font-weight: 700;
  }
  .freqs span {
    color: #a3a7b3;
    overflow: hidden;
  }
  .hint {
    grid-column: 1 / -1;
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
  }
</style>
