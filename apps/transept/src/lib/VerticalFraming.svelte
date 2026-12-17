<script lang="ts">
  // A scene's vertical framing (the layer editor's vertical variant): the 9:16 frame with each
  // of the scene's layers where the vertical version shows it, the centre crop of the scene
  // unless an admin placed it. Drag a box to move it, its handles to resize it; on the right,
  // the picked layer's crop across its source (Pan, Width) and "Back to the centre". Save
  // sends the frames placed by hand (`PUT /transept/scenes/{id}/vertical`); a camera's own scene
  // is framed here too. Global layers are placed by the server (their pixel size kept).
  import { untrack } from "svelte";
  import Undo from "lucide-svelte/icons/undo-2";
  import Loader from "lucide-svelte/icons/loader-circle";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Button from "@vesper/ui/Button.svelte";
  import type { TranseptCameraEntry, TranseptInputEntry, TranseptResolution, TranseptScene, VerticalFrame } from "$protocol";
  import { HANDLES, layerName, moveRect, resizeRect, type Handle, type LibraryRights, type Rect } from "./library";
  import { defaultFrame, placed, sizeOf, withFrame, withoutFrame } from "./vertical";
  import { setFraming } from "./verticalActions";

  let {
    scene,
    scenes,
    cameras,
    inputs,
    rights,
    resolution,
    follows = false,
  }: {
    scene: TranseptScene;
    scenes: TranseptScene[];
    cameras: TranseptCameraEntry[];
    inputs: TranseptInputEntry[];
    rights: LibraryRights;
    resolution: TranseptResolution;
    /** The vertical version follows program (this framing isn't used meanwhile). */
    follows?: boolean;
  } = $props();

  const names = $derived({ cameras, inputs, scenes });
  let main = $derived(sizeOf(resolution));
  let readonly = $derived(!rights.scenes);

  /** The frames placed by hand, as being edited. */
  let frames = $state.raw<VerticalFrame[]>(untrack(() => scene.vertical ?? []));
  let sel = $state<number | null>(null);
  let busy = $state(false);
  /** The server's frames this draft started from (the scene's, as last taken). */
  let shown = $state(untrack(() => JSON.stringify(scene.vertical ?? [])));
  let dirty = $derived(JSON.stringify(frames) !== shown);
  // The server's copy changed (another admin) while nothing here is changed: take it.
  $effect.pre(() => {
    const base = JSON.stringify(scene.vertical ?? []);
    untrack(() => {
      if (base !== shown && !dirty) {
        shown = base;
        frames = scene.vertical ?? [];
      }
    });
  });
  const draft = $derived({ vertical: frames });

  function frame(layerId: number): VerticalFrame {
    const l = scene.layers.find((x) => x.id === layerId)!;
    return draft.vertical.find((f) => f.layer === layerId) ?? defaultFrame(l, main);
  }
  let picked = $derived(sel !== null && scene.layers.some((l) => l.id === sel) ? frame(sel) : null);
  let pickedLayer = $derived(scene.layers.find((l) => l.id === sel) ?? null);

  // ---- drag and resize, as in the scene editor (no snapping lines but the frame's middle).
  let canvasEl: HTMLDivElement;
  let drag: { id: number; handle: Handle | null; x: number; y: number; start: Rect } | null = null;
  const LINES = [0, 0.5, 1];

  function down(e: PointerEvent, id: number, handle: Handle | null = null) {
    e.stopPropagation();
    sel = id;
    if (readonly) return;
    drag = { id, handle, x: e.clientX, y: e.clientY, start: [...frame(id).rect] as Rect };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (!drag) return;
    const box = canvasEl.getBoundingClientRect();
    const dx = (e.clientX - drag.x) / box.width;
    const dy = (e.clientY - drag.y) / box.height;
    const lines = e.altKey ? [] : LINES;
    const rect = drag.handle ? resizeRect(drag.start, drag.handle, dx, dy, lines, e.shiftKey) : moveRect(drag.start, dx, dy, lines);
    frames = withFrame(frames, { ...frame(drag.id), rect });
  }
  function up() {
    drag = null;
  }

  /** The picked layer's crop panned across its source (0: its left edge, 1: its right) or made wider. */
  function setCrop(pan: number | null, width: number | null) {
    if (!picked) return;
    const [x0, y0, x1, y1] = picked.crop;
    const w = Math.min(1, Math.max(0.05, width ?? x1 - x0));
    const room = 1 - w;
    const p = pan ?? (room > 0 ? x0 / room : 0.5);
    const nx0 = Math.min(room, Math.max(0, p * room));
    frames = withFrame(frames, { ...picked, crop: [nx0, y0, nx0 + w, y1] });
  }
  let pan = $derived(picked ? (1 - (picked.crop[2] - picked.crop[0]) > 0 ? picked.crop[0] / (1 - (picked.crop[2] - picked.crop[0])) : 0.5) : 0.5);
  let width = $derived(picked ? picked.crop[2] - picked.crop[0] : 1);

  async function save() {
    busy = true;
    const s = await setFraming(scene.id, frames);
    busy = false;
    if (s) {
      shown = JSON.stringify(s.vertical ?? []);
      frames = s.vertical ?? [];
    }
  }
  const pct = (v: number) => `${v * 100}%`;
