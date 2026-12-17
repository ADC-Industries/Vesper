<script lang="ts">
  // The scene editor (the owner's TranseptScenes): the scene's name, its layer count against the
  // limit, the safe area, Send to preview, Duplicate and Delete over a canvas at the program's
  // aspect where each layer is a box (the real picture under them while this scene is on
  // preview); drag a box to move it, its handles to resize (edges and centres snap to the frame,
  // its centre and the safe area; Alt: no snap; Shift on a corner: keep its shape), arrow keys
  // nudge. On the right, the layers top to bottom (the global ones on top) and the picked
  // layer's properties. Save sends the scene whole (and each global layer changed); the server's
  // field errors land on their layer. With no scene, it edits the global layers alone.
  import { untrack } from "svelte";
  import AlertTriangle from "lucide-svelte/icons/triangle-alert";
  import ChevronUp from "lucide-svelte/icons/chevron-up";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Copy from "lucide-svelte/icons/copy";
  import Eye from "lucide-svelte/icons/eye";
  import EyeOff from "lucide-svelte/icons/eye-off";
  import Plus from "lucide-svelte/icons/plus";
  import Send from "lucide-svelte/icons/send";
  import Trash from "lucide-svelte/icons/trash-2";
  import Undo from "lucide-svelte/icons/undo-2";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Button from "@vesper/ui/Button.svelte";
  import Menu from "@vesper/ui/Menu.svelte";
  import Popover from "@vesper/ui/Popover.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { LayerSource, SceneLayer, SwitcherStatus, TranseptCameraEntry, TranseptInputEntry, TranseptScene } from "$protocol";
  import * as act from "./actions";
  import * as lib from "./libraryActions";
  import {
    MAX_GLOBAL_LAYERS,
    MAX_LAYERS,
    firstSource,
    fullLayer,
    layerBody,
    layerName,
    layerRoom,
    moveItem,
    moveRect,
    newLayer,
    nudgeRect,
    parseField,
    propField,
    resizeRect,
    sameLayers,
    sceneBody,
    snapLines,
    sourceText,
    HANDLES,
    SAFE_INSET,
    type FullLayer,
    type Handle,
    type LayerProp,
    type LibraryRights,
    type Rect,
  } from "./library";
  import type { VideoClient } from "./videoClient.svelte";
  import InputIcon from "./InputIcon.svelte";
  import LayerProps from "./LayerProps.svelte";
  import { unsaved } from "./unsaved.svelte";

  let {
    scene,
    scenes,
    cameras,
    inputs,
    globals,
    sw,
    client,
    rights,
    aspect = 16 / 9,
    onduplicated,
    ondeleted,
  }: {
    /** The scene edited; null: the global layers alone. */
    scene: TranseptScene | null;
    scenes: TranseptScene[];
    cameras: TranseptCameraEntry[];
    inputs: TranseptInputEntry[];
    globals: SceneLayer[];
    sw: SwitcherStatus | undefined;
    client: VideoClient | null;
    rights: LibraryRights;
    aspect?: number;
    onduplicated: (s: TranseptScene) => void;
    ondeleted: () => void;
  } = $props();

  type Sel = { global: boolean; key: number } | null;
  type Errs = Partial<Record<LayerProp, string>>;

  // ---- the draft
  let name = $state("");
  let layers = $state<FullLayer[]>([]);
  let gdraft = $state<FullLayer[]>([]);
  let sel = $state<Sel>(null);
  let sceneErrors = $state<{ name?: string; general?: string }>({});
  /** Field errors by draft index (scene layers) or id (global layers). */
  let layerErrors = $state<Record<number, Errs>>({});
  let globalErrors = $state<Record<number, Errs>>({});
  let busy = $state(false);
  let safe = $state(true);
  let addOpen = $state(false);
  let confirmDelete = $state(false);
  let deleteError = $state<string | null>(null);

  // Scenes are operators' too; the global layers are set up by admins.
  let canEdit = $derived(scene ? rights.scenes : rights.edit);
  let readonly = $derived(!canEdit || !!scene?.camera);
  let sceneDirty = $derived(!!scene && !scene.camera && (name.trim() !== scene.name || !sameLayers(layers, scene.layers)));
  let dirtyGlobals = $derived(gdraft.filter((g) => !sameLayers([g], globals.filter((x) => x.id === g.id))));
  let dirty = $derived(sceneDirty || dirtyGlobals.length > 0);

  let shownId: string | null | undefined = undefined;
  let shownBase = "";
  let shownGlobals = "";

  function reset() {
    name = scene?.name ?? "";
    layers = (scene?.layers ?? []).map(fullLayer);
    sceneErrors = {};
    layerErrors = {};
  }
  function resetGlobals() {
    gdraft = globals.map(fullLayer);
    globalErrors = {};
  }

  // A new scene picked: its draft. The server's copy changed (another admin, an operator's
  // show/hide) while nothing here is changed: take it; changed here: keep the draft (the
  // visibility is taken from the server at save).
  $effect.pre(() => {
    const id = scene?.id ?? null;
    const base = JSON.stringify(scene ?? null);
    const g = JSON.stringify(globals);
    untrack(() => {
      if (id !== shownId) {
        shownId = id;
        shownBase = base;
        shownGlobals = g;
        reset();
        resetGlobals();
        confirmDelete = false;
        deleteError = null;
        sel = layers.length ? { global: false, key: layers.length - 1 } : gdraft.length ? { global: true, key: gdraft[gdraft.length - 1]!.id } : null;
        return;
      }
      if (base !== shownBase) {
        shownBase = base;
        if (!sceneDirty) reset();
        else if (scene) layers = layers.map((l) => ({ ...l, visible: scene.layers.find((s) => s.id === l.id)?.visible ?? l.visible }));
      }
      if (g !== shownGlobals) {
        shownGlobals = g;
        if (!dirtyGlobals.length) resetGlobals();
        else gdraft = gdraft.map((l) => ({ ...l, visible: globals.find((s) => s.id === l.id)?.visible ?? l.visible }));
      }
    });
  });

  let selected = $derived.by((): FullLayer | null => {
    if (!sel) return null;
    return sel.global ? (gdraft.find((g) => g.id === sel!.key) ?? null) : (layers[sel.key] ?? null);
  });

  function update(l: FullLayer) {
    if (!sel) return;
    if (sel.global) {
      gdraft = gdraft.map((g) => (g.id === sel!.key ? l : g));
      if (globalErrors[sel.key]) globalErrors = { ...globalErrors, [sel.key]: {} };
    } else {
      layers = layers.map((x, i) => (i === sel!.key ? l : x));
      if (layerErrors[sel.key]) layerErrors = { ...layerErrors, [sel.key]: {} };
    }
  }

  const names = $derived({ cameras, inputs, scenes });
  let room = $derived(layerRoom(layers.length, globals.length));
  let count = $derived(layers.length + globals.length);

  // ---- layers panel
  function addLayer(kind: LayerSource["kind"]) {
    addOpen = false;
    const s = firstSource(kind, names, scene?.id ?? null, scenes);
    if (!s) return;
    if (!scene) return void addGlobal(s);
    layers = [...layers, newLayer(s)];
    sel = { global: false, key: layers.length - 1 };
  }

  async function addGlobal(s: LayerSource) {
    const g = await lib.addGlobal(layerBody(newLayer(s)));
    if (g?.id) {
      gdraft = [...gdraft.filter((x) => x.id !== g.id), fullLayer(g)];
      sel = { global: true, key: g.id };
    }
  }

  function moveLayer(i: number, d: number) {
    const to = i + d;
    if (to < 0 || to >= layers.length) return;
    layers = moveItem(layers, i, to);
    const errs = { ...layerErrors };
    [errs[i], errs[to]] = [layerErrors[to] ?? {}, layerErrors[i] ?? {}];
    layerErrors = errs;
    if (sel && !sel.global && sel.key === i) sel = { global: false, key: to };
  }

  async function removeSelected() {
    if (!sel || readonly) return;
    if (sel.global) {
      const g = gdraft.find((x) => x.id === sel!.key);
      if (g && (await lib.removeGlobal(g.id, layerName(g, names)))) {
        gdraft = gdraft.filter((x) => x.id !== g.id);
        sel = null;
      }
      return;
    }
    const i = sel.key;
    layers = layers.filter((_, j) => j !== i);
    const errs: Record<number, Errs> = {};
    for (const [k, v] of Object.entries(layerErrors)) if (Number(k) !== i) errs[Number(k) > i ? Number(k) - 1 : Number(k)] = v;
    layerErrors = errs;
    sel = layers.length ? { global: false, key: Math.min(i, layers.length - 1) } : null;
  }

  /** Shows or hides a layer the server has, live (operators). */
  function toggle(global: boolean, l: FullLayer) {
    if (global) void lib.globalVisible(l.id, !l.visible);
    else if (scene && l.id) void lib.layerVisible(scene.id, l.id, !l.visible);
  }
  function canToggle(global: boolean, l: FullLayer): boolean {
    if (!rights.live || !l.id) return false;
    return global || (!!scene && !scene.camera && scene.layers.some((s) => s.id === l.id));
  }

  // ---- save
  /** Saves the scene and the global layers changed; true when every save went through. */
  async function save(): Promise<boolean> {
    if (busy || !dirty) return !dirty;
    busy = true;
    sceneErrors = {};
    try {
      if (sceneDirty && scene) {
        try {
          await lib.saveScene(scene.id, sceneBody(name, layers, scene.layers));
          // Take the server's copy (new layers numbered) as the draft.
          shownBase = "";
        } catch (err) {
          const f = err instanceof ApiRequestError ? parseField(err.field) : null;
          if (f?.index !== null && f?.index !== undefined && layers[f.index]) {
            layerErrors = { ...layerErrors, [f.index]: { [propField(f.field)]: errorText(err) } };
            sel = { global: false, key: f.index };
          } else if (f?.field === "name") sceneErrors = { name: errorText(err) };
          else sceneErrors = { general: errorText(err) };
          return false;
        }
      }
      for (const g of dirtyGlobals) {
        try {
          await lib.saveGlobal(g.id, layerBody(g));
        } catch (err) {
          const f = err instanceof ApiRequestError ? parseField(err.field) : null;
          globalErrors = { ...globalErrors, [g.id]: { [f ? propField(f.field) : "layer"]: errorText(err) } };
          sel = { global: true, key: g.id };
          return false;
        }
      }
    } finally {
      busy = false;
    }
    // Every save went through: the drafts follow the server's copies.
    reset();
    resetGlobals();
    return true;
  }

  function revert() {
    reset();
    resetGlobals();
    sel = null;
  }

  // Another scene, tab or page while there are changes: asked first (Save / Discard / Cancel).
  $effect(() =>
    unsaved.register({
      what: () => (sceneDirty && scene ? `the scene “${scene.name}”` : "the global layers"),
      dirty: () => !readonly && dirty,
      save,
      discard: revert,
    }),
  );

  async function duplicate() {
    if (!scene) return;
    const s = await lib.duplicateScene(scene.id, scene.name);
    if (s) onduplicated(s);
  }

  async function del() {
    if (!scene) return;
    if (!confirmDelete) return void (confirmDelete = true);
    deleteError = null;
    try {
      await lib.deleteScene(scene.id);
      ondeleted();
    } catch (err) {
      deleteError = errorText(err);
      confirmDelete = false;
    }
  }

  // ---- canvas: drag, resize, nudge
  let canvasEl: HTMLDivElement | undefined = $state();
  let drag: { global: boolean; key: number; start: Rect; x: number; y: number; handle: Handle | null; w: number; h: number } | null = null;

  function pick(global: boolean, key: number) {
    sel = { global, key };
  }

  function down(e: PointerEvent, global: boolean, key: number, l: FullLayer, handle: Handle | null = null) {
    if (e.button !== 0) return;
    e.stopPropagation();
    pick(global, key);
    canvasEl?.focus({ preventScroll: true });
    if (readonly || !canvasEl) return;
    const b = canvasEl.getBoundingClientRect();
    drag = { global, key, start: [...l.rect] as Rect, x: e.clientX, y: e.clientY, handle, w: b.width, h: b.height };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  }

  function move(e: PointerEvent) {
    if (!drag || !selected) return;
    const dx = (e.clientX - drag.x) / drag.w;
    const dy = (e.clientY - drag.y) / drag.h;
    const lines = e.altKey ? [] : snapLines(safe);
    const rect = drag.handle ? resizeRect(drag.start, drag.handle, dx, dy, lines, e.shiftKey) : moveRect(drag.start, dx, dy, lines);
    update({ ...selected, rect });
  }

  function up() {
    drag = null;
  }

  function key(e: KeyboardEvent) {
    if (!selected || readonly) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      void removeSelected();
      return;
    }
    const r = nudgeRect(selected.rect, e.key, e.shiftKey);
    if (r) {
      e.preventDefault();
      update({ ...selected, rect: r });
    }
  }

  // ---- the real picture under the boxes while this scene is on preview
  let onPreview = $derived(!!scene && sw?.preview === scene.id);
  let previewLive = $derived(onPreview && !!client?.view("preview").live);
  function previewCanvas(node: HTMLCanvasElement) {
    const c = client;
    c?.attach("preview", node);
    return () => c?.attach("preview", null);
  }

  // ---- drawing
  const KIND_TINT: Record<string, string> = { camera: "rgba(110, 92, 230, 0.28)", input: "rgba(70, 150, 220, 0.28)", scene: "rgba(95, 203, 130, 0.25)" };
  function fill(l: FullLayer): string {
    if (previewLive) return "transparent";
    if (l.source.kind === "colour") return l.source.colour;
    if (l.source.kind === "input") {
      const id = l.source.input;
      const i = inputs.find((x) => x.id === id);
      if (i?.source.kind === "colour") return i.source.colour;
    }
    return KIND_TINT[l.source.kind] ?? "transparent";
  }

  /** Rows of the layers panel, top to bottom: the global layers, then the scene's. */
  let rows = $derived([
    ...gdraft
      .slice()
      .reverse()
      .map((l) => ({ global: true, key: l.id, l })),
    ...layers.map((l, i) => ({ global: false, key: i, l })).reverse(),
  ]);

  let addItems = $derived(
    (scene
      ? [
          { id: "camera", label: "Camera", disabled: !cameras.length, note: cameras.length ? undefined : "no cameras" },
          { id: "input", label: "Input", disabled: !inputs.length, note: inputs.length ? undefined : "no inputs" },
          { id: "scene", label: "Scene", disabled: !firstSource("scene", names, scene.id, scenes), note: firstSource("scene", names, scene.id, scenes) ? undefined : "none fits" },
          { id: "colour", label: "Colour" },
        ]
      : [
          { id: "input", label: "Input (a title, a logo, a screen…)", disabled: !inputs.length, note: inputs.length ? undefined : "no inputs" },
          { id: "camera", label: "Camera", disabled: !cameras.length },
          { id: "colour", label: "Colour" },
        ]),
  );
  let canAdd = $derived(canEdit && (scene ? !scene.camera && room > 0 : globals.length < MAX_GLOBAL_LAYERS && layerRoomForGlobal()));
  function layerRoomForGlobal(): boolean {
    return scenes.every((s) => s.camera || s.layers.length + globals.length < MAX_LAYERS);
  }
  let errorsOf = $derived(sel ? ((sel.global ? globalErrors[sel.key] : layerErrors[sel.key]) ?? {}) : {});
  const hasErr = (global: boolean, key: number) => Object.values((global ? globalErrors[key] : layerErrors[key]) ?? {}).some(Boolean);
