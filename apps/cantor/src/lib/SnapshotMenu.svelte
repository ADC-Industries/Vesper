<script lang="ts">
  // The header's Snapshot menu (CantorConsoleB): the snapshot recalled last on its button
  // ("changed" once the desk moved since); the desk's snapshots in a popover. A row recalls
  // its snapshot over its kept fade (operators too). Admins also add one (the desk as it is
  // now), copy or update the active one, and delete it after the design's confirmation. "Start
  // from…" (operators) opens the starters with their confirmation (StartersDialog).
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Plus from "lucide-svelte/icons/plus";
  import Popover from "@vesper/ui/Popover.svelte";
  import { session } from "./session.svelte";
  import { toasts } from "./toasts.svelte";
  import { snapshotLabel } from "./logic";
  import { copyName, deleteCmd, newSnapshotName, recallCmd, saveCmd } from "./console/commands";
  import { snapshotMenu } from "./console/snapshots";
  import { safeNames } from "./console/desk";
  import StartersDialog from "./console/StartersDialog.svelte";

  let open = $state(false);
  /** What a recall leaves as it is (recall safes). */
  let safes = $derived(session.deskView ? safeNames(session.deskView) : []);
  let confirm = $state<string | null>(null);
  let startersOpen = $state(false);
  let menu = $derived(
    snapshotMenu({
      names: session.deskInfo?.snapshots ?? [],
      active: session.deskView?.snapshot ?? (session.deskInfo?.activeSnapshot ? { name: session.deskInfo.activeSnapshot, changed: false } : null),
      fades: session.cantor?.snapshotFades ?? {},
      admin: session.role === "admin",
    }),
  );

  async function run(what: string, cmds: Parameters<typeof session.command>[0]) {
    open = false;
    try {
      await session.command(cmds);
    } catch (e) {
      toasts.error(what, e);
    }
  }

  const recall = (name: string) => run(`Recalling “${name}”`, [recallCmd(name)]);
  const add = () => run("Adding a snapshot", [saveCmd(newSnapshotName(menu.names))]);
  function copy() {
    const a = menu.active;
    if (!a) return;
    void run(`Copying “${a.name}”`, [saveCmd(copyName(a.name, menu.names), menu.fadeOf(a.name))]);
  }
  function update() {
    const a = menu.active;
    if (a) void run(`Updating “${a.name}”`, [saveCmd(a.name, menu.fadeOf(a.name))]);
  }
  function askDelete() {
    if (!menu.active) return;
    confirm = menu.active.name;
    open = false;
  }
  function doDelete() {
    const name = confirm;
    confirm = null;
    if (name) void run(`Deleting “${name}”`, [deleteCmd(name)]);
  }
  function confirmKeys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      confirm = null;
    }
  }
  function focusFirst(node: HTMLElement) {
    node.querySelector<HTMLElement>("button.cancel")?.focus();
  }
</script>