</script>

<div class="vframe" data-testid="vertical-framing">
  <main>
    <div class="head">
      <h1>{scene.name} <span class="sub">· vertical framing</span></h1>
      <span class="spacer"></span>
      {#if rights.scenes}
        <Button size="sm" icon={RotateCcw} disabled={!frames.length || busy} onclick={() => (frames = [])} title="Every layer back to the centre crop">All to the centre</Button>
        <Button size="sm" icon={Undo} iconOnly aria-label="Revert" title="Revert: drop the changes not saved" disabled={!dirty || busy} onclick={() => (frames = JSON.parse(shown))} />
        <Button size="sm" variant="primary" disabled={!dirty || busy} onclick={() => void save()} data-testid="save-framing">
          {#if busy}<Loader size={14} class="spin" />{/if}
          {dirty ? "Save" : "Saved"}
        </Button>
      {/if}
    </div>
    {#if !rights.scenes}<p class="note" role="status">Only operators and admins frame scenes for the vertical version.</p>{/if}
    {#if follows}
      <p class="note follow" role="status" data-testid="framing-follow-note">
        The vertical version follows program now: it shows the centre of program, not this framing. The framing is used when it's switched on its own (Config ▸ Output).
      </p>
    {/if}
    <div class="stage">
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="canvas" bind:this={canvasEl} role="application" aria-label="Vertical frame: drag a layer to move it, a handle to resize it" onpointerdown={() => (sel = null)} data-testid="vertical-canvas">
        {#each scene.layers as l (l.id)}
          {@const f = frame(l.id ?? 0)}
          {@const isSel = sel === l.id}
          {#if f.rect[2] > 0}
            <div
              class="box"
              class:sel={isSel}
              class:byhand={placed(draft, l.id ?? 0)}
              style:left={pct(f.rect[0])}
              style:top={pct(f.rect[1])}
              style:width={pct(f.rect[2])}
              style:height={pct(f.rect[3])}
              role="presentation"
              onpointerdown={(e) => down(e, l.id ?? 0)}
              onpointermove={move}
              onpointerup={up}
              onpointercancel={up}
            >
              <span class="what">{layerName(l, names)}</span>
              {#if isSel && !readonly}
                {#each HANDLES as hd (hd)}
                  <span class="handle {hd}" role="presentation" onpointerdown={(e) => down(e, l.id ?? 0, hd)} onpointermove={move} onpointerup={up}></span>
                {/each}
              {/if}
            </div>
          {/if}
        {/each}
        {#if !scene.layers.length}<span class="empty">This scene has no layers.</span>{/if}
      </div>
    </div>
    <p class="hint">The vertical version shows the middle of each scene unless a layer is placed here. Drag to move, drag a handle to resize (Alt: no snapping). Global layers keep their size and stay near their edge.</p>
  </main>
  <aside class="side" aria-label="Layers in the vertical version">
    <h2 class="label">Layers</h2>
    <ul class="layers">
      {#each [...scene.layers].reverse() as l (l.id)}
        {@const f = frame(l.id ?? 0)}
        <li class:sel={sel === l.id}>
          <button type="button" class="row" onclick={() => (sel = l.id ?? null)} aria-current={sel === l.id ? "true" : undefined}>
            <span class="lname">{layerName(l, names)}</span>
            <span class="badge" class:hand={placed(draft, l.id ?? 0)}>{placed(draft, l.id ?? 0) ? "Placed" : f.rect[2] > 0 ? "Centre" : "Outside"}</span>
          </button>
        </li>
      {/each}
    </ul>
    {#if picked && pickedLayer}
      <h2 class="label">{layerName(pickedLayer, names)}</h2>
      <label class="slider">
        <span>Pan across its picture</span>
        <input type="range" min="0" max="1000" value={Math.round(pan * 1000)} disabled={readonly || width >= 1} oninput={(e) => setCrop(Number(e.currentTarget.value) / 1000, null)} data-testid="framing-pan" />
      </label>
      <label class="slider">
        <span>Width of its picture shown</span>
        <input type="range" min="50" max="1000" value={Math.round(width * 1000)} disabled={readonly} oninput={(e) => setCrop(null, Number(e.currentTarget.value) / 1000)} />
      </label>
      <p class="nums">Shows {Math.round(picked.crop[0] * 100)}–{Math.round(picked.crop[2] * 100)}% across its picture.</p>
      {#if rights.scenes}
        <Button size="sm" disabled={!placed(draft, picked.layer)} onclick={() => (frames = withoutFrame(frames, picked!.layer))}>Back to the centre</Button>
      {/if}
    {:else}
      <p class="quiet">Pick a layer to frame it.</p>
    {/if}
  </aside>
</div>

<style>
  .vframe {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(240px, 22vw, 320px);
  }
  main {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 16px;
    min-width: 0;
    min-height: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 32px;
  }
  h1 {
    margin: 0;
    font-size: var(--fs-lg, 16px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub {
    color: var(--text-2);
    font-weight: 500;
  }
  .spacer {
    flex: 1;
  }
  .note,
  .hint,
  .quiet {
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .hint {
    color: var(--text-faint);
  }
  .note.follow {
    padding: 8px 10px;
    border-radius: var(--r);
    border: 1px solid #8a7cf0;
    color: var(--text);
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    container-type: size;
  }
  .canvas {
    position: relative;
    height: min(100cqh, calc(100cqw * 16 / 9));
    aspect-ratio: 9 / 16;
    background: #000;
    border-radius: var(--r);
    box-shadow: 0 0 0 2px #8a7cf0;
    overflow: hidden;
    touch-action: none;
  }
  .box {
    position: absolute;
    box-sizing: border-box;
    border: 1px dashed rgba(255, 255, 255, 0.45);
    background: rgba(138, 124, 240, 0.12);
    cursor: move;
  }
  .box.byhand {
    border-style: solid;
    border-color: #8a7cf0;
  }
  .box.sel {
    border: 2px solid var(--accent-ring);
    z-index: 2;
  }
  .what {
    position: absolute;
    left: 6px;
    top: 6px;
    right: 6px;
    font-size: var(--fs-xs);
    color: var(--text);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .handle {
    position: absolute;
    width: 10px;
    height: 10px;
    background: var(--accent-ring);
    border-radius: 2px;
    transform: translate(-50%, -50%);
  }
  .handle.nw { left: 0; top: 0; cursor: nwse-resize; }
  .handle.n { left: 50%; top: 0; cursor: ns-resize; }
  .handle.ne { left: 100%; top: 0; cursor: nesw-resize; }
  .handle.e { left: 100%; top: 50%; cursor: ew-resize; }
  .handle.se { left: 100%; top: 100%; cursor: nwse-resize; }
  .handle.s { left: 50%; top: 100%; cursor: ns-resize; }
  .handle.sw { left: 0; top: 100%; cursor: nesw-resize; }
  .handle.w { left: 0; top: 50%; cursor: ew-resize; }
  .empty {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--text-faint);
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    min-height: 0;
    overflow-y: auto;
    background: var(--surface-panel);
    border-left: 1px solid var(--line);
  }
  .label {
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .layers {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 8px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  li.sel .row {
    background: var(--surface-raised);
  }
  .lname {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    padding: 0 6px;
    border-radius: var(--r-xs);
    border: 1px solid var(--line);
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .badge.hand {
    border-color: #8a7cf0;
    color: #8a7cf0;
  }
  .slider {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .slider input {
    accent-color: var(--accent);
  }
  .nums {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
</style>
