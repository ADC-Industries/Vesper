<script lang="ts">
  // The bottom bin's Macros tab: the macro collections on the left (All Macros, then each
  // collection), the view's macros as a grid of buttons (colour, icon, name) — a click runs one,
  // a right-click opens its menu (ProPresenter's: Add To, Move To, Rename, Change Color, Change
  // Icon, Trigger on Startup, Add Action, Add Media Action, Cut / Copy / Paste / Duplicate /
  // Delete) — and the macro being edited on the right: its name, colour, icon, Trigger on
  // Startup and its actions (the action editor slides use too, ActionList).
  // Every change is saved at once (`/macros`, with the macro's revision). Logic: ./macros.
  import ArrowLeft from "lucide-svelte/icons/arrow-left";
  import ArrowRight from "lucide-svelte/icons/arrow-right";
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import X from "lucide-svelte/icons/x";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import { tick } from "svelte";
  import type { ActionKind, Color, MacroEntry, SlideAction } from "$protocol";
  import type { Connection } from "../../server";
  import { withoutRevision } from "../../server/rest";
  import { session } from "../../state/session.svelte";
  import { shell } from "../../state/shell.svelte";
  import { cssColor } from "../../model";
  import { Button, EmptyState, Switch } from "../../ui";
  import type { MenuItem } from "../../shell/menu";
  import { uuid } from "../../edit/ids";
  import { actionMenu, KIND_LABELS, makeAction } from "../../edit/actions";
  import { currentChoices, wantChoices } from "../../edit/actionChoices.svelte";
  import ActionList from "../../components/ActionList.svelte";
  import MacroIcon from "../../components/MacroIcon.svelte";
  import MediaPicker from "../editor/MediaPicker.svelte";
  import {
    addedTo,
    ALL,
    collectionsOf,
    copyName,
    copyOf,
    freeName,
    inView,
    isIn,
    MACRO_COLORS,
    MACRO_ICONS,
    macroKey,
    macroMenu,
    mediaActionKind,
    movedKey,
    movedTo,
    removedFrom,
    renamedIn,
    sameColor,
  } from "./macros";

  let { conn }: { conn: Connection } = $props();

  $effect(() => wantChoices());

  let macros = $derived(session.macros as MacroEntry[]);
  let collections = $derived(collectionsOf(macros));
  let view = $state(ALL);
  // A collection that empties (its last macro moved out) is gone: back to All Macros.
  let viewName = $derived(view === ALL || collections.some((c) => c.name.toLowerCase() === view.toLowerCase()) ? view : ALL);
  let shown = $derived(inView(macros, viewName));
  let selectedId = $state<string | null>(null);
  let editingId = $state<string | null>(null);
  let editing = $derived(macros.find((m) => m.id === editingId) ?? null);
  let busy = $state(false);
  let picking = $state<string | null>(null);
  let open = $state<string | null>(null);
  let iconsOpen = $state(false);
  let list = $state<ReturnType<typeof ActionList> | null>(null);

  /** What Cut / Copy put away (a cut macro comes back with its ID). */
  let clip = $state.raw<{ macro: MacroEntry; cut: boolean } | null>(null);

  async function reload() {
    try {
      session.macros = await conn.rest.macros();
    } catch {
      /* the next documentChanged brings them */
    }
  }

  async function guard(what: string, fn: () => Promise<unknown>): Promise<boolean> {
    busy = true;
    try {
      await fn();
      return true;
    } catch (e) {
      conn.pushNotice("error", `${what} failed: ${e instanceof Error ? e.message : String(e)}`);
      return false;
    } finally {
      await reload();
      busy = false;
    }
  }

  /** The latest copy of macro `id` (its revision changes with every save). */
  const latest = (id: string) => (session.macros as MacroEntry[]).find((m) => m.id === id) ?? null;

  /** Saves `patch` onto macro `id`; `drop` removes optional fields (no colour, no icon). */
  function save(id: string, patch: Partial<MacroEntry>, what = "Saving the macro", drop: ("color" | "icon")[] = []) {
    const m = latest(id);
    if (!m) return Promise.resolve(false);
    const doc = { ...withoutRevision(m), ...patch } as Record<string, unknown>;
    for (const k of drop) delete doc[k];
    return guard(what, () => conn.rest.updateMacro(doc as unknown as Parameters<typeof conn.rest.updateMacro>[0], m.revision));
  }

  async function create() {
    await guard("Making a macro", async () => {
      const e = await conn.rest.createMacro({ name: freeName(macros), ...(viewName !== ALL ? { collections: [viewName] } : {}) });
      selectedId = e.id;
      editingId = e.id;
    });
  }

  function run(m: MacroEntry) {
    selectedId = m.id;
    void session.run({ type: "triggerMacro", macro: m.id });
  }

  async function rename(m: MacroEntry) {
    const n = (await shell.askText("Rename Macro", m.name ?? "", "Rename"))?.trim();
    if (n && n !== m.name) await save(m.id, { name: n }, "Renaming");
  }

  async function newCollection(m: MacroEntry, move: boolean) {
    const n = (await shell.askText("New Collection", "", "Add"))?.trim();
    if (!n) return;
    await save(m.id, { collections: move ? movedTo(m, n, viewName) : addedTo(m, n) }, move ? "Moving" : "Adding");
    if (move) view = n;
  }

  async function addAction(id: string, kind: ActionKind): Promise<boolean> {
    const m = latest(id);
    if (!m) return false;
    const a = makeAction(uuid(), kind);
    const ok = await save(id, { actions: [...(m.actions ?? []), a] }, `Add ${KIND_LABELS[kind.type]} Action`);
    if (ok && editingId === id) open = a.id;
    return ok;
  }

  async function paste() {
    if (!clip) return;
    const src = clip.macro;
    const cut = clip.cut;
    const into = viewName === ALL ? (src.collections ?? []) : addedTo(src, viewName);
    await guard("Paste", async () => {
      const e = await conn.rest.createMacro(copyOf(src, uuid, { keepId: cut && !latest(src.id), name: cut ? src.name : copyName(src.name ?? "Macro", macros), collections: into }));
      selectedId = e.id;
    });
    if (cut) clip = { macro: src, cut: false };
  }

  async function duplicate(m: MacroEntry) {
    await guard("Duplicate", async () => {
      const e = await conn.rest.createMacro(copyOf(m, uuid, { name: copyName(m.name ?? "Macro", macros) }));
      selectedId = e.id;
    });
  }

  async function remove(m: MacroEntry, ask = true) {
    if (ask && !(await shell.confirm("Delete Macro", `Delete “${m.name || "Macro"}”? Slide actions that run it will do nothing.`))) return false;
    const ok = await guard("Delete", () => conn.rest.deleteMacro(m.id, m.revision));
    if (editingId === m.id) editingId = null;
    return ok;
  }

  async function cut(m: MacroEntry) {
    clip = { macro: m, cut: true };
    await remove(m, false);
  }

  function edit(m: MacroEntry, then?: "palette" | "icon") {
    selectedId = m.id;
    editingId = m.id;
    if (then === "palette") void tick().then(() => list?.openPalette());
    if (then === "icon") iconsOpen = true;
    if (then === "icon") void tick().then(() => document.querySelector<HTMLElement>('[data-testid="macro-icons"] [aria-checked="true"]')?.focus());
  }

  function menuFor(m: MacroEntry): MenuItem[] {
    const c = currentChoices();
    return macroMenu(
      m,
      viewName,
      collections.map((x) => x.name),
      {
        addTo: (n) => void save(m.id, { collections: addedTo(m, n) }, "Adding"),
        moveTo: (n) => void save(m.id, { collections: movedTo(m, n, viewName) }, "Moving"),
        newCollection: (move) => void newCollection(m, move),
        removeFromView: () => void save(m.id, { collections: removedFrom(m, viewName) }, "Removing"),
        rename: () => void rename(m),
        setColor: (col: Color | null) => void save(m.id, col ? { color: col } : {}, "Saving the macro", col ? [] : ["color"]),
        changeIcon: () => edit(m, "icon"),
        toggleStartup: () => void save(m.id, { runOnStartup: !m.runOnStartup }),
        addAction: [
          ...actionMenu(c, (k) => void addAction(m.id, k), m.id),
          { type: "separator" },
          { type: "item", id: "palette", label: "Action Palette…", shortcut: "Alt+A", run: () => edit(m, "palette") },
        ],
        fromMedia: () => {
          edit(m);
          picking = m.id;
        },
        videoStream: c.videoInputs.map((v) => ({ type: "item", id: `vi-${v.id}`, label: v.name || "Video input", run: () => void addAction(m.id, { type: "videoInput", input: { id: v.id, ...(v.name ? { name: v.name } : {}) } }) })),
        edit: () => edit(m),
        cut: () => void cut(m),
        copy: () => (clip = { macro: m, cut: false }),
        paste: clip ? () => void paste() : null,
        duplicate: () => void duplicate(m),
        remove: () => void remove(m),
      },
    );
  }

  function contextMenu(e: MouseEvent, m: MacroEntry) {
    e.preventDefault();
    selectedId = m.id;
    shell.contextMenu = { x: e.clientX, y: e.clientY, items: menuFor(m) };
  }

  function gridMenu(e: MouseEvent) {
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    shell.contextMenu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        { type: "item", id: "new", label: "New Macro", run: () => void create() },
        clip ? { type: "item", id: "paste", label: "Paste", shortcut: "Ctrl+V", run: () => void paste() } : { type: "item", id: "paste", label: "Paste", shortcut: "Ctrl+V", disabled: true, title: "Nothing copied" },
      ],
    };
  }

  function collectionMenu(e: MouseEvent, name: string) {
    e.preventDefault();
    shell.contextMenu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        { type: "item", id: "rename", label: "Rename Collection…", run: () => void renameCollection(name) },
        { type: "item", id: "remove", label: "Remove Collection", title: "Its macros stay in All Macros", run: () => void removeCollection(name) },
      ],
    };
  }

  async function renameCollection(name: string) {
    const n = (await shell.askText("Rename Collection", name, "Rename"))?.trim();
    if (!n || n === name) return;
    for (const m of macros.filter((x) => isIn(x, name))) await save(m.id, { collections: renamedIn(m, name, n) }, "Renaming the collection");
    view = n;
  }

  async function removeCollection(name: string) {
    if (!(await shell.confirm("Remove Collection", `Remove the collection “${name}”? Its macros stay in All Macros.`, "Remove"))) return;
    for (const m of macros.filter((x) => isIn(x, name))) await save(m.id, { collections: removedFrom(m, name) }, "Removing the collection");
    view = ALL;
  }

  function key(e: KeyboardEvent) {
    const k = macroKey(e);
    if (!k) return;
    const m = macros.find((x) => x.id === selectedId) ?? null;
    if (k !== "paste" && !m) return;
    e.preventDefault();
    if (k === "cut") void cut(m!);
    else if (k === "copy") clip = { macro: m!, cut: false };
    else if (k === "paste") void paste();
    else if (k === "duplicate") void duplicate(m!);
    else if (k === "delete") void remove(m!);
    else if (k === "palette") edit(m!, "palette");
  }

  // One key, or (neighbours with equal or no keys) fresh keys for the whole list, in order.
  async function move(m: MacroEntry, dir: -1 | 1) {
    for (const c of movedKey(macros, m.id, dir) ?? []) if (!(await save(c.id, { sortKey: c.sortKey }, "Moving"))) return;
  }

  // ---- the action editor's changes (on the latest copy) ----
  const acts = (id: string) => latest(id)?.actions ?? [];
  function onadd(a: SlideAction, label: string) {
    return editing ? save(editing.id, { actions: [...acts(editing.id), a] }, label) : false;
  }
  function onset(a: SlideAction, label: string) {
    if (editing) void save(editing.id, { actions: acts(editing.id).map((x) => (x.id === a.id ? a : x)) }, label);
  }
  function onmove(i: number, d: -1 | 1) {
    if (!editing) return;
    const xs = [...acts(editing.id)];
    const j = i + d;
    if (j < 0 || j >= xs.length) return;
    [xs[i], xs[j]] = [xs[j]!, xs[i]!];
    void save(editing.id, { actions: xs }, "Move Action");
  }
  function onremove(a: SlideAction) {
    if (editing) void save(editing.id, { actions: acts(editing.id).filter((x) => x.id !== a.id) }, "Remove Action");
  }
