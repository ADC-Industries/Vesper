<script lang="ts">
  // A recording's waveform (IDN's peaks: every track together, or one track): the list's
  // overview, or the soundcheck's scrub bar with the playhead and the looped section; a click or
  // drag on the scrub bar moves the soundcheck there (on release). Its markers are drawn on it
  // (a line and a flag in the marker's colour, the name in the tooltip); on the scrub bar a
  // click on a marker's flag goes there.
  import type { CantorMarker, CantorRecording } from "$protocol";
  import { recorder } from "./recorder.svelte";
  import { clockText, markerColor, pairsFor, wavePath } from "./recordings";

  let {
    recording,
    points = 200,
    height = 36,
    position,
    section = null,
    onscrub,
    label,
    markers = [],
    onmarker,
  }: {
    recording: Pick<CantorRecording, "name" | "seconds" | "growing">;
    points?: number;
    height?: number;
    /** The playhead, seconds (none: no playhead). */
    position?: number;
    section?: { from: number; to: number } | null;
    /** Scrubbing: the place chosen, seconds. */
    onscrub?: (seconds: number) => void;
    label?: string;
    markers?: readonly CantorMarker[];
    /** A marker's flag clicked (the scrub bar). */
    onmarker?: (m: CantorMarker) => void;
  } = $props();
  const FLAG = 9;

  const W = 1000;
  let key = $derived(`${recording.name}|${points}|`);
  let peaks = $derived(recorder.peaks[key] ?? null);
  // Read once (again while it grows, with the list).
  $effect(() => {
    void recorder.wave(recording.name, points, undefined, recording.growing);
  });
  let d = $derived(peaks ? wavePath(peaks, W, height, recording.growing ? pairsFor(peaks, recording.seconds, peaks.rate) : undefined) : "");
  let len = $derived(Math.max(recording.seconds, 0.001));
  let drag = $state<number | null>(null);
  let shown = $derived(drag ?? position);
  const xOf = (s: number) => (Math.max(0, Math.min(len, s)) / len) * W;

  function at(e: PointerEvent): number {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    return (Math.max(0, Math.min(r.width, e.clientX - r.left)) / Math.max(1, r.width)) * len;
  }
  function down(e: PointerEvent) {
    if (!onscrub) return;
    (e.currentTarget as SVGElement).setPointerCapture(e.pointerId);
    drag = at(e);
  }
  function move(e: PointerEvent) {
    if (drag !== null) drag = at(e);
  }
  function up(e: PointerEvent) {
    if (drag === null) return;
    const s = at(e);
    drag = null;
    onscrub?.(s);
  }
  function key_(e: KeyboardEvent) {
    if (!onscrub || position === undefined) return;
    const step = e.shiftKey ? 10 : 2;
    if (e.key === "ArrowLeft") onscrub(Math.max(0, position - step));
    else if (e.key === "ArrowRight") onscrub(Math.min(len, position + step));
    else return;
    e.preventDefault();
  }
</script>

{#snippet inside()}
  {#if section && section.to > section.from}
    <rect class="section" x={xOf(section.from)} y="0" width={Math.max(1, xOf(section.to) - xOf(section.from))} height={height} />
  {/if}
  <line class="axis" x1="0" x2={W} y1={height / 2} y2={height / 2} />
  {#if d}<path class="peaks" class:growing={recording.growing} {d} />{/if}
  {#if shown !== undefined}
    <rect class="played" x="0" y="0" width={xOf(shown)} height={height} />
  {/if}
  {#each markers as m (m.id)}
    {@const x = xOf(m.at)}
    <g class="marker" style:--mk={markerColor(m)} data-testid="wave-marker">
      <title>{clockText(m.at)} · {m.name}</title>
      <line x1={x} x2={x} y1="0" y2={height} />
      <rect class="flag" x={x} y="0" width={FLAG} height={Math.min(10, height / 3)} />
      {#if onmarker}
        <rect
          class="hit"
          x={x - FLAG}
          y="0"
          width={FLAG * 3}
          height={height}
          role="button"
          tabindex="-1"
          aria-label={`Go to ${m.name}`}
          onpointerdown={(e) => {
            e.stopPropagation();
            onmarker(m);
          }}
        />
      {/if}
    </g>
  {/each}
  {#if shown !== undefined}
    <line class="head" x1={xOf(shown)} x2={xOf(shown)} y1="0" y2={height} />
  {/if}
{/snippet}

{#if onscrub}
  <svg
    class="wave scrub"
    viewBox={`0 0 ${W} ${height}`}
    preserveAspectRatio="none"
    style:height={`${height}px`}
    role="slider"
    tabindex="0"
    aria-label={label ?? `Waveform of ${recording.name}`}
    aria-valuemin={0}
    aria-valuemax={Math.round(len)}
    aria-valuenow={position !== undefined ? Math.round(position) : undefined}
    aria-valuetext={position !== undefined ? clockText(position) : undefined}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onkeydown={key_}
  >
    {@render inside()}
  </svg>
{:else}
  <svg
    class="wave"
    viewBox={`0 0 ${W} ${height}`}
    preserveAspectRatio="none"
    style:height={`${height}px`}
    role="img"
    aria-label={label ?? `Waveform of ${recording.name}`}
  >
    {@render inside()}
  </svg>
{/if}

<style>
  .wave {
    display: block;
    width: 100%;
    background: var(--surface-well);
    border-radius: var(--r-xs);
  }
  .wave.scrub {
    cursor: pointer;
    touch-action: none;
  }
  .wave.scrub:focus-visible {
    outline: 2px solid var(--accent-ring);
  }
  .axis {
    stroke: var(--line);
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .peaks {
    fill: var(--accent);
    opacity: 0.85;
  }
  .peaks.growing {
    fill: var(--danger);
  }
  .section {
    fill: var(--warn);
    opacity: 0.22;
  }
  .played {
    fill: var(--text-strong);
    opacity: 0.08;
  }
  .marker line {
    stroke: var(--mk);
    stroke-width: 2;
    vector-effect: non-scaling-stroke;
  }
  .marker .flag {
    fill: var(--mk);
  }
  .marker .hit {
    fill: transparent;
    cursor: pointer;
  }
  .head {
    stroke: var(--text-strong);
    stroke-width: 2;
    vector-effect: non-scaling-stroke;
  }
</style>
