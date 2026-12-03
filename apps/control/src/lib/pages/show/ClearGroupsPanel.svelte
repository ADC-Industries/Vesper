<script lang="ts">
  // The bottom bin's Clear Groups tab: the active collection's clear groups on the left (+ makes
  // one, the arrows reorder; a click selects, Run clears), the selected one's editor on the
  // right: its name and tint, Run and Delete, what it clears in order (add, move, remove), its
  // icon.
  // Every change is saved at once (`/clear-groups`, with the group's revision); the Show page's
  // status panel runs them, and slide actions name them. Logic: ./clearGroups.
  import ArrowDown from "lucide-svelte/icons/arrow-down";
  import ArrowUp from "lucide-svelte/icons/arrow-up";
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import X from "lucide-svelte/icons/x";
  import type { ClearGroupEntry, ClearTarget, Color } from "$protocol";
  import type { Connection } from "../../server";
  import { withoutRevision } from "../../server/rest";
  import { session } from "../../state/session.svelte";
  import { shell } from "../../state/shell.svelte";
  import { cssColor } from "../../model";
  import { Button, EmptyState } from "../../ui";
  import ClearGroupIcon from "../../components/ClearGroupIcon.svelte";
  import { addTarget, freeName, freeOptions, ICONS, movedKey, moveTarget, removeTarget, sameTint, targetKey, targetLabel, TINTS } from "./clearGroups";

  let { conn }: { conn: Connection } = $props();

  let groups = $derived(session.clearGroups as ClearGroupEntry[]);
  let selectedId = $state<string | null>(null);
  let sel = $derived(groups.find((g) => g.id === selectedId) ?? groups[0] ?? null);
  let busy = $state(false);
  let adding = $state("");

  async function reload() {
    try {
      session.clearGroups = await conn.rest.clearGroups();
    } catch {
      /* the next documentChanged brings them */
    }
  }

  async function guard(what: string, fn: () => Promise<unknown>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      conn.pushNotice("error", `${what} failed: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      await reload();
      busy = false;
    }
  }

  function save(g: ClearGroupEntry, patch: Partial<ClearGroupEntry>, what = "Saving the clear group") {
    return guard(what, () => conn.rest.updateClearGroup({ ...withoutRevision(g), ...patch }, g.revision));
  }

  async function create() {
    await guard("Making a clear group", async () => {
      const e = await conn.rest.createClearGroup({ name: freeName(groups), targets: [{ layer: "all" }] });
      selectedId = e.id;
    });
  }

  function rename(g: ClearGroupEntry, input: HTMLInputElement) {
    const n = input.value.trim();
    if (!n) {
      input.value = g.name ?? "";
      return;
    }
    if (n !== g.name) void save(g, { name: n }, "Renaming");
  }

  function setTargets(g: ClearGroupEntry, targets: ClearTarget[]) {
    void save(g, { targets });
  }

  // One key, or (neighbours with equal or no keys) fresh keys for the whole list, in order.
  async function move(g: ClearGroupEntry, dir: -1 | 1) {
    const list = groups;
    for (const c of movedKey(list, g.id, dir) ?? []) {
      const e = list.find((x) => x.id === c.id);
      if (e) await save(e, { sortKey: c.sortKey }, "Moving");
    }
  }

  function setIcon(g: ClearGroupEntry, icon: string | null) {
    const { icon: _i, ...rest } = g;
    void guard("Saving the clear group", () => conn.rest.updateClearGroup({ ...withoutRevision(rest as ClearGroupEntry), ...(icon ? { icon } : {}) }, g.revision));
  }

  function setTint(g: ClearGroupEntry, tint: Color | null) {
    const { tint: _t, ...rest } = g;
    void guard("Saving the clear group", () => conn.rest.updateClearGroup({ ...withoutRevision(rest as ClearGroupEntry), ...(tint ? { tint } : {}) }, g.revision));
  }

  async function remove(g: ClearGroupEntry) {
    if (!(await shell.confirm("Delete Clear Group", `Delete “${g.name || "Clear group"}”? Slide actions that run it will do nothing.`))) return;
    await guard("Delete", () => conn.rest.deleteClearGroup(g.id, g.revision));
    selectedId = null;
  }
</script>

<div class="cg" data-testid="clear-groups-panel">
  <nav class="lists" aria-label="Clear groups">
    <div class="lhead">
      <span class="section-title">Clear groups</span>
      <button class="ibtn" onclick={() => void create()} disabled={busy} title="New clear group" aria-label="New clear group"><Plus size={15} /></button>
    </div>
    <ul>
      {#each groups as g, i (g.id)}
        <li>
          <button class="row" class:sel={sel?.id === g.id} aria-current={sel?.id === g.id ? "true" : undefined} onclick={() => (selectedId = g.id)} data-testid="clear-group-row">
            <span class="ic" style:color={cssColor(g.tint) ?? "var(--text-2)"}><ClearGroupIcon name={g.icon} size={14} /></span>
            <span class="name">{g.name || "Clear group"}</span>
            <span class="count">{(g.targets ?? []).length}</span>
          </button>
          {#if sel?.id === g.id}
            <span class="moves">
              <button class="ibtn" disabled={busy || i === 0} onclick={() => move(g, -1)} title="Move up" aria-label={`Move ${g.name} up`}><ArrowUp size={13} /></button>
              <button class="ibtn" disabled={busy || i === groups.length - 1} onclick={() => move(g, 1)} title="Move down" aria-label={`Move ${g.name} down`}><ArrowDown size={13} /></button>
            </span>
          {/if}
        </li>
      {/each}
    </ul>
  </nav>
  <div class="editor">
    {#if !sel}
      <EmptyState icon={Plus} title="No clear groups">
        A clear group clears several layers at once, in order (“Clear All”). Make one with +.
      </EmptyState>
    {:else}
      {#key sel.id}
        <div class="form" data-testid="clear-group-editor">
          <div class="top">
            <label class="inline">
              <span>Name</span>
              <input value={sel.name ?? ""} aria-label="Clear group name" maxlength="64" disabled={busy} onblur={(e) => rename(sel!, e.currentTarget)} onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
            </label>
            <div class="tints" role="radiogroup" aria-label="Tint">
              <button class="swatch none" class:on={!sel.tint} role="radio" aria-checked={!sel.tint} disabled={busy} onclick={() => setTint(sel!, null)} title="No tint" aria-label="No tint"></button>
              {#each TINTS as t (t.label)}
                <button class="swatch" class:on={sameTint(sel.tint, t.color)} role="radio" aria-checked={sameTint(sel.tint, t.color)} disabled={busy} style:background={cssColor(t.color)} onclick={() => setTint(sel!, t.color)} title={t.label} aria-label={t.label}></button>
              {/each}
            </div>
            <span class="grow"></span>
            <Button onclick={() => session.run({ type: "clearGroup", id: sel!.id })} title="Run it now">Run</Button>
            <Button variant="danger" iconOnly disabled={busy} onclick={() => void remove(sel!)} title="Delete this clear group" aria-label="Delete"><Trash size={14} /></Button>
          </div>
          <div class="cols">
            <section class="targets">
              <div class="shead">
                <span class="section-title">Clears, in order</span>
                {#if freeOptions(sel.targets ?? []).length}
                  <select
                    class="ui-select add"
                    aria-label="Add something to clear"
                    disabled={busy}
                    bind:value={adding}
                    onchange={() => {
                      if (adding) setTargets(sel!, addTarget(sel!.targets ?? [], adding));
                      adding = "";
                    }}
                  >
                    <option value="">Add…</option>
                    {#each freeOptions(sel.targets ?? []) as o (o.key)}<option value={o.key}>{o.label}</option>{/each}
                  </select>
                {/if}
              </div>
              <ol>
                {#each sel.targets ?? [] as t, i (targetKey(t))}
                  <li>
                    <span class="n">{i + 1}</span>
                    <span class="tl">{targetLabel(t)}</span>
                    <button class="ibtn" disabled={busy || i === 0} onclick={() => setTargets(sel!, moveTarget(sel!.targets ?? [], i, -1))} aria-label={`Move ${targetLabel(t)} up`}><ArrowUp size={13} /></button>
                    <button class="ibtn" disabled={busy || i === (sel.targets ?? []).length - 1} onclick={() => setTargets(sel!, moveTarget(sel!.targets ?? [], i, 1))} aria-label={`Move ${targetLabel(t)} down`}><ArrowDown size={13} /></button>
                    <button class="ibtn" disabled={busy} onclick={() => setTargets(sel!, removeTarget(sel!.targets ?? [], i))} aria-label={`Remove ${targetLabel(t)}`}><X size={13} /></button>
                  </li>
                {:else}
                  <li class="none">Nothing: running it does nothing.</li>
                {/each}
              </ol>
            </section>
            <section class="look">
              <span class="section-title">Icon</span>
              <div class="icons" role="radiogroup" aria-label="Icon">
                <button class="pick" class:on={!sel.icon} role="radio" aria-checked={!sel.icon} disabled={busy} onclick={() => setIcon(sel!, null)} title="Eraser (none)" aria-label="Eraser (none)"><ClearGroupIcon size={15} /></button>
                {#each ICONS as ic (ic.name)}
                  <button class="pick" class:on={sel.icon === ic.name} role="radio" aria-checked={sel.icon === ic.name} disabled={busy} onclick={() => setIcon(sel!, ic.name)} title={ic.label} aria-label={ic.label}><ClearGroupIcon name={ic.name} size={15} /></button>
                {/each}
              </div>
            </section>
          </div>
        </div>
      {/key}
    {/if}
  </div>
</div>

<style>
  .cg {
    display: flex;
    min-height: 0;
    height: 100%;
  }
  .lists {
    flex: 0 0 210px;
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
  li {
    display: flex;
    align-items: center;
  }
  .row {
    flex: 1;
    min-width: 0;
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
  .ic {
    display: inline-flex;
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
  .moves {
    display: inline-flex;
  }
  .editor {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 10px 14px;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .grow {
    flex: 1;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--text-2);
  }
  .inline input {
    width: 190px;
  }
  .shead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .cols {
    display: flex;
    gap: 24px;
    flex-wrap: wrap;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 240px;
  }
  .targets {
    flex: 1 1 300px;
    max-width: 400px;
  }
  .shead .section-title {
    white-space: nowrap;
  }
  .look {
    flex: 1 1 280px;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  ol li {
    gap: 4px;
    padding: 1px 6px;
    border-top: 1px solid var(--line);
    font-size: 13px;
    color: var(--text);
  }
  ol li:first-child {
    border-top: 0;
  }
  ol li.none {
    color: var(--text-meta);
    font-size: 12px;
    padding: 6px 8px;
  }
  .n {
    width: 18px;
    color: var(--text-meta);
    font-size: 11px;
  }
  .tl {
    flex: 1;
  }
  .add {
    width: 170px;
    height: 26px;
    font-size: 12px;
  }
  .icons {
    display: grid;
    grid-template-columns: repeat(auto-fill, 28px);
    gap: 4px;
    max-width: 420px;
  }
  .pick {
    width: 28px;
    height: 28px;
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
  .tints {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .swatch {
    width: 20px;
    height: 20px;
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
</style>
