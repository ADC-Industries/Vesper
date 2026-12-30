<script lang="ts">
  // The left column (the owner's canvas): Rundown (RundownPanel) / Scenes over Layers. Scenes lists every scene
  // as a tile with its number (the 1–9 keys), its camera and the bus it is on; a click puts it
  // on preview, a double click on program; each has its live thumbnail (its multiview tile, as
  // in the Library) with its tally (red on program, green on preview, a camera's scene also
  // when its camera is in the scene there). Layers shows what program and preview hold.
  import type { RundownState, SwitcherStatus, TranseptCameraEntry, TranseptRundown, TranseptScene } from "$protocol";
  import Tabs from "@vesper/ui/Tabs.svelte";
  import Camera from "lucide-svelte/icons/camera";
  import Eye from "lucide-svelte/icons/eye";
  import EyeOff from "lucide-svelte/icons/eye-off";
  import * as act from "./actions";
  import RundownPanel from "./RundownPanel.svelte";
  import * as lib from "./libraryActions";
  import { layerName, sourceText, tileFor } from "./library";
  import { sceneLook } from "./sceneThumb";
  import Thumb from "./Thumb.svelte";
  import type { VideoClient } from "./videoClient.svelte";
  import { session } from "./session.svelte";
  import { sceneBus, sceneCamera, sceneName, sceneTally } from "./switcher";

  let {
    scenes,
    cameras,
    sw,
    enabled,
    why = null,
    rundowns,
    rundown,
    client = null,
  }: {
    scenes: TranseptScene[];
    cameras: TranseptCameraEntry[];
    sw: SwitcherStatus | undefined;
    enabled: boolean;
    /** Why nothing can be switched now. */
    why?: string | null;
    rundowns: TranseptRundown[];
    rundown: RundownState;
    /** The video client with the `inputs` stream, for the thumbnails. */
    client?: VideoClient | null;
  } = $props();

  // The Rundown tab first while a rundown is active.
  // svelte-ignore state_referenced_locally
  let tab = $state<"rundown" | "scenes">(rundown.rundown ? "rundown" : "scenes");
  let off = $derived(!enabled || !sw);

  const busLabel = { program: "PGM", preview: "PVW", both: "PGM · PVW" } as const;

  let inputs = $derived(session.transept?.inputs ?? []);
  let globals = $derived(session.transept?.globalLayers ?? []);
  let names = $derived({ cameras, inputs, scenes });
  let multiview = $derived(session.transept?.multiview ?? []);

  /** A scene's layers, top to bottom; each may be shown and hidden (a scene made here, a layer it has). */
  function layerRows(id: string | undefined): { key: number; name: string; src: string; visible: boolean; toggle: boolean }[] {
    const sc = scenes.find((s) => s.id === id);
    if (!sc) return [];
    return sc.layers
      .slice()
      .reverse()
      .map((l, i) => ({
        key: l.id ?? -i,
        name: layerName(l, names),
        src: l.source.kind === "camera" ? cameraSrc(l.source.camera) : sourceText(l.source, names),
        visible: l.visible ?? true,
        toggle: !sc.camera && !!l.id,
      }));
  }

  function cameraSrc(id: string): string {
    const cam = cameras.find((c) => c.id === id);
    return cam?.source ? `Camera · ${cam.source}` : "Camera · no picture source";
  }
</script>