<div class="anchor">
  <button class="snap" aria-haspopup="listbox" aria-expanded={open} onclick={() => (open = !open)} data-testid="snapshot-menu">
    <span class="label">Snapshot</span>
    <span class="now">{snapshotLabel(session.deskInfo)}</span>
    {#if menu.active?.changed}<span class="changed" title="The desk has changed since this snapshot was recalled or saved">changed</span>{/if}
    <ChevronDown size={14} strokeWidth={2.5} aria-hidden="true" />
  </button>
  {#if open}
    <Popover onclose={() => (open = false)} align="right" width={340} label="Snapshots" role="none">
      <div class="list" role="listbox" aria-label="Snapshots">
        {#each menu.rows as r (r.name)}
          <div class="item">
            <button type="button" role="option" class="row" class:cur={r.active} aria-selected={r.active} onclick={() => recall(r.name)} title={`Recall ${r.name}`}>
              <span class="top"><span class="name">{r.name}</span>{#if r.active}<span class="active">ACTIVE</span>{/if}<span class="pad" class:wide={r.active && menu.admin}></span></span>
              <span class="does">{r.does}</span>
            </button>
            {#if r.active && menu.admin}
              <div class="acts">
                <button type="button" class="mini" onclick={copy} disabled={!menu.canCopy} title={menu.copyTip}>Copy</button>
                <button type="button" class="mini" onclick={update} title={`Save the desk as it is now over ${r.name}`}>Update</button>
              </div>
            {/if}
          </div>
        {:else}
          <p class="empty">No snapshots yet.</p>
        {/each}
      </div>
      {#if safes.length}
        <p class="safes" data-testid="snapshot-safes" title={safes.join(", ")}>Recall safe, kept as they are: {safes.join(", ")}</p>
      {/if}
      <div class="sep" aria-hidden="true"></div>
      <div class="foot">
        <button type="button" class="add" onclick={add} disabled={!menu.canAdd} title={menu.addTip}>
          <Plus size={14} strokeWidth={2.5} aria-hidden="true" />Add snapshot
        </button>
        <button type="button" class="from" onclick={() => ((open = false), (startersOpen = true))} disabled={!session.deskView?.starters.length} title="Set the desk up from a starter (Spoken service, Worship band): it replaces the desk’s layout, after a confirmation" data-testid="start-from">Start from…</button>
        <button type="button" class="del" onclick={askDelete} disabled={!menu.admin || !menu.active} title={!menu.admin ? menu.adminTip : menu.active ? `Delete ${menu.active.name}` : "No snapshot is active"}>Delete</button>
      </div>
      {#if !menu.admin}<p class="later">{menu.adminTip}.</p>{/if}
    </Popover>
  {/if}
</div>

{#if startersOpen}
  <StartersDialog starters={session.deskView?.starters ?? []} onclose={() => (startersOpen = false)} />
{/if}

{#if confirm}
  <div class="modal">
    <button type="button" class="scrim" aria-label="Cancel" onclick={() => (confirm = null)}></button>
    <div class="confirm" role="alertdialog" aria-modal="true" aria-label="Delete snapshot" tabindex="-1" onkeydown={confirmKeys} use:focusFirst data-testid="snapshot-delete-confirm">
      <span class="ctitle">Delete “{confirm}”?</span>
      <span class="ctext">The snapshot is removed from the list. The desk stays as it is now. This can’t be undone.</span>
      <div class="cbtns">
        <button type="button" class="cancel" onclick={() => (confirm = null)}>Cancel</button>
        <button type="button" class="danger" onclick={doDelete}>Delete snapshot</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .safes {
    margin: 6px 10px 0;
    color: #e4b56a;
    font-size: 12px;
    line-height: 1.4;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .anchor {
    position: relative;
  }
  .snap {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 240px;
    padding: 6px 10px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
    font-size: var(--fs);
  }
  .snap:hover {
    border-color: var(--line-hover);
  }
  .label {
    color: var(--text-label);
    font-weight: 500;
  }
  .now {
    flex: 1;
    text-align: left;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .changed {
    padding: 1px 6px;
    border-radius: 4px;
    background: #3a3218;
    color: #e4d27a;
    font-size: 11px;
    font-weight: 700;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 60vh;
    overflow-y: auto;
  }
  .item {
    position: relative;
  }
  .row {
    width: 100%;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 10px;
    border-radius: var(--r);
    border: 1px solid transparent;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .row:hover {
    background: #1f2127;
  }
  .row.cur {
    border-color: var(--accent);
    background: #24223a;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 24px;
  }
  .row .name {
    flex: 1;
    min-width: 0;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pad.wide {
    width: 112px;
    flex: none;
  }
  .active {
    flex: none;
    padding: 1px 6px;
    border-radius: 4px;
    background: #1e3326;
    color: #7fd39a;
    font-size: 11px;
    font-weight: 800;
  }
  .does {
    color: #8a8e9a;
    font-size: 12px;
    line-height: 1.4;
  }
  .acts {
    position: absolute;
    top: 7px;
    right: 9px;
    display: flex;
    gap: 4px;
  }
  .mini {
    height: 26px;
    padding: 0 9px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .mini:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .empty,
  .later {
    margin: 0;
    padding: 6px 10px;
    color: var(--text-dim);
    font-size: var(--fs-sm);
  }
  .sep {
    height: 1px;
    margin: 4px 0;
    background: var(--line);
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .add {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 10px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: #c9c0ff;
    font-weight: 700;
    text-align: left;
    cursor: pointer;
  }
  .add:hover:not(:disabled) {
    background: #1f2127;
  }
  .del {
    flex: none;
    height: 32px;
    margin-right: 4px;
    padding: 0 12px;
    border-radius: 6px;
    border: 1px solid #b8364a;
    background: #3a1518;
    color: #ffb3b8;
    font-size: 12.5px;
    font-weight: 700;
    cursor: pointer;
  }
  .from {
    flex: none;
    height: 32px;
    padding: 0 10px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    font-size: 12.5px;
    font-weight: 700;
    cursor: pointer;
  }
  .from:disabled,
  .add:disabled,
  .del:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .modal {
    position: fixed;
    inset: 0;
    z-index: 200;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .scrim {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgba(5, 6, 8, 0.66);
    cursor: default;
  }
  .confirm {
    position: relative;
    width: 420px;
    max-width: calc(100vw - 32px);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    border-radius: 12px;
    background: var(--surface-panel);
    border: 1px solid #3a3d46;
    box-shadow: 0 30px 90px rgba(0, 0, 0, 0.6);
    outline: none;
  }
  .ctitle {
    font-size: 17px;
    font-weight: 800;
  }
  .ctext {
    color: var(--text-label);
    line-height: 1.5;
  }
  .cbtns {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
  .cancel,
  .danger {
    min-height: 34px;
    padding: 7px 14px;
    border-radius: 6px;
    font-size: 12.5px;
    font-weight: 700;
    cursor: pointer;
  }
  .cancel {
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
  }
  .danger {
    border: 1px solid #e5484d;
    background: #c5343a;
    color: #fff;
  }
</style>
