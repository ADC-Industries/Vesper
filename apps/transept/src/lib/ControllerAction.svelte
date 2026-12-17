<script lang="ts">
  // Settings ▸ Controllers: the editor of one Stream Deck key's or MIDI pad's switcher action
  // (its kind, what it names, and the key's label and colour), Oriel's editor for Transept's
  // actions.
  import { Button, ColorWell, Select } from "@vesper/ui";
  import { ACTION_KINDS, actionLabel, actionMissing, needsHold, newAction, type ActionType, type Binding, type TranseptAction, type World } from "./controllerActions";
  import { presetLabel } from "./switcher";

  let {
    binding,
    world,
    deck = false,
    pageCount = 1,
    onchange,
  }: {
    /** null: nothing assigned yet. */
    binding: Binding | null;
    world: World;
    /** A Stream Deck key: page actions, label and colour. */
    deck?: boolean;
    pageCount?: number;
    /** null: cleared. */
    onchange: (b: Binding | null) => void;
  } = $props();

  let kinds = $derived([
    ...(binding ? [] : [{ value: "" as const, label: "Nothing" }]),
    ...ACTION_KINDS.filter((k) => !k.deck || deck).map((k) => ({ value: k.type as ActionType | "", label: k.label })),
  ]);
  let a = $derived(binding?.action ?? null);
  let st = $derived(world.status);

  function setAction(next: TranseptAction) {
    onchange({ ...(binding ?? {}), action: next });
  }
  function setKind(t: ActionType | "") {
    if (!t) return onchange(null);
    setAction(newAction(t, world));
  }
  function withMissing(opts: { value: string; label: string }[], id: string, none: string) {
    if (id && !opts.some((o) => o.value === id)) opts.unshift({ value: id, label: "(removed)" });
    if (!opts.length) opts.push({ value: "", label: none });
    return opts;
  }
  let sceneOptions = $derived((st?.scenes ?? []).map((s) => ({ value: s.id, label: s.name })));
  let inputOptions = $derived(
    Array.from({ length: Math.max(9, st?.scenes.length ?? 0) }, (_, i) => ({ value: String(i), label: `Input ${i + 1}${st?.scenes[i] ? ` · ${st.scenes[i]!.name}` : ""}` })),
  );
  let cameraOptions = $derived([{ value: "", label: "The camera on preview" }, ...(st?.cameras ?? []).map((c) => ({ value: c.id, label: c.name }))]);
  function presetOptions(camera: string | null) {
    const cam = st?.cameras.find((c) => c.id === camera);
    return Array.from({ length: 16 }, (_, i) => {
      const p = cam?.presets.find((x) => x.number === i + 1);
      return { value: String(i + 1), label: p ? `${i + 1} · ${presetLabel(p)}` : `Preset ${i + 1}` };
    });
  }
  let layerOptions = $derived((st?.globalLayers ?? []).map((l) => ({ value: String(l.id ?? 0), label: l.name?.trim() || `Layer ${l.id}` })));
  const START_STOP = [
    { value: "toggle", label: "Start / stop" },
    { value: "start", label: "Start" },
    { value: "stop", label: "Stop" },
  ];
  const LIVE_OPS = [
    { value: "toggle", label: "Go live / stop" },
    { value: "start", label: "Go live" },
    { value: "stop", label: "Stop the stream" },
  ];
  const ON_OFF = [
    { value: "toggle", label: "On / off" },
    { value: "on", label: "On" },
    { value: "off", label: "Off" },
  ];
  const SHOW_HIDE = [
    { value: "toggle", label: "Show / hide" },
    { value: "on", label: "Show" },
    { value: "off", label: "Hide" },
  ];
  const PAGE_OPS = [
    { value: "next", label: "Next page" },
    { value: "prev", label: "Previous page" },
    { value: "go", label: "Go to page" },
  ];
  const SWATCHES = ["#c0392b", "#d9822b", "#c9a227", "#2e8b57", "#1f7a8c", "#3559c7", "#7d4cc2", "#5a5f6b"];
</script>

