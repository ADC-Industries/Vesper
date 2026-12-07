<script lang="ts">
  // The program format's controls from the owner's design (TranseptConfig ▸ Output and the
  // TranseptFormat dialog): the program sizes as a radio list, the frame rates, "Also make a
  // vertical version" (saved at once: `PUT /transept/vertical`; off for a vertical or square
  // program), the picture's shape and the GPU note from the engine's compositor. `compact`: the
  // dialog's two columns without cards.
  import type { TranseptFormat, TranseptFrameRate, TranseptResolution } from "$protocol";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import type { VerticalMode } from "$protocol";
  import { FRAME_RATES, SIZES, gpuNote, landscape, shapeOf } from "./format";
  import { VERTICAL_MODES } from "./vertical";

  let {
    value,
    onchange,
    disabled = false,
    compact = false,
    compositor,
    vertical = false,
    verticalBlocked = null,
    onvertical,
    mode = "follow",
    onmode,
  }: {
    value: TranseptFormat;
    onchange: (f: TranseptFormat) => void;
    disabled?: boolean;
    compact?: boolean;
    compositor: string | undefined;
    /** The vertical version is on (the setting). */
    vertical?: boolean;
    /** Why the toggle can't change now (null: it can). */
    verticalBlocked?: string | null;
    onvertical?: (on: boolean) => void;
    /** How the vertical version is switched. */
    mode?: VerticalMode;
    onmode?: (m: VerticalMode) => void;
  } = $props();

  /** Made beside this program: on, and the program landscape. */
  let dual = $derived(vertical && landscape(value.resolution));
  let note = $derived(gpuNote(compositor, value, dual));
  let shape = $derived(shapeOf(value.resolution));
  /** The preview's frames, at most 82 px on the long side (the landscape one 1.5 times). */
  let mainBox = $derived.by(() => {
    const k = (82 / Math.max(shape.w, shape.h)) * (shape.w > shape.h ? 1.5 : 1);
    return { w: Math.round(shape.w * k), h: Math.round(shape.h * k) };
  });
  let current = $derived(SIZES.find((s) => s.value === value.resolution) ?? SIZES[1]!);
  const fpsOptions = $derived(FRAME_RATES.map((f) => ({ value: f, label: f, title: `${f} frames a second`, disabled })));

  let list: HTMLDivElement;

  function pickSize(r: TranseptResolution) {
    if (!disabled && r !== value.resolution) onchange({ ...value, resolution: r });
  }

  function pickFps(f: TranseptFrameRate) {
    if (!disabled && f !== value.fps) onchange({ ...value, fps: f });
  }

  // One tab stop for the sizes; the arrow keys move the choice (a radio group).
  function sizeKey(e: KeyboardEvent) {
    const i = SIZES.findIndex((s) => s.value === value.resolution);
    const next = e.key === "ArrowDown" || e.key === "ArrowRight" ? i + 1 : e.key === "ArrowUp" || e.key === "ArrowLeft" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? SIZES.length - 1 : null;
    if (next === null || disabled) return;
    e.preventDefault();
    const n = Math.min(SIZES.length - 1, Math.max(0, next));
    pickSize(SIZES[n]!.value);
    (list.querySelectorAll("button")[n] as HTMLButtonElement | undefined)?.focus();
  }
</script>

