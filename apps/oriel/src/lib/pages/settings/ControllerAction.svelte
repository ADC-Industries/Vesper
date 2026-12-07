<script lang="ts">
  // Settings ▸ Controllers: the editor of one Stream Deck key's or MIDI message's action (its
  // kind, what it names, and the key's label and colour).
  import { Button, ColorWell, Select } from "@vesper/ui";
  import {
    ACTION_KINDS,
    CLEAR_LAYERS,
    FADER_TARGETS,
    actionLabel,
    actionMissing,
    newAction,
    type ActionType,
    type Binding,
    type ControllerAction,
    type Docs,
    type NamedDoc,
  } from "../../controllers/mapping";

  let {
    binding,
    docs,
    deck = false,
    fader = false,
    pageCount = 1,
    onchange,
  }: {
    /** null: nothing assigned yet. */
    binding: Binding | null;
    docs: Docs;
    /** A Stream Deck key: page actions, label and colour. */
    deck?: boolean;
    /** A MIDI control change: level actions. */
    fader?: boolean;
    pageCount?: number;
    /** null: cleared. */
    onchange: (b: Binding | null) => void;
  } = $props();

  let kinds = $derived([
    ...(binding ? [] : [{ value: "" as const, label: "Nothing" }]),
    ...ACTION_KINDS.filter((k) => (!k.deck || deck) && (!k.fader || fader)).map((k) => ({ value: k.type as ActionType | "", label: k.label })),
  ]);
  let a = $derived(binding?.action ?? null);

  function setAction(next: ControllerAction) {
    onchange({ ...(binding ?? {}), action: next });
  }
  function setKind(t: ActionType | "") {
    if (!t) return onchange(null);
    setAction(newAction(t, docs));
  }
  function docOptions(list: NamedDoc[], id: string) {
    const opts = list.map((d) => ({ value: d.id, label: d.name }));
    if (id && !list.some((d) => d.id === id)) opts.unshift({ value: id, label: "(missing)" });
    if (!opts.length) opts.push({ value: "", label: "None in this collection" });
    return opts;
  }
  const TIMER_OPS = [
    { value: "toggle", label: "Start / stop" },
    { value: "start", label: "Start" },
    { value: "stop", label: "Stop" },
    { value: "reset", label: "Reset" },
  ];
  const SHOW_OPS = [
    { value: "toggle", label: "Show / hide" },
    { value: "show", label: "Show" },
    { value: "hide", label: "Hide" },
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

    {#if a?.type === "slide"}
      <label for="ca-slide">Slide number</label>
      <span class="pair">
        <input id="ca-slide" type="number" min="1" max="999" value={a.index + 1} onchange={(e) => setAction({ type: "slide", index: Math.max(0, Math.round(Number(e.currentTarget.value) || 1) - 1) })} />
        <span class="meta">of the live presentation (else the one open)</span>
      </span>
    {:else if a?.type === "section"}
      <label for="ca-section">Group name</label>
      <span class="pair">
        <input id="ca-section" type="text" value={a.name} onchange={(e) => setAction({ type: "section", name: e.currentTarget.value })} />
        <span class="meta">its first slide, in the live presentation</span>
      </span>
    {:else if a?.type === "macro" || a?.type === "look" || a?.type === "clearGroup" || a?.type === "prop"}
      {@const list = a.type === "macro" ? docs.macros : a.type === "look" ? docs.looks : a.type === "clearGroup" ? docs.clearGroups : docs.props}
      {@const t = a.type}
      <label for="ca-doc">{t === "macro" ? "Macro" : t === "look" ? "Look" : t === "clearGroup" ? "Clear group" : "Prop"}</label>
      <Select id="ca-doc" options={docOptions(list, a.id)} value={a.id} onchange={(id) => setAction({ type: t, id } as ControllerAction)} />
    {:else if a?.type === "timer"}
      {@const cur = a}
      <label for="ca-timer">Timer</label>
      <Select id="ca-timer" options={docOptions(docs.timers, a.id)} value={a.id} onchange={(id) => setAction({ ...cur, id })} />
      <label for="ca-timer-op">Does</label>
      <Select id="ca-timer-op" options={TIMER_OPS} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "message"}
      {@const cur = a}
      <label for="ca-message">Message</label>
      <Select id="ca-message" options={docOptions(docs.messages, a.id)} value={a.id} onchange={(id) => setAction({ ...cur, id })} />
      <label for="ca-message-op">Does</label>
      <Select id="ca-message-op" options={SHOW_OPS} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
    {:else if a?.type === "clearLayer"}
      <label for="ca-layer">Layer</label>
      <Select id="ca-layer" options={CLEAR_LAYERS} value={a.layer} onchange={(layer) => setAction({ type: "clearLayer", layer })} />
    {:else if a?.type === "playlistItem"}
      <label for="ca-dir">Goes to</label>
      <Select
        id="ca-dir"
        options={[
          { value: "next", label: "Next playlist item" },
          { value: "prev", label: "Previous playlist item" },
        ]}
        value={a.dir}
        onchange={(dir) => setAction({ type: "playlistItem", dir: dir as "next" | "prev" })}
      />
    {:else if a?.type === "stageMessage"}
      {@const cur = a}
      <label for="ca-stage-op">Does</label>
      <Select id="ca-stage-op" options={[SHOW_OPS[0]!, SHOW_OPS[1]!, { value: "hide", label: "Clear" }]} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op })} />
      {#if a.op !== "hide"}
        <label for="ca-stage-text">Text</label>
        <input id="ca-stage-text" type="text" value={a.text} placeholder="Wrap up" onchange={(e) => setAction({ ...cur, text: e.currentTarget.value })} />
      {/if}
    {:else if a?.type === "page"}
      {@const cur = a}
      <label for="ca-page-op">Does</label>
      <Select id="ca-page-op" options={PAGE_OPS} value={a.op} onchange={(op) => setAction({ ...cur, op: op as typeof cur.op, ...(op === "go" ? { page: cur.page ?? 0 } : {}) })} />
      {#if a.op === "go"}
        <label for="ca-page">Page</label>
        <Select id="ca-page" options={Array.from({ length: pageCount }, (_, i) => ({ value: String(i), label: `Page ${i + 1}` }))} value={String(a.page ?? 0)} onchange={(p) => setAction({ ...cur, page: Number(p) })} />
      {/if}
    {:else if a?.type === "volume"}
      <label for="ca-fader">Level</label>
      <Select id="ca-fader" options={FADER_TARGETS} value={a.target} onchange={(target) => setAction({ type: "volume", target })} />
    {/if}

    {#if binding && deck}
      <label for="ca-label">Label</label>
      <input id="ca-label" type="text" value={binding.label ?? ""} placeholder={actionLabel(binding.action, docs)} onchange={(e) => onchange({ ...binding, label: e.currentTarget.value.trim() || undefined })} />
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
  {#if binding && actionMissing(binding.action, docs)}<span class="err">What this names isn't in the active collection.</span>{/if}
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
  .pair input[type="number"] {
    width: 72px;
    min-height: 28px;
  }
  .pair input[type="text"] {
    width: 160px;
    min-height: 28px;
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