</script>

<div class="mp" data-testid="macros-panel">
  <nav class="lists" aria-label="Macro collections">
    <div class="lhead">
      <span class="section-title">Macros</span>
      <button class="ibtn" onclick={() => void create()} disabled={busy} title="New macro" aria-label="New macro"><Plus size={15} /></button>
    </div>
    <ul>
      <li>
        <button class="row" class:sel={viewName === ALL} aria-current={viewName === ALL ? "true" : undefined} onclick={() => (view = ALL)}>
          <span class="name">All Macros</span><span class="count">{macros.length}</span>
        </button>
      </li>
      {#each collections as c (c.name)}
        <li>
          <button
            class="row"
            class:sel={viewName.toLowerCase() === c.name.toLowerCase()}
            aria-current={viewName.toLowerCase() === c.name.toLowerCase() ? "true" : undefined}
            onclick={() => (view = c.name)}
            oncontextmenu={(e) => collectionMenu(e, c.name)}
            data-testid="macro-collection"
          >
            <FolderOpen size={13} />
            <span class="name">{c.name}</span><span class="count">{c.count}</span>
          </button>
        </li>
      {/each}
    </ul>
  </nav>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div class="grid" role="list" aria-label="Macros" tabindex="0" onkeydown={key} oncontextmenu={gridMenu} data-testid="macro-grid">
    {#each shown as m (m.id)}
      <div role="listitem" class="cell">
        <button
          class="macro"
          class:sel={selectedId === m.id}
          class:editing={editingId === m.id}
          style:--tint={cssColor(m.color) ?? "var(--surface-raised)"}
          onclick={() => run(m)}
          oncontextmenu={(e) => contextMenu(e, m)}
          title={`Run “${m.name || "Macro"}” · right-click for more`}
          data-testid="macro-button"
        >
          <span class="mi"><MacroIcon name={m.icon} size={22} /></span>
          <span class="mn">{m.name || "Macro"}</span>
          {#if m.runOnStartup}<span class="startup" title="Runs when the server starts">Startup</span>{/if}
          <span class="ac">{(m.actions ?? []).length}</span>
        </button>
      </div>
    {:else}
      <EmptyState icon={Plus} title={viewName === ALL ? "No macros" : "No macros in this collection"}>
        A macro runs several actions at once (a look, props, media, clears…). Make one with +.
      </EmptyState>
    {/each}
  </div>

  {#if editing}
    {#key editing.id}
      <aside class="editor" data-testid="macro-editor" aria-label="Macro">
        <div class="side">
          <input class="mname" value={editing.name ?? ""} aria-label="Macro name" maxlength="64" disabled={busy} onblur={(e) => {
            const n = e.currentTarget.value.trim();
            if (!n) e.currentTarget.value = editing!.name ?? "";
            else if (n !== editing!.name) void save(editing!.id, { name: n }, "Renaming");
          }} onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
          <div class="btns">
            <Button size="sm" onclick={() => run(editing!)} title="Run it now">Run</Button>
            <button class="ibtn" disabled={busy || macros[0]?.id === editing.id} onclick={() => move(editing!, -1)} title="Move earlier" aria-label="Move earlier"><ArrowLeft size={13} /></button>
            <button class="ibtn" disabled={busy || macros[macros.length - 1]?.id === editing.id} onclick={() => move(editing!, 1)} title="Move later" aria-label="Move later"><ArrowRight size={13} /></button>
            <span class="grow"></span>
            <button class="ibtn" disabled={busy} onclick={() => void remove(editing!)} title="Delete this macro" aria-label="Delete"><Trash size={13} /></button>
            <button class="ibtn" onclick={() => (editingId = null)} title="Close" aria-label="Close the macro editor"><X size={14} /></button>
          </div>
          <div class="tints" role="radiogroup" aria-label="Color">
            <button class="swatch none" class:on={!editing.color} role="radio" aria-checked={!editing.color} disabled={busy} onclick={() => void save(editing!.id, {}, "Saving the macro", ["color"])} title="No color" aria-label="No color"></button>
            {#each MACRO_COLORS as t (t.label)}
              <button class="swatch" class:on={sameColor(editing.color, t.color)} role="radio" aria-checked={sameColor(editing.color, t.color)} disabled={busy} style:background={cssColor(t.color)} onclick={() => void save(editing!.id, { color: t.color })} title={t.label} aria-label={t.label}></button>
            {/each}
          </div>
          <Switch label="Trigger on Startup" showLabel checked={!!editing.runOnStartup} disabled={busy} onchange={(v) => void save(editing!.id, { runOnStartup: v })} />
          <details class="iconbox" bind:open={iconsOpen}>
            <summary><span class="section-title">Icon</span> <MacroIcon name={editing.icon} size={13} /></summary>
            <div class="icons" role="radiogroup" aria-label="Icon" data-testid="macro-icons">
              <button class="pick" class:on={!editing.icon} role="radio" aria-checked={!editing.icon} disabled={busy} onclick={() => void save(editing!.id, {}, "Saving the macro", ["icon"])} title="Default" aria-label="Default"><MacroIcon size={15} /></button>
              {#each MACRO_ICONS as ic (ic.name)}
                <button class="pick" class:on={editing.icon === ic.name} role="radio" aria-checked={editing.icon === ic.name} disabled={busy} onclick={() => void save(editing!.id, { icon: ic.name })} title={ic.label} aria-label={ic.label}><MacroIcon name={ic.name} size={15} /></button>
              {/each}
            </div>
          </details>
        </div>
        <div class="actions">
          <ActionList
            bind:this={list}
            bind:open
            actions={editing.actions ?? []}
            {conn}
            self={editing.id}
            disabled={busy}
            title="Actions, in order"
            note="No actions: running it does nothing. Add one with +."
            {onadd}
            {onset}
            {onmove}
            {onremove}
          />
        </div>
        {#if picking === editing.id}
          <div class="pickhost">
            <MediaPicker
              {conn}
              kind="media"
              onpick={(it) => {
                picking = null;
                void addAction(editing!.id, mediaActionKind(it.asset, it.kind));
              }}
              onclose={() => (picking = null)}
            />
          </div>
        {/if}
      </aside>
    {/key}
  {/if}
</div>

<style>
  .mp {
    display: flex;
    min-height: 0;
    height: 100%;
  }
  .lists {
    flex: 0 0 190px;
    min-width: 0;
    overflow-y: auto;
    padding: 4px 0 6px;
    border-right: 1px solid var(--line);
  }
  .lhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 2px 6px 4px 10px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0 6px;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text-2);
    font-size: 12px;
    text-align: left;
  }
  .row:hover {
    background: var(--surface-raised);
  }
  .row.sel {
    background: var(--accent-sel);
    color: var(--text-strong);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    color: var(--text-meta);
    font-size: 11px;
  }
  .grid {
    flex: 1 1 150px;
    min-width: 140px;
    overflow-y: auto;
    padding: 10px;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(118px, 1fr));
    grid-auto-rows: 72px;
    gap: 8px;
    align-content: start;
    outline: none;
  }
  .grid > :global(.empty-state),
  .grid > :global(div:not(.cell)) {
    grid-column: 1 / -1;
  }
  .cell {
    min-width: 0;
  }
  .macro {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 6px 8px;
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    background: color-mix(in srgb, var(--tint) 80%, var(--surface-sunk));
    color: var(--text-strong);
    font-size: 12px;
  }
  .macro:hover {
    filter: brightness(1.12);
  }
  .macro.sel {
    box-shadow: 0 0 0 2px var(--accent-ring);
  }
  .macro.editing {
    border-color: var(--text-strong);
  }
  .mi {
    display: inline-flex;
  }
  .mn {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .ac {
    position: absolute;
    top: 4px;
    right: 6px;
    font-size: 10px;
    color: color-mix(in srgb, var(--text-strong) 70%, transparent);
  }
  .startup {
    position: absolute;
    top: 4px;
    left: 6px;
    font-size: 9px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: color-mix(in srgb, var(--text-strong) 75%, transparent);
  }
  .editor {
    position: relative;
    flex: 0 1 660px;
    min-width: 0;
    display: flex;
    border-left: 1px solid var(--line);
  }
  .side {
    flex: 0 0 196px;
    min-width: 0;
    overflow-y: auto;
    padding: 8px 10px;
    border-right: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .mname {
    width: 100%;
  }
  .btns {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .grow {
    flex: 1;
  }
  .tints {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }
  .swatch {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid transparent;
    box-shadow: 0 0 0 1px var(--line-strong);
  }
  .swatch.on {
    border-color: var(--text-strong);
  }
  .swatch.none {
    background: repeating-linear-gradient(45deg, var(--surface-sunk) 0 4px, var(--surface-overlay) 4px 8px);
  }
  .iconbox summary {
    display: flex;
    align-items: center;
    gap: 6px;
    cursor: pointer;
    color: var(--text-2);
  }
  .icons {
    margin-top: 6px;
    display: grid;
    grid-template-columns: repeat(auto-fill, 26px);
    gap: 4px;
  }
  .pick {
    width: 26px;
    height: 26px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--surface-sunk);
    color: var(--text-2);
  }
  .pick.on {
    border-color: var(--accent-ring);
    color: var(--text-strong);
    background: var(--accent-sel);
  }
  .actions {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 6px 10px;
  }
  .pickhost {
    position: absolute;
    top: 0;
    left: 112px;
  }
</style>