{#snippet sizes()}
  <div class="sizes" role="radiogroup" aria-label="Program size" tabindex="-1" bind:this={list} onkeydown={sizeKey} data-testid="format-sizes">
    {#each SIZES as s (s.value)}
      {@const on = s.value === value.resolution}
      {@const sh = shapeOf(s.value)}
      <button type="button" role="radio" class="opt" class:on aria-checked={on} tabindex={on ? 0 : -1} {disabled} onclick={() => pickSize(s.value)}>
        <span class="ico" aria-hidden="true"><span class="shape" style:width={`${sh.w === sh.h ? 14 : sh.w > sh.h ? 20 : 11}px`} style:height={`${sh.w === sh.h ? 14 : sh.h > sh.w ? 20 : 11}px`}></span></span>
        <span class="nm"><span class="name">{s.name}</span><span class="px">{s.px}</span></span>
        <span class="note">{s.note}</span>
      </button>
    {/each}
  </div>
{/snippet}

{#snippet rest()}
  <div class="fps">
    {#if compact}<span class="lbl">Frame rate</span>{/if}
    <Segmented label="Frame rate" size="sm" options={fpsOptions} value={value.fps} onchange={pickFps} />
  </div>
  <label class="vertical" class:on={dual} title={verticalBlocked ?? undefined} data-testid="vertical-toggle">
    <input type="checkbox" checked={dual} disabled={!!verticalBlocked || !onvertical} onchange={(e) => onvertical?.(e.currentTarget.checked)} />
    <span class="vt" class:dim={!!verticalBlocked}>
      <span class="vname">Also make a vertical version{#if !landscape(value.resolution)}<span class="later">Landscape programs only</span>{/if}</span>
      <span class="vsub">A 1080×1920 output, streamed and recorded alongside program.</span>
    </span>
  </label>
  {#if dual}
    <div class="vmode" role="radiogroup" aria-label="How the vertical version is switched" data-testid="vertical-mode">
      {#each VERTICAL_MODES as m (m.value)}
        <label class="vm" class:on={mode === m.value}>
          <input type="radio" name="vertical-mode" value={m.value} checked={mode === m.value} disabled={!!verticalBlocked || !onmode} onchange={() => onmode?.(m.value)} />
          <span class="vt"><span class="vname">{m.label}</span><span class="vsub">{m.note}</span></span>
        </label>
      {/each}
    </div>
  {/if}
  <div class="preview" aria-hidden="true">
    <span class="frame" style:width={`${mainBox.w}px`} style:height={`${mainBox.h}px`}>{shape.w === shape.h ? "1:1" : shape.h > shape.w ? "9:16" : current.name.split(" ")[0]}</span>
    {#if dual}<span class="frame tall">9:16</span>{/if}
  </div>
  <span class="gpu" class:warn={note.warn} data-testid="gpu-note">{note.text}</span>
{/snippet}

{#if compact}
  <div class="compact">
    <div class="col">{@render sizes()}</div>
    <div class="col side">{@render rest()}</div>
  </div>
{:else}
  <div class="grid">
    <section class="card" aria-label="Program size">
      <h2>Program size</h2>
      {@render sizes()}
    </section>
    <section class="card" aria-label="Frame rate and vertical version">
      <h2>Frame rate</h2>
      {@render rest()}
    </section>
  </div>
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr);
    gap: 16px;
    max-width: 1000px;
    align-items: start;
  }
  .card {
    padding: 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
  }
  .compact {
    display: grid;
    grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
    gap: 18px;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .sizes {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .opt {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
    text-align: left;
    font-size: var(--fs);
  }
  .opt:hover:not(:disabled):not(.on) {
    background: var(--surface-raised);
  }
  .opt.on {
    border-color: var(--accent);
    background: var(--accent-sel-2);
  }
  .opt:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .opt.on:disabled {
    opacity: 0.85;
  }
  .ico {
    flex: none;
    width: 34px;
    height: 26px;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .shape {
    width: 20px;
    height: 11px;
    border: 2px solid var(--text-meta);
    border-radius: 3px;
  }
  .opt.on .shape {
    border-color: var(--accent-ring);
  }
  .nm {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .name {
    font-weight: 700;
  }
  .px {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .note {
    color: var(--text-2);
    font-size: var(--fs-sm);
    text-align: right;
  }
  .fps {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .fps :global(.ui-seg) {
    display: flex;
  }
  .fps :global(.ui-seg button) {
    flex: 1;
  }
  .lbl {
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .vertical {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 12px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
    cursor: default;
  }
  .vertical input {
    margin-top: 2px;
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
  }
  .vertical.on {
    border-color: var(--accent-ring);
  }
  .vmode {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: -4px;
  }
  .vm {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 8px 12px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
  }
  .vm.on {
    border-color: #8a7cf0;
  }
  .vm input {
    margin-top: 3px;
    accent-color: var(--accent);
  }
  .vt {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .vt.dim {
    opacity: 0.7;
  }
  .vname {
    font-weight: 700;
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .later {
    padding: 1px 6px;
    border-radius: 4px;
    border: 1px solid var(--line);
    color: var(--text-meta);
    font-size: var(--fs-xs);
    font-weight: 600;
  }
  .vsub {
    color: var(--text-2);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .preview {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 14px;
    min-height: 110px;
    padding: 12px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
  }
  .frame {
    width: 128px;
    height: 72px;
    border: 2px solid var(--accent-ring);
    border-radius: 4px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--accent-ring);
    font-size: var(--fs-xs);
    font-weight: 700;
  }
  .frame.tall {
    width: 46px;
    height: 82px;
    border-color: #8a7cf0;
    color: #8a7cf0;
  }
  .gpu {
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--text-2);
  }
  .gpu.warn {
    color: #e4d27a;
  }
</style>