<div class="ed" data-testid="controller-action">
  <div class="grid">
    <label for="ca-kind">Action</label>
    <Select id="ca-kind" options={kinds} value={a?.type ?? ""} onchange={setKind} />

    {#if a?.type === "previewInput"}
      <label for="ca-input">Input</label>
      <span class="pair">
        <Select id="ca-input" options={inputOptions} value={String(a.index)} onchange={(v) => setAction({ type: "previewInput", index: Number(v) })} />
        <span class="meta">the Nth scene, as the keys 1–9</span>
      </span>
    {:else if a?.type === "scenePreview"}
      <label for="ca-scene">Scene</label>
      <Select id="ca-scene" options={withMissing([...sceneOptions], a.scene, "No scenes yet")} value={a.scene} onchange={(scene) => setAction({ type: "scenePreview", scene })} />
    {:else if a?.type === "preset"}
      {@const cur = a}
      <label for="ca-camera">Camera</label>
      <Select id="ca-camera" options={withMissing([...cameraOptions], a.camera ?? "", "")} value={a.camera ?? ""} onchange={(c) => setAction({ ...cur, camera: c || null })} />
      <label for="ca-preset">Preset</label>
      <Select id="ca-preset" options={presetOptions(a.camera)} value={String(a.number)} onchange={(n) => setAction({ ...cur, number: Number(n) })} />
    {:else if a?.type === "live"}
      {@const cur = a}
      <label for="ca-live-op">Does</label>
      <Select id="ca-live-op" options={LIVE_OPS} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "record"}
      {@const cur = a}
      <label for="ca-rec-op">Does</label>
      <Select id="ca-rec-op" options={START_STOP} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "captions"}
      {@const cur = a}
      <label for="ca-cc-op">Does</label>
      <Select id="ca-cc-op" options={ON_OFF} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "globalLayer"}
      {@const cur = a}
      <label for="ca-layer">Global layer</label>
      <Select id="ca-layer" options={withMissing([...layerOptions], String(a.id), "No global layers yet")} value={String(a.id)} onchange={(id) => setAction({ ...cur, id: Number(id) })} />
      <label for="ca-layer-op">Does</label>
      <Select id="ca-layer-op" options={SHOW_HIDE} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "page"}
      {@const cur = a}
      <label for="ca-page-op">Does</label>
      <Select id="ca-page-op" options={PAGE_OPS} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op, ...(op === "go" ? { page: cur.page ?? 0 } : {}) })} />
      {#if a.op === "go"}
        <label for="ca-page">Page</label>
        <Select id="ca-page" options={Array.from({ length: pageCount }, (_, i) => ({ value: String(i), label: `Page ${i + 1}` }))} value={String(a.page ?? 0)} onchange={(p) => setAction({ ...cur, page: Number(p) })} />
      {/if}
    {/if}

    {#if binding && deck}
      <label for="ca-label">Label</label>
      <input id="ca-label" type="text" value={binding.label ?? ""} placeholder={actionLabel(binding.action, world)} onchange={(e) => onchange({ ...binding, label: e.currentTarget.value.trim() || undefined })} />
      <span class="lab">Colour</span>
      <span class="swatches">
        <button type="button" class="sw none" class:cur={!binding.color} title="No colour" aria-label="No colour" onclick={() => onchange({ ...binding, color: undefined })}></button>
        {#each SWATCHES as c (c)}
          <button type="button" class="sw" class:cur={binding.color === c} style:background={c} title={c} aria-label={`Colour ${c}`} onclick={() => onchange({ ...binding, color: c })}></button>
        {/each}
        <ColorWell label="Another colour" value={binding.color ?? "#3559c7"} onchange={(c) => onchange({ ...binding, color: c })} />
      </span>
    {/if}
  </div>
  {#if binding && needsHold(binding.action)}<span class="meta" data-testid="controller-hold">Hold the key or pad for half a second: letting go sooner does nothing (a pad sending program changes can't hold).</span>{/if}
  {#if binding && (binding.action.type === "previewInput" || binding.action.type === "scenePreview")}<span class="meta">The key shows tally: red on program, green on preview.</span>{/if}
  {#if binding && actionMissing(binding.action, world)}<span class="err">What this names was removed.</span>{/if}
  {#if binding}<div class="row"><Button size="sm" variant="danger" onclick={() => onchange(null)}>Clear</Button></div>{/if}
</div>

<style>
  .ed {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .grid {
    display: grid;
    grid-template-columns: 120px minmax(0, 360px);
    gap: 8px 12px;
    align-items: center;
  }
  .grid > label,
  .lab {
    color: var(--text-label);
  }
  .grid input[type="text"] {
    min-height: 28px;
  }
  .pair {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pair .meta {
    white-space: nowrap;
  }
  .swatches {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .sw {
    width: 22px;
    height: 22px;
    padding: 0;
    border-radius: var(--r-xs);
    border: 1px solid var(--line-strong);
    cursor: pointer;
  }
  .sw.none {
    background: linear-gradient(135deg, transparent 45%, var(--danger) 45% 55%, transparent 55%), var(--surface-sunk);
  }
  .sw.cur {
    outline: 2px solid var(--accent-ring);
    outline-offset: 1px;
  }
  .row {
    display: flex;
    gap: 8px;
  }
  .meta {
    color: var(--text-meta);
  }
  .err {
    color: var(--danger-text);
  }
</style>