<aside class="left" aria-label="Rundown and scenes">
  <div class="tabs">
    <Tabs
      label="Left panel"
      idPrefix="left"
      fill
      tabs={[
        { value: "rundown", label: "Rundown", badge: rundowns.find((r) => r.id === rundown.rundown)?.items.length || undefined },
        { value: "scenes", label: "Scenes", badge: scenes.length || undefined },
      ]}
      bind:value={tab}
    />
  </div>
  {#if tab === "rundown"}
    <div class="list" role="tabpanel" id="left-panel-rundown" aria-labelledby="left-tab-rundown">
      <RundownPanel {rundowns} rs={rundown} {scenes} {enabled} />
    </div>
  {:else}
    <div class="list" role="tabpanel" id="left-panel-scenes" aria-labelledby="left-tab-scenes">
      <div class="head"><h2 class="label">All scenes</h2></div>
      {#if scenes.length === 0}
        <p class="quiet">No scenes yet: every camera an admin adds in Config gets a scene.</p>
      {:else}
        <div class="scenes" data-testid="scenes">
          {#each scenes as sc, i (sc.id)}
            {@const bus = sceneBus(sc.id, sw)}
            {@const cam = sceneCamera(sc, cameras)}
            <button
              type="button"
              class="scene"
              class:pgm={bus === "program" || bus === "both"}
              class:pvw={bus === "preview"}
              disabled={off}
              title={why ? `${sc.name}: ${why.charAt(0).toLowerCase()}${why.slice(1)}` : `${sc.name}: click puts it on preview${i < 9 ? ` (${i + 1})` : ""}, double-click on program`}
              onclick={() => void act.toPreview(sc.id)}
              ondblclick={() => void act.toProgram(sc.id)}
            >
              <span class="thumb">
                <Thumb {client} tile={tileFor("scene", sc.id, multiview, sc)} label={sc.name} still={{ id: sc.id, look: sceneLook(sc, globals) }} tally={sceneTally(sc, sw)}>
                  <Camera size={14} strokeWidth={1.8} aria-hidden="true" />
                </Thumb>
                {#if i < 9}<span class="num">{i + 1}</span>{/if}
              </span>
              <span class="text">
                <span class="sname">{sc.name}</span>
                <span class="kind"><Camera size={12} strokeWidth={1.8} aria-hidden="true" />{cam ? (cam.source ? cam.source : "No picture source") : "Scene"}</span>
              </span>
              {#if bus}<span class="bus {bus}">{busLabel[bus]}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  <section class="layers" aria-label="Layers" data-testid="switcher-layers">
    <h2 class="label">Layers</h2>
    {#snippet rows(id: string | undefined, bus: "pgm" | "pvw")}
      {#each layerRows(id) as l (l.key)}
        <div class="layer" class:off={!l.visible}>
          {#if l.toggle}
            <button
              type="button"
              class="eye"
              disabled={!enabled}
              aria-label={l.visible ? `Hide ${l.name}` : `Show ${l.name}`}
              aria-pressed={!l.visible}
              title={l.visible ? "Hide it (fades)" : "Show it (fades)"}
              onclick={() => id && void lib.layerVisible(id, l.key, !l.visible)}
            >
              {#if l.visible}<Eye size={14} aria-hidden="true" />{:else}<EyeOff size={14} aria-hidden="true" />{/if}
            </button>
          {:else}
            <span class="dot {bus}" aria-hidden="true"></span>
          {/if}
          <span class="lt"><span>{l.name}</span><span class="src">{l.src}</span></span>
        </div>
      {/each}
    {/snippet}
    {#if globals.length}
      <div class="group" data-testid="global-layer-toggles">
        <div class="ghead"><span class="tag glb">GLOBAL</span><span class="gname">Over every scene</span></div>
        {#each globals.slice().reverse() as g (g.id)}
          {@const on = g.visible ?? true}
          <div class="layer" class:off={!on}>
            <button
              type="button"
              class="eye"
              disabled={!enabled}
              aria-label={on ? `Hide ${layerName(g, names)}` : `Show ${layerName(g, names)}`}
              aria-pressed={!on}
              title={on ? "Hide it in every scene (fades)" : "Show it in every scene (fades)"}
              onclick={() => g.id && void lib.globalVisible(g.id, !on)}
            >
              {#if on}<Eye size={14} aria-hidden="true" />{:else}<EyeOff size={14} aria-hidden="true" />{/if}
            </button>
            <span class="lt"><span>{layerName(g, names)}</span><span class="src">{sourceText(g.source, names)}</span></span>
          </div>
        {/each}
      </div>
    {/if}
    <div class="group">
      <div class="ghead"><span class="tag pgm">PROGRAM</span><span class="gname">{sceneName(scenes, sw?.program)}</span></div>
      {@render rows(sw?.program, "pgm")}
    </div>
    <div class="group">
      <div class="ghead"><span class="tag pvw">PREVIEW</span><span class="gname">{sceneName(scenes, sw?.preview)}</span></div>
      {#if sw?.preview && sw.preview === sw.program}
        <p class="quiet">Same scene as program.</p>
      {:else}
        {@render rows(sw?.preview, "pvw")}
      {/if}
    </div>
  </section>
</aside>

<style>
  .left {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--surface-panel);
    border-right: 1px solid var(--line);
  }
  .tabs {
    flex: none;
    padding: 8px 12px 0;
  }
  section,
  .list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    min-height: 0;
  }
  .list {
    flex: 1;
    overflow-y: auto;
  }
  .head {
    display: flex;
    align-items: center;
  }
  .label {
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .quiet {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  .scenes {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .scene {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 48px;
    padding: 5px 10px 5px 5px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-raised);
    color: var(--text);
    text-align: left;
    font: inherit;
    cursor: pointer;
  }
  .scene:hover:not(:disabled) {
    border-color: var(--line-hover);
  }
  .scene:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .scene.pgm {
    border-color: var(--danger);
    box-shadow: inset 3px 0 0 var(--danger);
  }
  .scene.pvw {
    border-color: var(--ok);
    box-shadow: inset 3px 0 0 var(--ok);
  }
  .thumb {
    position: relative;
    flex: none;
    width: 76px;
  }
  .num {
    position: absolute;
    left: 3px;
    top: 3px;
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    border-radius: var(--r-xs);
    background: rgba(0, 0, 0, 0.7);
    color: #fff;
    font-size: var(--fs-xs);
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .sname {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kind {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--text-label);
    font-size: var(--fs-xs);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .kind :global(svg) {
    flex: none;
  }
  .bus,
  .tag {
    flex: none;
    padding: 1px 6px;
    border-radius: var(--r-xs);
    color: #fff;
    font-size: var(--fs-2xs, 10px);
    font-weight: 800;
    letter-spacing: 0.06em;
  }
  .bus.program,
  .bus.both,
  .tag.pgm {
    background: #b8323a;
  }
  .bus.preview,
  .tag.pvw {
    background: #1e6b3a;
  }
  .layers {
    flex: none;
    max-height: 42%;
    overflow-y: auto;
    border-top: 1px solid var(--line);
    background: var(--surface-sunk);
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ghead {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .gname {
    font-weight: 600;
    font-size: var(--fs-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .layer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 6px;
    border-radius: var(--r-sm);
    background: var(--surface-panel);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .dot.pgm {
    background: var(--danger);
  }
  .dot.pvw {
    background: var(--ok);
  }
  .lt {
    display: flex;
    flex-direction: column;
    min-width: 0;
    font-size: var(--fs-sm);
  }
  .src {
    color: var(--text-label);
    font-size: var(--fs-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tag.glb {
    background: #5a4a1e;
  }
  .layer.off .lt {
    opacity: 0.5;
  }
  .eye {
    flex: none;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    margin: -2px -4px -2px -4px;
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
</style>
