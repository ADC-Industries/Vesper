<script lang="ts">
  // The scene editor's properties panel for the layer picked: its name, what it shows, where
  // (percent of the frame), its crop (percent cut from each side), opacity, fade and whether it
  // shows. The server's field errors land on their field.
  import type { LayerSource, TranseptCameraEntry, TranseptInputEntry, TranseptScene } from "$protocol";
  import ColorWell from "@vesper/ui/ColorWell.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import Slider from "@vesper/ui/Slider.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import {
    INPUT_KIND_LABEL,
    MAX_FADE_S,
    SOURCE_KINDS,
    clampRect,
    cropFromInsets,
    cropInsets,
    firstSource,
    pct,
    sceneChoices,
    type FullLayer,
    type LayerProp,
    type Rect,
  } from "./library";

  let {
    layer,
    global,
    editing,
    readonly,
    canToggle,
    cameras,
    inputs,
    scenes,
    errors,
    onchange,
    onvisible,
  }: {
    layer: FullLayer;
    /** A global layer (no scenes inside it). */
    global: boolean;
    /** The scene being edited (null: the global layers). */
    editing: string | null;
    readonly: boolean;
    /** Showing and hiding it is allowed now (operators; a layer the server has). */
    canToggle: boolean;
    cameras: TranseptCameraEntry[];
    inputs: TranseptInputEntry[];
    scenes: TranseptScene[];
    errors: Partial<Record<LayerProp, string>>;
    onchange: (l: FullLayer) => void;
    onvisible: (on: boolean) => void;
  } = $props();

  let kinds = $derived(SOURCE_KINDS.filter((k) => !global || k.value !== "scene"));

  function setKind(kind: LayerSource["kind"]) {
    if (kind === layer.source.kind) return;
    const s = firstSource(kind, { cameras, inputs, scenes }, editing, scenes);
    if (s) onchange({ ...layer, source: s });
  }

  let options = $derived.by((): { value: string; label: string }[] => {
    const s = layer.source;
    if (s.kind === "camera") return cameras.map((c) => ({ value: c.id, label: c.name }));
    if (s.kind === "input") return inputs.map((i) => ({ value: i.id, label: `${i.name} (${INPUT_KIND_LABEL[i.source.kind]})` }));
    if (s.kind === "scene") {
      const ok = sceneChoices(editing, scenes);
      const cur = scenes.find((x) => x.id === s.scene);
      return [...(cur && !ok.includes(cur) ? [cur] : []), ...ok].map((x) => ({ value: x.id, label: x.name }));
    }
    return [];
  });

  let sourceValue = $derived(layer.source.kind === "camera" ? layer.source.camera : layer.source.kind === "input" ? layer.source.input : layer.source.kind === "scene" ? layer.source.scene : "");

  function setSource(v: string) {
    const k = layer.source.kind;
    const s: LayerSource = k === "camera" ? { kind: k, camera: v } : k === "input" ? { kind: k, input: v } : { kind: "scene", scene: v };
    onchange({ ...layer, source: s });
  }

  function setRect(i: number, v: string) {
    const n = Number(v);
    if (!Number.isFinite(n)) return;
    const r = [...layer.rect] as Rect;
    r[i] = n / 100;
    onchange({ ...layer, rect: clampRect(r) });
  }

  let insets = $derived(cropInsets(layer.crop));
  let cropError = $state<string | null>(null);
  function setInset(i: number, v: string) {
    const next = [...insets] as [number, number, number, number];
    next[i] = Number(v);
    const c = cropFromInsets(next);
    cropError = c ? null : "That leaves nothing of the picture.";
    if (c) onchange({ ...layer, crop: c });
  }

  const RECT_FIELDS = ["X", "Y", "Width", "Height"];
  const CROP_FIELDS = ["Left", "Top", "Right", "Bottom"];
</script>