</script>

<div class="editor" data-testid="scene-editor">
  <main>
    <div class="head">
      {#if scene}
        <input class="sname" type="text" aria-label="Scene name" maxlength={64} bind:value={name} disabled={readonly} aria-invalid={!!sceneErrors.name} oninput={() => (sceneErrors = {})} />
        <span class="count" class:full={count >= MAX_LAYERS} title={`${layers.length} of the scene's own, ${globals.length} global`}>{count} of {MAX_LAYERS} layers</span>
      {:else}
        <h1>Global layers</h1>
        <span class="count">{globals.length} of {MAX_GLOBAL_LAYERS}</span>
      {/if}
      <span class="spacer"></span>
      <label class="safe"><input type="checkbox" bind:checked={safe} /> Safe area</label>
      {#if scene}
        <Button size="sm" icon={Send} disabled={!rights.live || !sw || onPreview} title={onPreview ? "This scene is on preview" : "Puts this scene on preview in the switcher, so its real picture shows under the boxes"} onclick={() => void act.toPreview(scene.id)}>
          {onPreview ? "On preview" : "Send to preview"}
        </Button>
        {#if canEdit}
          {#if scene.camera}
            <Button size="sm" icon={Copy} onclick={() => void duplicate()}>Duplicate</Button>
          {:else}
            <Button size="sm" icon={Copy} iconOnly aria-label="Duplicate" title="Duplicate this scene" onclick={() => void duplicate()} />
            {#if confirmDelete}
              <Button size="sm" variant="danger" icon={Trash} onclick={() => void del()}>Delete for good</Button>
            {:else}
              <Button size="sm" icon={Trash} iconOnly aria-label="Delete" title="Delete this scene" onclick={() => void del()} />
            {/if}
            {#if confirmDelete}<Button size="sm" onclick={() => (confirmDelete = false)}>Keep</Button>{/if}
          {/if}
        {/if}
      {/if}
      {#if canEdit && (!scene || !scene.camera)}
        <Button size="sm" icon={Undo} iconOnly aria-label="Revert" title="Revert: drop the changes not saved" disabled={!dirty || busy} onclick={revert} />
        <Button size="sm" variant="primary" disabled={!dirty || busy} onclick={() => void save()} data-testid="save-scene">
          {#if busy}<Loader size={14} class="spin" />{/if}
          {dirty ? "Save" : "Saved"}
        </Button>
      {/if}
    </div>
    {#if sceneErrors.name || sceneErrors.general}
      <p class="error" role="alert"><AlertTriangle size={16} aria-hidden="true" />{sceneErrors.name ?? sceneErrors.general}</p>
    {/if}
    {#if deleteError}
      <p class="error" role="alert" data-testid="scene-in-use"><AlertTriangle size={16} aria-hidden="true" />{deleteError}</p>
    {/if}
    {#if scene?.camera}
      <p class="note" role="status">
        This is {cameras.find((c) => c.id === scene.camera)?.name ?? "a camera"}'s own scene: it follows its camera and isn't changed here.
        {#if canEdit}Duplicate it to make a scene you can change.{/if}
      </p>
    {:else if !canEdit}
      <p class="note" role="status">{scene ? "Only operators and admins change scenes." : rights.live ? "Operators show and hide global layers here; admins change them." : "Only admins change the global layers."}</p>
    {/if}

    <div class="stage">
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <div
        class="canvas"
        bind:this={canvasEl}
        style:--ar={aspect}
        tabindex="0"
        role="application"
        aria-label="Scene canvas: click a layer to pick it, drag to move it, drag a handle to resize it, arrow keys nudge it"
        onpointerdown={() => (sel = null)}
        onkeydown={key}
        data-testid="scene-canvas"
      >
        {#if onPreview && client}
          <canvas class="pv" class:hidden={!previewLive} {@attach previewCanvas}></canvas>
        {/if}
        {#each [...layers.map((l, i) => ({ global: false, key: i, l })), ...gdraft.map((l) => ({ global: true, key: l.id, l }))] as r (`${r.global ? "g" : "s"}${r.key}`)}
          {@const isSel = sel?.global === r.global && sel?.key === r.key}
          {@const [x, y, w, h] = r.l.rect}
          <div
            class="box"
            class:sel={isSel}
            class:hidden-layer={!r.l.visible}
            class:global={r.global}
            class:err={hasErr(r.global, r.key)}
            style:left={`${x * 100}%`}
            style:top={`${y * 100}%`}
            style:width={`${w * 100}%`}
            style:height={`${h * 100}%`}
            role="presentation"
            onpointerdown={(e) => down(e, r.global, r.key, r.l)}
            onpointermove={move}
            onpointerup={up}
            onpointercancel={up}
          >
            <span class="fill" style:background={fill(r.l)} style:opacity={r.l.visible ? r.l.opacity : r.l.opacity * 0.35}></span>
            {#if r.l.source.kind !== "colour" && !previewLive}
              <span class="what"><InputIcon kind={r.l.source.kind} size={14} /><span>{layerName(r.l, names)}</span></span>
            {/if}
            {#if isSel}
              <span class="tag">{r.global ? "Global · " : ""}{layerName(r.l, names)}</span>
              {#if !readonly}
                {#each HANDLES as hd (hd)}
                  <span class="handle {hd}" role="presentation" onpointerdown={(e) => down(e, r.global, r.key, r.l, hd)} onpointermove={move} onpointerup={up}></span>
                {/each}
              {/if}
            {/if}
          </div>
        {/each}
        {#if safe}<span class="safe-area" style:inset={`${SAFE_INSET * 100}%`} aria-hidden="true"></span>{/if}
        {#if !layers.length && !gdraft.length}
          <span class="empty">{scene ? "No layers yet: add one on the right." : "No global layers yet."}</span>
        {/if}
      </div>
    </div>
    <p class="hint">Drag to move, drag a handle to resize: edges and centres snap to the frame, its middle and the safe area (hold Alt not to snap, Shift on a corner to keep the shape). Arrow keys nudge, Shift for bigger steps. Layers higher in the list sit on top.</p>
  </main>

  <aside class="side" aria-label="Layers">
    <div class="lhead">
      <h2 class="label">Layers · top to bottom</h2>
      {#if canEdit}
        <div class="add">
          <Button size="sm" icon={Plus} disabled={!canAdd} onclick={() => (addOpen = !addOpen)} title={canAdd ? "Add a layer" : scene?.camera ? "A camera's own scene isn't changed" : "No room: 16 layers at most, the global ones counted"} aria-expanded={addOpen}>
            {scene ? "Add layer" : "Add global layer"}
          </Button>
          {#if addOpen}
            <Popover align="right" width={240} role="menu" onclose={() => (addOpen = false)}>
              <Menu label="Add a layer" items={addItems} onselect={(id) => addLayer(id as LayerSource["kind"])} onclose={() => (addOpen = false)} />
            </Popover>
          {/if}
        </div>
      {/if}
    </div>
    <ul class="layers" data-testid="layer-list">
      {#each rows as r, n (`${r.global ? "g" : "s"}${r.key}`)}
        {@const isSel = sel?.global === r.global && sel?.key === r.key}
        <li class:sel={isSel} class:err={hasErr(r.global, r.key)}>
          <button
            type="button"
            class="eye"
            aria-label={r.l.visible ? `Hide ${layerName(r.l, names)}` : `Show ${layerName(r.l, names)}`}
            aria-pressed={!r.l.visible}
            disabled={!canToggle(r.global, r.l)}
            title={canToggle(r.global, r.l) ? (r.l.visible ? "Hide it on air (fades)" : "Show it on air (fades)") : r.l.id ? "Operators and admins show and hide layers" : "Save first"}
            onclick={() => toggle(r.global, r.l)}
          >
            {#if r.l.visible}<Eye size={15} aria-hidden="true" />{:else}<EyeOff size={15} aria-hidden="true" />{/if}
          </button>
          <button type="button" class="row" onclick={() => pick(r.global, r.key)} aria-current={isSel ? "true" : undefined}>
            <span class="lname">{layerName(r.l, names)}{#if !r.l.id}<span class="new">new</span>{/if}</span>
            <span class="lsrc">{sourceText(r.l.source, names)}</span>
          </button>
          {#if r.global}
            <span class="gtag">GLOBAL</span>
          {:else if !readonly}
            <span class="order">
              <button type="button" aria-label="Up" title="Move up (on top of the one above)" disabled={r.key >= layers.length - 1} onclick={() => moveLayer(r.key, 1)}><ChevronUp size={14} /></button>
              <button type="button" aria-label="Down" title="Move down" disabled={r.key <= 0} onclick={() => moveLayer(r.key, -1)}><ChevronDown size={14} /></button>
            </span>
          {/if}
          {#if n === gdraft.length - 1 && layers.length}<span class="divider" aria-hidden="true"></span>{/if}
        </li>
      {:else}
        <li class="none">No layers.</li>
      {/each}
    </ul>
    <div class="phead">
      {#if selected}
        <h2 class="label">{sel?.global ? "Global layer" : "Layer"} · {layerName(selected, names)}</h2>
        {#if !readonly}
          <Button size="sm" variant="ghost" icon={Trash} onclick={() => void removeSelected()}>Remove</Button>
        {/if}
      {:else}
        <h2 class="label">Properties</h2>
      {/if}
    </div>
    <div class="props-wrap">
      {#if selected}
        {#if sel?.global}<p class="gnote">A global layer is drawn over every scene: a change here shows in all of them.</p>{/if}
        <LayerProps
          layer={selected}
          global={!!sel?.global}
          editing={scene?.id ?? null}
          {readonly}
          canToggle={canToggle(!!sel?.global, selected)}
          {cameras}
          {inputs}
          {scenes}
          errors={errorsOf}
          onchange={update}
          onvisible={() => toggle(!!sel?.global, selected!)}
        />
      {:else}
        <p class="quiet">Pick a layer to change it.</p>
      {/if}
    </div>
  </aside>
</div>

<style>
  .editor {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
  }
  main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .sname {
    flex: 0 1 300px;
    min-width: 120px;
    width: auto;
    background: transparent !important;
    border-color: transparent !important;
    font-size: 19px !important;
    font-weight: 800;
  }
  .sname:disabled {
    color: var(--text) !important;
    opacity: 1;
  }
  .sname:hover:not(:disabled),
  .sname:focus {
    border-color: var(--line-strong) !important;
  }
  h1 {
    margin: 0;
    font-size: 19px;
    font-weight: 800;
  }
  .count {
    flex: none;
    color: var(--text-meta);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .head > :global(*) {
    flex-shrink: 0;
  }
  .head > .sname {
    flex-shrink: 1;
  }
  .count.full {
    color: var(--danger-text);
  }
  .spacer {
    flex: 1;
  }
  .safe {
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .note,
  .error {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--r);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .note {
    background: var(--surface-raised);
    border: 1px solid var(--line);
    color: var(--text-2);
  }
  .error {
    color: var(--danger-text);
    background: var(--danger-soft);
    border: 1px solid rgba(240, 107, 107, 0.4);
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 18px;
    container-type: size;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
  }
  .canvas {
    position: relative;
    flex: none;
    /* The largest box of the program's aspect that fits the stage. */
    width: min(100cqw, calc(100cqh * var(--ar)));
    aspect-ratio: var(--ar);
    background: #000;
    box-shadow: 0 0 0 1px var(--line);
    touch-action: none;
    outline: none;
  }
  .canvas:focus-visible {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .pv {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .pv.hidden {
    display: none;
  }
  .box {
    position: absolute;
    cursor: move;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.25);
  }
  .box.global {
    box-shadow: inset 0 0 0 1px rgba(255, 210, 120, 0.45);
  }
  .box.hidden-layer {
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.3);
    outline: 1px dashed rgba(255, 255, 255, 0.35);
  }
  .box.err {
    box-shadow: inset 0 0 0 2px var(--danger);
  }
  .fill {
    position: absolute;
    inset: 0;
  }
  .what {
    position: absolute;
    left: 6px;
    top: 5px;
    right: 6px;
    display: flex;
    align-items: center;
    gap: 5px;
    color: rgba(255, 255, 255, 0.85);
    font-size: 12px;
    font-weight: 600;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .box.sel {
    outline: 2px solid var(--accent-ring);
    outline-offset: 1px;
    z-index: 5;
  }
  .tag {
    position: absolute;
    left: -2px;
    bottom: calc(100% + 4px);
    padding: 1px 6px;
    border-radius: var(--r-xs);
    background: var(--accent);
    color: #fff;
    font-size: 11px;
    white-space: nowrap;
    pointer-events: none;
  }
  .handle {
    position: absolute;
    width: 11px;
    height: 11px;
    margin: -6px 0 0 -6px;
    border-radius: 3px;
    background: #fff;
    border: 2px solid var(--accent);
    box-sizing: border-box;
  }
  .handle.nw {
    left: 0;
    top: 0;
    cursor: nwse-resize;
  }
  .handle.n {
    left: 50%;
    top: 0;
    cursor: ns-resize;
  }
  .handle.ne {
    left: 100%;
    top: 0;
    cursor: nesw-resize;
  }
  .handle.e {
    left: 100%;
    top: 50%;
    cursor: ew-resize;
  }
  .handle.se {
    left: 100%;
    top: 100%;
    cursor: nwse-resize;
  }
  .handle.s {
    left: 50%;
    top: 100%;
    cursor: ns-resize;
  }
  .handle.sw {
    left: 0;
    top: 100%;
    cursor: nesw-resize;
  }
  .handle.w {
    left: 0;
    top: 50%;
    cursor: ew-resize;
  }
  .safe-area {
    position: absolute;
    outline: 1px dashed rgba(255, 255, 255, 0.35);
    pointer-events: none;
  }
  .empty {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--text-faint);
    pointer-events: none;
  }
  .hint {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-xs);
  }
  .side {
    flex: 0 0 clamp(300px, 24vw, 380px);
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--surface-panel);
    border-left: 1px solid var(--line);
  }
  .lhead,
  .phead {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    min-height: 44px;
    box-sizing: border-box;
    border-bottom: 1px solid var(--line);
  }
  .phead {
    border-top: 1px solid var(--line);
  }
  .label {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .add {
    position: relative;
  }
  .layers {
    flex: 0 1 auto;
    max-height: 38%;
    overflow-y: auto;
    margin: 0;
    padding: 6px;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .layers li {
    position: relative;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px;
    border-radius: var(--r);
    border: 1px solid transparent;
  }
  .layers li.sel {
    background: var(--accent-sel-2);
    border-color: var(--accent);
  }
  .layers li.err {
    border-color: var(--danger);
  }
  .layers li.none {
    color: var(--text-faint);
    padding: 8px;
  }
  .divider {
    position: absolute;
    left: 6px;
    right: 6px;
    bottom: -2px;
    border-bottom: 1px dashed var(--line-strong);
  }
  .eye,
  .order button {
    flex: none;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--text-2);
  }
  .eye:hover:not(:disabled),
  .order button:hover:not(:disabled) {
    background: var(--surface-raised);
    color: var(--text);
  }
  .eye:disabled,
  .order button:disabled {
    opacity: 0.35;
  }
  .eye[aria-pressed="true"] {
    color: var(--text-faint);
  }
  .row {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    padding: 4px 2px;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
  }
  .lname {
    display: flex;
    gap: 6px;
    align-items: center;
    max-width: 100%;
    font-weight: 600;
    font-size: var(--fs-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .new {
    padding: 0 4px;
    border-radius: var(--r-xs);
    background: var(--accent-sel);
    color: var(--accent-link);
    font-size: var(--fs-2xs);
    font-weight: 700;
  }
  .lsrc {
    max-width: 100%;
    color: var(--text-meta);
    font-size: var(--fs-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gtag {
    flex: none;
    padding: 1px 5px;
    border-radius: var(--r-xs);
    background: rgba(255, 210, 120, 0.14);
    color: #e9c980;
    font-size: var(--fs-2xs);
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  .order {
    display: flex;
  }
  .props-wrap {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px;
  }
  .gnote {
    margin: 0 0 10px;
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.45;
  }
  .quiet {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
</style>
