<script lang="ts">
  // A channel's EQ graph (CantorConsoleB): the response of its bands and cuts, the live RTA
  // behind it (the meters socket's spectrum of this channel), and a point for the low cut,
  // bands 1–6 and the high cut. Drag a point (a band: frequency across, gain up and down; a
  // cut: across); the arrow keys move the focused one; double-click switches it on or off.
  // A bus's EQ (the bus editor) passes `target`: its own commands and points, no cuts, no RTA.
  import type { CantorCommand } from "$protocol";
  import type { EqView } from "./desk";
  import { EQ_H, EQ_W, eqPath, freqAt } from "./eqCurve";
  import { type ChannelDetail, type Ctl, dragCmd, eqPoints, freqOfX, gainOfY, rtaPath, togglePointCmd, xOfFreq, yOfGain, type EqPoint } from "./channel";
  import { meters } from "./meters";

  /** Another EQ than a channel's (a bus's): its control key, points and commands. */
  interface Target {
    key: string;
    points: (eq: EqView) => EqPoint[];
    drag: (p: EqPoint, x: number, y: number) => CantorCommand;
    toggle: (p: EqPoint) => CantorCommand;
  }

  let {
    ch,
    ctl,
    rta = true,
    compact = false,
    target = undefined,
  }: {
    ch: Pick<ChannelDetail, "n" | "name" | "eq" | "eqOn" | "hpf" | "lpf" | "hpfLast" | "lpfLast">;
    ctl: Pick<Ctl, "send">;
    rta?: boolean;
    compact?: boolean;
    target?: Target;
  } = $props();
  let keyBase = $derived(target?.key ?? `ch:${ch.n}`);
  const dragOf = (p: EqPoint, x: number, y: number) => (target ? target.drag(p, x, y) : dragCmd(ch.n, p, x, y));

  /** A point being dragged: where it is shown until the desk has it. */
  let preview = $state<{ id: string; band: number; x: number; y: number } | null>(null);
  let dragging = false;
  let box = $state<HTMLElement>();

  // The preview goes once the desk's state moves after the drag ended.
  $effect(() => {
    void ch;
    if (!dragging) preview = null;
  });

  /** The EQ as shown: the dragged point where it is now. */
  let view = $derived.by((): EqView => {
    const bands = ch.eq.map((b) => ({ ...b }));
    let hpf = ch.hpf;
    let lpf = ch.lpf;
    if (preview) {
      const f = freqOfX(preview.x);
      if (preview.band === -1) hpf = f;
      else if (preview.band === -2) lpf = f;
      else if (bands[preview.band]) bands[preview.band] = { ...bands[preview.band]!, freq: f, gain: gainOfY(preview.y) };
    }
    return { on: ch.eqOn, bands, hpf, lpf };
  });
  let path = $derived(eqPath(view, 4));
  let points = $derived(
    (target ? target.points(view) : eqPoints({ ...ch, eq: view.bands, hpf: view.hpf, lpf: view.lpf })).map((p) => (preview?.id === p.id ? { ...p, x: preview.x, y: p.band < 0 ? 0.5 : preview.y } : p)),
  );

  // The RTA, while shown: this channel's spectrum from the meters socket.
  let rtaD = $state("");
  let rtaN = $derived(ch.n);
  $effect(() => {
    if (!rta || target) {
      rtaD = "";
      return;
    }
    const n = rtaN;
    const stop = meters.onRta((b, of) => (rtaD = b && of === n ? rtaPath(b) : ""));
    const release = meters.wantRta(n);
    return () => {
      stop();
      release();
      rtaD = "";
    };
  });

  function place(e: PointerEvent): { x: number; y: number } {
    const r = box!.getBoundingClientRect();
    return { x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) };
  }
  function down(e: PointerEvent, p: EqPoint) {
    if (e.button > 0 || !box) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).focus();
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    dragging = true;
    preview = { id: p.id, band: p.band, x: p.x, y: p.y };
  }
  function move(e: PointerEvent, p: EqPoint) {
    if (!dragging || preview?.id !== p.id) return;
    const at = place(e);
    preview = { ...preview, x: at.x, y: p.band < 0 ? 0.5 : at.y };
    ctl.send(`${keyBase}:eqpt:${p.id}`, dragOf(p, at.x, at.y));
  }
  function up() {
    dragging = false;
  }
  function key(e: KeyboardEvent, p: EqPoint) {
    const dx = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    const dy = p.band >= 0 ? (e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0) : 0;
    if (!dx && !dy) return;
    e.preventDefault();
    e.stopPropagation();
    const x = p.x + dx / 60;
    const y = p.y + (dy * 0.5 * 6.2) / EQ_H;
    ctl.send(`${keyBase}:eqpt:${p.id}`, dragOf(p, x, y));
  }
  const GRID_F = [50, 100, 200, 500, 1000, 2000, 5000, 10000];
  const GRID_DB = [12, 6, -6, -12];