<div class="props" data-testid="layer-props">
  {#if errors.layer}<p class="err" role="alert">{errors.layer}</p>{/if}
  <label class="f">
    <span class="lbl">Name</span>
    <input type="text" maxlength={64} value={layer.name} disabled={readonly} placeholder="(what it shows)" aria-invalid={!!errors.name} oninput={(e) => onchange({ ...layer, name: e.currentTarget.value })} />
    {#if errors.name}<span class="err" role="alert">{errors.name}</span>{/if}
  </label>

  <div class="f">
    <span class="lbl">Shows</span>
    <Segmented label="Source kind" size="sm" options={kinds.map((k) => ({ ...k, disabled: readonly }))} value={layer.source.kind} onchange={setKind} />
    {#if layer.source.kind === "colour"}
      <ColorWell label="Layer colour" showHex disabled={readonly} value={layer.source.colour} onchange={(v) => onchange({ ...layer, source: { kind: "colour", colour: v } })} />
    {:else}
      <Select label="Source" options={options.length ? options : [{ value: "", label: "None to pick" }]} value={sourceValue} disabled={readonly || !options.length} onchange={setSource} />
    {/if}
    {#if errors.source}<span class="err" role="alert">{errors.source}</span>{/if}
  </div>

  <div class="f">
    <span class="lbl">Position and size (% of the frame)</span>
    <div class="grid4">
      {#each RECT_FIELDS as label, i (label)}
        <label class="mini"><span>{label}</span><input type="number" step="0.5" value={pct(layer.rect[i] ?? 0)} disabled={readonly} aria-invalid={!!errors.rect} onchange={(e) => setRect(i, e.currentTarget.value)} /></label>
      {/each}
    </div>
    {#if errors.rect}<span class="err" role="alert" data-testid="field-error">{errors.rect}</span>{/if}
  </div>

  <div class="f">
    <span class="lbl">Crop (% cut from each side)</span>
    <div class="grid4">
      {#each CROP_FIELDS as label, i (label)}
        <label class="mini"><span>{label}</span><input type="number" min="0" max="98" step="0.5" value={insets[i]} disabled={readonly} aria-invalid={!!errors.crop} onchange={(e) => setInset(i, e.currentTarget.value)} /></label>
      {/each}
    </div>
    {#if errors.crop || cropError}<span class="err" role="alert">{errors.crop ?? cropError}</span>{/if}
  </div>

  <div class="f">
    <Slider label="Opacity" min={0} max={100} value={Math.round(layer.opacity * 100)} disabled={readonly} format={(v) => `${v}%`} oninput={(v) => onchange({ ...layer, opacity: v / 100 })} />
    {#if errors.opacity}<span class="err" role="alert">{errors.opacity}</span>{/if}
  </div>

  <div class="row">
    <label class="mini fade">
      <span>Fade (s)</span>
      <input type="number" min="0" max={MAX_FADE_S} step="0.1" value={layer.fade} disabled={readonly} aria-invalid={!!errors.fade} onchange={(e) => onchange({ ...layer, fade: Math.min(MAX_FADE_S, Math.max(0, Number(e.currentTarget.value) || 0)) })} />
    </label>
    <Switch label="Shown" showLabel checked={layer.visible} disabled={!canToggle} title={canToggle ? "Shows or hides it on air, fading over its fade" : "Saved layers are shown and hidden by operators and admins"} onchange={onvisible} />
  </div>
  {#if errors.fade}<span class="err" role="alert">{errors.fade}</span>{/if}
</div>

<style>
  .props {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .f {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: stretch;
  }
  .lbl,
  .mini span {
    font-size: var(--fs-xs);
    color: var(--text-label);
  }
  .f > :global(.ui-segmented) {
    align-self: flex-start;
  }
  .grid4 {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
  }
  .mini {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .mini input {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .row {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px;
  }
  .fade {
    width: 90px;
  }
  .err {
    margin: 0;
    color: var(--danger-text);
    font-size: var(--fs-xs);
  }
  input[aria-invalid="true"] {
    border-color: var(--danger) !important;
  }
</style>
