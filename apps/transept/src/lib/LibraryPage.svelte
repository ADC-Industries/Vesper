<script lang="ts">
  // The Library page (the owner's TranseptScenes): Rundowns / Inputs / Scenes on the left, the
  // thing picked in the middle. Inputs: the list, the input picked (its picture, what shows
  // it, its title's live text) and the add / edit dialog. Scenes: the scenes with live
  // thumbnails (cut from the multiview where a tile shows them) in their switcher order (drag
  // to reorder), the global layers under them (eye: show or hide on air), and the scene editor.
  // Admins change things; operators show and hide layers and change titles' text.
  import { onMount } from "svelte";
  import GripVertical from "lucide-svelte/icons/grip-vertical";
  import Eye from "lucide-svelte/icons/eye";
  import EyeOff from "lucide-svelte/icons/eye-off";
  import ListVideo from "lucide-svelte/icons/list-video";
  import Plug from "lucide-svelte/icons/plug";
  import Camera from "lucide-svelte/icons/camera";
  import Tabs from "@vesper/ui/Tabs.svelte";
  import Button from "@vesper/ui/Button.svelte";
  import EmptyState from "@vesper/ui/EmptyState.svelte";
  import { SESSION_HEADER } from "@vesper/client";
  import type { SceneLayer, ScreenEntry, TranseptInputEntry, TranseptScene } from "$protocol";
  import * as lib from "./libraryActions";
  import { session } from "./session.svelte";
  import { toasts } from "./toasts.svelte";
  import { canOperate, sceneBus, sceneTally, tallyOf } from "./switcher";
  import { INPUT_KIND_LABEL, MAX_INPUTS, MAX_SCENES, layerName, libraryRights, moveItem, tileFor, uniqueName } from "./library";
  import { sceneLook } from "./sceneThumb";
  import { VideoClient } from "./videoClient.svelte";
  import { idnBackend } from "./mediaBackend";
  import { withSession } from "./video";
  import InputDialog from "./InputDialog.svelte";
  import InputIcon from "./InputIcon.svelte";
  import InputView from "./InputView.svelte";
  import RundownEditor from "./RundownEditor.svelte";
  import RundownList from "./RundownList.svelte";
  import SceneEditor from "./SceneEditor.svelte";
  import VerticalFraming from "./VerticalFraming.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import SceneMini from "./SceneMini.svelte";
  import Thumb from "./Thumb.svelte";
  import { unsaved } from "./unsaved.svelte";

  type Tab = "rundowns" | "inputs" | "scenes";

  let t = $derived(session.transept);
  let scenes = $derived(t?.scenes ?? []);
  let cameras = $derived(t?.cameras ?? []);
  let inputs = $derived(t?.inputs ?? []);
  let globals = $derived(t?.globalLayers ?? []);
  let multiview = $derived(t?.multiview ?? []);
  let sw = $derived(t?.switcher);
  let rights = $derived(libraryRights(session.role));
  let aspect = $derived.by(() => {
    const [w, h] = (t?.runningFormat ?? t?.format)?.resolution.split("x").map(Number) ?? [16, 9];
    return w && h ? w / h : 16 / 9;
  });

  let tab = $state<Tab>(session.libraryTab);
  $effect(() => void (session.libraryTab = tab));
  /** The scene picked ("globals": the global layers alone). */
  let sceneId = $state<string | null>(session.libraryScene);
  $effect(() => void (session.libraryScene = sceneId));
  let inputId = $state<string | null>(null);
  let scene = $derived(sceneId && sceneId !== "globals" ? (scenes.find((s) => s.id === sceneId) ?? null) : null);
  let input = $derived(inputs.find((i) => i.id === inputId) ?? inputs[0] ?? null);
  /** The scene editor's framing: the program's, or the vertical version's (while it is on). */
  let framing = $state<"main" | "vertical">("main");
  let canFrameVertical = $derived(!!scene && !!t?.vertical?.enabled);

  // The first scene made here (else the first) when none is picked, or the one picked went.
  $effect(() => {
    if (sceneId === "globals") return;
    if (!scene && scenes.length) sceneId = (scenes.find((s) => !s.camera) ?? scenes[0])!.id;
  });

  let dialog = $state<{ input: TranseptInputEntry | null; titleOnly?: boolean } | null>(null);
  let screens = $state.raw<ScreenEntry[]>([]);
  let video = $state.raw<VideoClient | null>(null);

  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    void conn.rest.screenEntries().then((s) => (screens = s), () => {});
    if (!session.server?.capabilities.includes("transeptVideo")) return;
    const url = () => withSession(conn.rest.url("/transept/video", {}, true), conn.rest.sessionHeader()[SESSION_HEADER]);
    const c = new VideoClient(url, ["inputs", "preview"], idnBackend(session.server?.capabilities));
    video = c;
    c.start();
    return () => c.stop();
  });

  // The server closes the video for a lost role (sign-out, set to viewer): open it again when
  // this window may operate again.
  $effect(() => {
    if (canOperate(session.role)) video?.resume();
  });

  /** Another tab or scene: the editor's unsaved changes are asked about first. */
  function pickTab(v: Tab) {
    if (v !== tab) unsaved.leave(() => (tab = v));
  }
  function pickScene(id: string) {
    if (id !== sceneId) unsaved.leave(() => (sceneId = id));
  }

  async function newScene() {
    if (unsaved.pending) return unsaved.leave(() => void newScene());
    try {
      const s = await lib.saveScene(null, { name: uniqueName("New scene", scenes.map((x) => x.name)), layers: [] });
      sceneId = s.id;
    } catch (e) {
      toasts.error("Couldn't make a scene", e);
    }
  }

  // ---- drag to reorder (operators and admins); Alt+↑/↓ on a focused scene does the same
  let dragId = $state<string | null>(null);
  let overId = $state<string | null>(null);

  function drop(target: string) {
    const from = scenes.findIndex((s) => s.id === dragId);
    const to = scenes.findIndex((s) => s.id === target);
    dragId = overId = null;
    if (from < 0 || to < 0 || from === to) return;
    void lib.orderScenes(moveItem(scenes, from, to).map((s) => s.id));
  }

  function sceneKey(e: KeyboardEvent, i: number) {
    if (!rights.scenes || !e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const to = i + (e.key === "ArrowUp" ? -1 : 1);
    if (to < 0 || to >= scenes.length) return;
    void lib.orderScenes(moveItem(scenes, i, to).map((s) => s.id));
  }

  const busLabel = { program: "PGM", preview: "PVW", both: "PGM · PVW" } as const;
  const names = $derived({ cameras, inputs, scenes });

  function globalKind(g: SceneLayer): string {
    const src = g.source;
    if (src.kind === "input") {
      const i = inputs.find((x) => x.id === src.input);
      return i ? INPUT_KIND_LABEL[i.source.kind] : "Input";
    }
    return src.kind === "camera" ? "Camera" : "Colour";
  }

  function sceneSub(s: TranseptScene): string {
    if (s.camera) return "Camera";
    return `${s.layers.length} ${s.layers.length === 1 ? "layer" : "layers"}`;
  }
</script>

<section class="library" aria-label="Library" data-testid="page-library">
  <aside class="left" aria-label="Library lists">
    <div class="tabs">
      <Tabs
        label="Library"
        idPrefix="lib"
        fill
        tabs={[
          { value: "rundowns", label: "Rundowns" },
          { value: "inputs", label: "Inputs", badge: inputs.length || undefined },
          { value: "scenes", label: "Scenes", badge: scenes.length || undefined },
        ]}
        value={tab}
        onchange={pickTab}
      />
    </div>

    {#if tab === "rundowns"}
      <div class="list" role="tabpanel" id="lib-panel-rundowns" aria-labelledby="lib-tab-rundowns">
        <RundownList />
        <p class="foot">A rundown is the running order for one service: each item uses one of your scenes, and the switcher steps through it one item at a time.</p>
      </div>
    {:else if tab === "inputs"}
      <div class="lhead">
        <h2 class="label">Inputs</h2>
        {#if rights.edit}<Button size="sm" disabled={inputs.length >= MAX_INPUTS} onclick={() => (dialog = { input: null })}>+ Add input</Button>
        {:else if rights.scenes}<Button size="sm" disabled={inputs.length >= MAX_INPUTS} onclick={() => (dialog = { input: null, titleOnly: true })}>+ Add title</Button>{/if}
      </div>
      <div class="list" role="tabpanel" id="lib-panel-inputs" aria-labelledby="lib-tab-inputs" data-testid="input-list">
        {#each inputs as i (i.id)}
          <button type="button" class="item" class:on={input?.id === i.id} aria-current={input?.id === i.id ? "true" : undefined} onclick={() => (inputId = i.id)}>
            <span class="ithumb">
              <Thumb client={video} tile={tileFor("input", i.id, multiview)} label={i.name} tally={tallyOf([i.id], sw)}>
                {#if i.source.kind === "colour"}<span class="sw" style:background={i.source.colour}></span>{:else}<InputIcon kind={i.source.kind} size={18} />{/if}
              </Thumb>
            </span>
            <span class="itext">
              <span class="iname">{i.name}</span>
              <span class="ikind"><span class="dot" class:bad={!!i.problem} aria-hidden="true"></span>{INPUT_KIND_LABEL[i.source.kind]}</span>
            </span>
          </button>
        {:else}
          <p class="quiet pad">No inputs yet. {rights.edit ? "Add a network source, a still, a colour, a Vesper screen, a title or a camera preset." : rights.scenes ? "Add a title; an admin adds the other kinds." : "An admin adds them."}</p>
        {/each}
      </div>
      <p class="foot">Inputs are what scenes are built from besides the cameras (those are in Config ▸ Cameras).</p>
    {:else}
      <div class="lhead">
        <h2 class="label">Scenes</h2>
        {#if rights.scenes}<Button size="sm" disabled={scenes.length >= MAX_SCENES} onclick={() => void newScene()}>+ New</Button>{/if}
      </div>
      <div class="list" role="tabpanel" id="lib-panel-scenes" aria-labelledby="lib-tab-scenes" data-testid="scene-list">
        {#each scenes as s, i (s.id)}
          {@const bus = sceneBus(s.id, sw)}
          <div
            class="scene"
            class:on={scene?.id === s.id}
            class:over={overId === s.id && dragId !== s.id}
            class:dragging={dragId === s.id}
            draggable={rights.scenes}
            role="listitem"
            ondragstart={(e) => {
              dragId = s.id;
              e.dataTransfer?.setData("text/plain", s.id);
            }}
            ondragover={(e) => {
              if (!dragId) return;
              e.preventDefault();
              overId = s.id;
            }}
            ondragleave={() => overId === s.id && (overId = null)}
            ondrop={(e) => {
              e.preventDefault();
              drop(s.id);
            }}
            ondragend={() => (dragId = overId = null)}
          >
            <button type="button" class="sbtn" aria-current={scene?.id === s.id ? "true" : undefined} title={rights.scenes ? "Drag to reorder (Alt+↑/↓)" : s.name} onclick={() => pickScene(s.id)} onkeydown={(e) => sceneKey(e, i)}>
              <Thumb client={video} tile={tileFor("scene", s.id, multiview, s)} label={s.name} still={{ id: s.id, look: sceneLook(s, globals) }} tally={sceneTally(s, sw)}>
                <SceneMini layers={s.layers} globals={s.camera ? [] : globals} {inputs} />
              </Thumb>
              <span class="srow">
                {#if rights.scenes}<GripVertical size={14} class="grip" aria-hidden="true" />{/if}
                <span class="num">{i < 9 ? i + 1 : ""}</span>
                <span class="sname">{s.name}</span>
                {#if bus}<span class="bus {bus}">{busLabel[bus]}</span>{/if}
                {#if s.problem}
                  <span class="ssub missing" title={s.problem}>Input missing</span>
                {:else}
                  <span class="ssub">{#if s.camera}<Camera size={12} aria-hidden="true" />{/if}{sceneSub(s)}</span>
                {/if}
              </span>
            </button>
          </div>
        {/each}
      </div>
      <div class="globals" aria-label="Global layers" data-testid="global-layers">
        <div class="ghead">
          <h2 class="label">Global layers</h2>
          <Button size="sm" variant={sceneId === "globals" ? "primary" : "secondary"} onclick={() => pickScene("globals")}>{rights.edit ? "Edit" : "Open"}</Button>
        </div>
        {#each globals.slice().reverse() as g (g.id)}
          <div class="grow">
            <button
              type="button"
              class="eye"
              disabled={!rights.live}
              aria-label={(g.visible ?? true) ? `Hide ${layerName(g, names)}` : `Show ${layerName(g, names)}`}
              aria-pressed={!(g.visible ?? true)}
              title={rights.live ? "Show or hide it in every scene, on air (fades)" : "Operators and admins show and hide layers"}
              onclick={() => g.id && void lib.globalVisible(g.id, !(g.visible ?? true))}
            >
              {#if g.visible ?? true}<Eye size={15} aria-hidden="true" />{:else}<EyeOff size={15} aria-hidden="true" />{/if}
            </button>
            <span class="gname">{layerName(g, names)}</span>
            <span class="gsrc">{globalKind(g)}</span>
          </div>
        {:else}
          <p class="quiet">None. A global layer (a logo, a title) is drawn over every scene.</p>
        {/each}
      </div>
    {/if}
  </aside>

  {#if tab === "rundowns"}
    <RundownEditor />
  {:else if tab === "inputs"}
    {#if input}
      <InputView
        {input}
        {inputs}
        {cameras}
        {scenes}
        {globals}
        {multiview}
        {screens}
        client={video}
        {rights}
        onedit={() => (dialog = { input })}
        onremoved={() => (inputId = null)}
        onopenscene={(id) => ((tab = "scenes"), (sceneId = id))}
      />
    {:else}
      <div class="centre">
        <EmptyState icon={Plug} title="No inputs yet">
          {rights.edit ? "Add one on the left: a network source, a still, a colour, a Vesper screen, a title or a camera preset." : rights.scenes ? "Add a title on the left; an admin adds the other kinds." : "An admin adds inputs."}
        </EmptyState>
      </div>
    {/if}
  {:else if scene || sceneId === "globals"}
    <div class="edit-wrap">
    {#if canFrameVertical}
      <div class="framing" data-testid="framing-switch">
        <Segmented
          label="Framing"
          size="sm"
          options={[
            { value: "main", label: "Main", title: "The scene as the program shows it" },
            { value: "vertical", label: "Vertical", title: "The scene in the vertical version (9:16)" },
          ]}
          value={framing}
          onchange={(v) => (framing = v)}
        />
      </div>
    {/if}
    {#if canFrameVertical && framing === "vertical" && scene}
      {#key sceneId}
        <VerticalFraming {scene} {scenes} {cameras} {inputs} {rights} resolution={t?.runningFormat?.resolution ?? t?.format?.resolution ?? "1920x1080"} follows={(t?.vertical?.mode ?? "follow") === "follow"} />
      {/key}
    {:else}
    {#key sceneId}
      <SceneEditor
        {scene}
        {scenes}
        {cameras}
        {inputs}
        {globals}
        {sw}
        client={video}
        {rights}
        {aspect}
        onduplicated={(s) => pickScene(s.id)}
        ondeleted={() => (sceneId = null)}
      />
    {/key}
    {/if}
    </div>
  {:else}
    <div class="centre">
      <EmptyState icon={ListVideo} title="No scenes yet">Every camera added in Config gets a scene; operators and admins make more here.</EmptyState>
    </div>
  {/if}
</section>

{#if dialog}
  <InputDialog
    input={dialog.input}
    titleOnly={dialog.titleOnly}
    {inputs}
    {cameras}
    onclose={() => (dialog = null)}
    onsaved={(i) => {
      dialog = null;
      inputId = i.id;
    }}
  />
{/if}

<style>
  .edit-wrap {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .edit-wrap > :global(*:last-child) {
    flex: 1;
    min-height: 0;
  }
  .framing {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 16px 0;
  }
  .library {
    flex: 1;
    min-height: 0;
    display: flex;
    background: var(--surface-app);
  }
  .left {
    flex: 0 0 clamp(240px, 17vw, 300px);
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--surface-panel);
    border-right: 1px solid var(--line);
  }
  .tabs {
    flex: none;
    padding: 0 8px;
    border-bottom: 1px solid var(--line);
  }
  .lhead,
  .ghead {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px 6px;
  }
  .label {
    flex: 1;
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 8px 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .foot {
    flex: none;
    margin: 0;
    padding: 10px 12px;
    border-top: 1px solid var(--line);
    color: var(--text-meta);
    font-size: var(--fs-xs);
    line-height: 1.45;
  }
  .list .foot {
    border-top: 0;
    padding: 12px 4px;
  }
  .item,
  .sbtn {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 6px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
    text-align: left;
  }
  .item.on,
  .scene.on .sbtn {
    border-color: var(--accent);
    background: var(--accent-sel-2);
  }
  .ithumb {
    flex: none;
    width: 64px;
  }
  .ithumb :global(.neutral) {
    color: var(--text-2);
  }
  .sw {
    position: absolute;
    inset: 0;
  }
  .itext {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .iname,
  .sname {
    font-weight: 700;
    font-size: var(--fs-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ikind {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ok);
  }
  .dot.bad {
    background: var(--warn, #e0a33a);
  }
  .scene.over .sbtn {
    box-shadow: 0 -3px 0 0 var(--accent);
  }
  .scene.dragging {
    opacity: 0.5;
  }
  .sbtn {
    flex-direction: column;
    align-items: stretch;
    gap: 5px;
  }
  .srow {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .srow :global(.grip) {
    flex: none;
    color: var(--text-faint);
    cursor: grab;
  }
  .num {
    flex: none;
    min-width: 14px;
    color: var(--text-meta);
    font-size: var(--fs-xs);
    font-weight: 700;
  }
  .sname {
    flex: 1;
    min-width: 0;
  }
  .ssub {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  /* A scene from the collection showing an input this box doesn't have. */
  .ssub.missing {
    color: var(--warn, #e0a33a);
  }
  .bus {
    flex: none;
    padding: 0 5px;
    border-radius: var(--r-xs);
    font-size: var(--fs-2xs);
    font-weight: 800;
  }
  .bus.program,
  .bus.both {
    background: var(--live);
    color: var(--live-ink);
  }
  .bus.preview {
    background: var(--ok);
    color: #0b1a10;
  }
  .globals {
    flex: none;
    max-height: 40%;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 8px 10px;
    border-top: 1px solid var(--line);
  }
  .ghead {
    padding: 8px 4px 4px;
  }
  .grow {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 4px;
    border-radius: var(--r);
  }
  .eye {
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
  .eye:hover:not(:disabled) {
    background: var(--surface-raised);
    color: var(--text);
  }
  .eye:disabled {
    opacity: 0.4;
  }
  .eye[aria-pressed="true"] {
    color: var(--text-faint);
  }
  .gname {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-sm);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gsrc {
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .quiet {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .quiet.pad {
    padding: 8px 4px;
  }
  .centre {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 24px;
  }
</style>