</script>

<div class="eqg" class:compact class:off={!ch.eqOn} role="group" aria-label={`${ch.name} EQ`} data-testid="eq-graph">
  <div class="plot" bind:this={box}>
    <svg viewBox={`0 0 ${EQ_W} ${EQ_H}`} preserveAspectRatio="none" aria-hidden="true">
      {#each GRID_F as f (f)}<path d={`M${xOfFreq(f) * EQ_W} 0 V${EQ_H}`} class="grid" />{/each}
      {#each GRID_DB as g (g)}<path d={`M0 ${yOfGain(g) * EQ_H} H${EQ_W}`} class="grid" />{/each}
      <path d={`M0 ${EQ_H / 2} H${EQ_W}`} class="zero" />
      {#if rtaD}<path d={rtaD} class="rta" />{/if}
      <path d={`${path} L${EQ_W} ${EQ_H} L0 ${EQ_H} Z`} class="fill" />
      <path d={path} class="curve" />
    </svg>
    {#each points as p (p.id)}
      <span
        class="pt"
        class:on={p.on}
        class:dragging={preview?.id === p.id}
        role="slider"
        tabindex="0"
        aria-label={p.label}
        aria-valuetext={p.label}
        aria-valuenow={Math.round(freqAt(p.x * EQ_W))}
        title={`${p.label} · drag, or double-click to switch it ${p.on ? "off" : "on"}`}
        style:left={`${p.x * 100}%`}
        style:top={`${p.y * 100}%`}
        style:--c={p.color}
        onpointerdown={(e) => down(e, p)}
        onpointermove={(e) => move(e, p)}
        onpointerup={up}
        onpointercancel={up}
        ondblclick={() => ctl.send(`${keyBase}:eqtog:${p.id}`, target ? target.toggle(p) : togglePointCmd(ch.n, ch, p))}
        onkeydown={(e) => key(e, p)}>{p.band === -1 ? "LC" : p.band === -2 ? "HC" : p.band + 1}</span
      >
    {/each}
  </div>
  {#if !compact}
    <div class="fscale" aria-hidden="true">
      {#each GRID_F as f (f)}<span style:left={`${xOfFreq(f) * 100}%`}>{f >= 1000 ? `${f / 1000}k` : f}</span>{/each}
    </div>
  {/if}
</div>

<style>
  .eqg {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-height: 0;
    height: 100%;
  }
  .plot {
    position: relative;
    flex: 1;
    min-height: 0;
    border-radius: 6px;
    background: #0f1014;
    border: 1px solid #2c2f37;
    touch-action: none;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .grid {
    stroke: #22252b;
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .zero {
    stroke: #3a3d46;
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .rta {
    fill: #3b5ba0;
    opacity: 0.45;
  }
  .fill {
    fill: rgba(79, 196, 190, 0.12);
  }
  .curve {
    stroke: #4fc4be;
    stroke-width: 2;
    fill: none;
    vector-effect: non-scaling-stroke;
  }
  .off .curve {
    stroke: #6b6f7a;
  }
  .off .fill {
    fill: rgba(107, 111, 122, 0.08);
  }
  .pt {
    position: absolute;
    width: 22px;
    height: 22px;
    margin: -11px 0 0 -11px;
    box-sizing: border-box;
    border-radius: 50%;
    border: 2px solid #6b6f7a;
    background: rgba(15, 16, 20, 0.55);
    color: #a3a7b3;
    display: grid;
    place-items: center;
    font-size: 11px;
    font-weight: 800;
    cursor: grab;
    user-select: none;
    touch-action: none;
  }
  .compact .pt {
    width: 18px;
    height: 18px;
    margin: -9px 0 0 -9px;
    font-size: 10px;
  }
  .pt.on {
    border-color: var(--c);
    color: var(--c);
  }
  .pt.dragging,
  .pt:focus-visible {
    background: rgba(255, 255, 255, 0.18);
    border-color: #fff;
    color: #fff;
    outline: none;
  }
  .fscale {
    position: relative;
    height: 12px;
    font-size: 11px;
    color: #a3a7b3;
  }
  .fscale span {
    position: absolute;
    transform: translateX(-50%);
    line-height: 12px;
  }
</style>
