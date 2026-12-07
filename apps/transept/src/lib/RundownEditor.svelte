<script lang="ts">
  // Library ▸ Rundowns: the rundown editor, for the rundown picked in RundownList (shared through
  // `rundownPick`; none picked: the first): its name and date, its items in order
  // (title, scene, length as m:ss, the item's own transition, notes; dragged by the handle or
  // moved with the arrows; removed), items added from the scenes, Duplicate and Delete. Changes
  // are kept in a draft until Save (the server's field errors land on their field; Revert drops
  // them). Admins edit; operators see the rundowns read-only.
  import { untrack } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import Copy from "lucide-svelte/icons/copy";
  import Trash from "lucide-svelte/icons/trash-2";
  import Grip from "lucide-svelte/icons/grip-vertical";
  import ArrowUp from "lucide-svelte/icons/arrow-up";
  import ArrowDown from "lucide-svelte/icons/arrow-down";
  import X from "lucide-svelte/icons/x";
  import Lock from "lucide-svelte/icons/lock";
  import ListVideo from "lucide-svelte/icons/list-video";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import EmptyState from "@vesper/ui/EmptyState.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { TranseptRundown } from "$protocol";
  import * as run from "./rundownActions";
  import { rundownPick } from "./rundownPick.svelte";
  import { unsaved } from "./unsaved.svelte";
  import { session } from "./session.svelte";
  import { durationOptions } from "./switcher";
  import { ITEM_TRANSITIONS, clock, draftErrors, draftOf, editorField, itemFromScene, moveItem, parseLength, rundownLabel, toPut, totalLength, transitionFor, type Draft } from "./rundown";

  let rundowns = $derived(session.transept?.rundowns ?? []);
  let scenes = $derived(session.transept?.scenes ?? []);
  let canEdit = $derived(session.role === "admin");

  let picked = $derived(rundowns.find((r) => r.id === rundownPick.id) ?? rundowns[0] ?? null);

  let draft = $state<Draft | null>(null);
  let draftFor = $state.raw<TranseptRundown | null>(null);
  let dirty = $state(false);
  let errors = $state<Record<string, string>>({});
  let general = $state<string | null>(null);
  let busy = $state(false);
  let removing = $state<TranseptRundown | null>(null);

  // The draft follows the rundown picked (and the server's changes to it) until it is edited.
  $effect(() => {
    const r = picked;
    untrack(() => {
      if (r === draftFor && draft) return;
      if (dirty && draftFor && r?.id === draftFor.id) return;
      draft = r ? draftOf(r) : null;
      draftFor = r;
      dirty = false;
      errors = {};
      general = null;
    });
  });


  function touch(...fields: string[]) {
    dirty = true;
    if (fields.some((f) => errors[f])) {
      const next = { ...errors };
      for (const f of fields) delete next[f];
      errors = next;
    }
  }



  async function duplicate() {
    if (!picked || busy) return;
    if (unsaved.pending) return unsaved.leave(() => void duplicate());
    busy = true;
    const r = await run.duplicateRundown(picked.id);
    busy = false;
    if (r) {
      rundownPick.id = r.id;
      dirty = false;
    }
  }

  async function confirmRemove() {
    const r = removing;
    if (!r || busy) return;
    busy = true;
    const ok = await run.removeRundown(r.id, r.name);
    busy = false;
    if (ok) {
      removing = null;
      if (rundownPick.id === r.id) rundownPick.id = null;
      dirty = false;
    }
  }

  function save(e: SubmitEvent) {
    e.preventDefault();
    void saveDraft();
  }

  /** Saves the draft; true when the server took it (the form's and the server's errors stay on the form). */
  async function saveDraft(): Promise<boolean> {
    if (!draft || !picked || busy) return false;
    general = null;
    errors = draftErrors(draft, scenes);
    if (Object.keys(errors).length) {
      void focusError();
      return false;
    }
    busy = true;
    try {
      const r = await run.saveRundown(picked.id, toPut(draft));
      if (r) {
        dirty = false;
        draft = draftOf(r);
        draftFor = r;
      }
      return !!r;
    } catch (err) {
      const f = err instanceof ApiRequestError ? editorField(err.field) : null;
      if (f) {
        errors = { [f]: errorText(err) };
        void focusError();
      } else general = errorText(err);
      return false;
    } finally {
      busy = false;
    }
  }

  // Another rundown, tab or page while the draft has changes: asked first (Save / Discard / Cancel).
  $effect(() =>
    unsaved.register({
      what: () => `the rundown “${draftFor?.name ?? "Untitled"}”`,
      dirty: () => canEdit && dirty && !!draft,
      save: saveDraft,
      discard: revert,
    }),
  );

  function revert() {
    if (!picked) return;
    draft = draftOf(picked);
    draftFor = picked;
    dirty = false;
    errors = {};
    general = null;
  }

  async function focusError() {
    await Promise.resolve();
    document.querySelector<HTMLElement>('[data-testid="rundown-editor"] [aria-invalid="true"]')?.focus();
  }

  function addScene(e: Event) {
    const sel = e.currentTarget as HTMLSelectElement;
    const sc = scenes.find((s) => s.id === sel.value);
    sel.value = "";
    if (!sc || !draft) return;
    draft.items = [...draft.items, itemFromScene(sc)];
    touch();
  }

  function move(from: number, to: number) {
    if (!draft) return;
    draft.items = moveItem(draft.items, from, to);
    // Errors are by position: they no longer point at the right row.
    errors = {};
    touch();
  }

  function remove(i: number) {
    if (!draft) return;
    draft.items = draft.items.filter((_, j) => j !== i);
    errors = {};
    touch();
  }

  // Dragging by the handle: `drag` the row taken, `dropAt` the index it would land before.
  let drag = $state<number | null>(null);
  let dropAt = $state<number | null>(null);
  function over(e: DragEvent, i: number) {
    if (drag === null) return;
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    dropAt = e.clientY < box.top + box.height / 2 ? i : i + 1;
  }
  function drop(e: DragEvent) {
    e.preventDefault();
    if (drag !== null && dropAt !== null && dropAt !== drag && dropAt !== drag + 1) move(drag, dropAt);
    drag = null;
    dropAt = null;
  }

  let total = $derived(draft ? totalLength(draft.items.map((i) => ({ length: parseLength(i.length) ?? undefined }))) : null);
  const err = (f: string) => errors[f] ?? null;
</script>

<div class="editor" data-testid="rundown-editor">

  <section aria-label="Rundown">
    {#if !draft || !picked}
      <div class="empty">
        <EmptyState icon={ListVideo} title="Rundowns">
          A rundown is the service's items in order, each with the scene it uses. On the switcher, Page Down puts the next item's scene on preview.
        </EmptyState>
      </div>
    {:else}
      <form class="form" onsubmit={save} novalidate>
        <div class="top">
          <label class="fld name">
            <span class="lbl">Name</span>
            <input type="text" maxlength={64} bind:value={draft.name} readonly={!canEdit} aria-invalid={!!err("name")} oninput={() => touch("name")} data-testid="rundown-name" />
            {#if err("name")}<span class="msg" role="alert">{err("name")}</span>{/if}
          </label>
          <label class="fld date">
            <span class="lbl">Date</span>
            <input type="date" bind:value={draft.date} readonly={!canEdit} aria-invalid={!!err("date")} oninput={() => touch("date")} />
            {#if err("date")}<span class="msg" role="alert">{err("date")}</span>{/if}
          </label>
          {#if canEdit}
            <div class="topact">
              <Button size="sm" icon={Copy} disabled={busy} onclick={() => void duplicate()} title="A copy of this rundown as saved">Duplicate</Button>
              <Button size="sm" variant="ghost" icon={Trash} disabled={busy} onclick={() => (removing = picked)}>Delete</Button>
            </div>
          {/if}
        </div>
        {#if !canEdit}
          <p class="readonly"><Lock size={14} aria-hidden="true" /> Only a site admin changes rundowns. Pick the one for the service on the switcher's Rundown tab.</p>
        {/if}

        <div class="ihead">
          <h3 class="label">Items</h3>
          <span class="quiet">{draft.items.length} item{draft.items.length === 1 ? "" : "s"}{total?.seconds ? ` · ${clock(total.seconds)} planned${total.open ? `, ${total.open} open-ended` : ""}` : ""}</span>
        </div>

        {#if !draft.items.length}
          <p class="quiet pad">No items yet{canEdit ? ": add the scenes the service goes through, in order." : "."}</p>
        {:else}
          <ol class="items" ondragover={(e) => drag !== null && e.preventDefault()} ondrop={drop} data-testid="rundown-edit-items">
            {#each draft.items as it, i (it.key)}
              <li
                class="item"
                class:dragging={drag === i}
                class:drop-before={dropAt === i && drag !== null}
                class:drop-after={dropAt === i + 1 && i === draft.items.length - 1 && drag !== null}
                ondragover={(e) => over(e, i)}
              >
                <div class="row1">
                  {#if canEdit}
                    <span
                      class="grip"
                      draggable="true"
                      role="button"
                      tabindex="-1"
                      aria-label={`Drag ${it.title || "item"} to move it`}
                      title="Drag to move"
                      ondragstart={(e) => {
                        drag = i;
                        e.dataTransfer?.setData("text/plain", String(i));
                        if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
                      }}
                      ondragend={() => ((drag = null), (dropAt = null))}
                    ><Grip size={14} aria-hidden="true" /></span>
                  {/if}
                  <span class="n">{i + 1}</span>
                  <label class="fld title">
                    <span class="sr">Title of item {i + 1}</span>
                    <input type="text" maxlength={100} bind:value={it.title} readonly={!canEdit} placeholder="Title" aria-invalid={!!err(`items[${i}].title`)} oninput={() => touch(`items[${i}].title`)} />
                  </label>
                  <label class="fld scene">
                    <span class="sr">Scene of item {i + 1}</span>
                    <select class="ui-select" bind:value={it.scene} disabled={!canEdit} aria-invalid={!!err(`items[${i}].scene`)} onchange={() => touch(`items[${i}].scene`)}>
                      {#if !scenes.some((s) => s.id === it.scene)}<option value={it.scene}>Scene gone: pick another</option>{/if}
                      {#each scenes as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
                    </select>
                  </label>
                  <label class="fld len">
                    <span class="sr">Length of item {i + 1} (m:ss)</span>
                    <input type="text" inputmode="numeric" maxlength={8} bind:value={it.length} readonly={!canEdit} placeholder="m:ss" title="Planned length, like 3:30 (empty: open-ended)" aria-invalid={!!err(`items[${i}].length`)} oninput={() => touch(`items[${i}].length`)} />
                  </label>
                  <label class="fld tr">
                    <span class="sr">Transition of item {i + 1}</span>
                    <select
                      class="ui-select"
                      value={it.transition?.kind ?? ""}
                      disabled={!canEdit}
                      aria-invalid={!!err(`items[${i}].transition`)}
                      title="The transition Take uses for this item"
                      onchange={(e) => ((it.transition = transitionFor(e.currentTarget.value, it.transition)), touch(`items[${i}].transition`))}
                    >
                      {#each ITEM_TRANSITIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                      {#if it.transition && !ITEM_TRANSITIONS.some((o) => o.value === it.transition?.kind)}<option value={it.transition.kind}>{it.transition.kind}</option>{/if}
                    </select>
                  </label>
                  {#if it.transition && it.transition.kind !== "cut"}
                    <label class="fld dur">
                      <span class="sr">Transition length of item {i + 1}</span>
                      <select
                        class="ui-select"
                        value={String(it.transition.durationMs)}
                        disabled={!canEdit}
                        onchange={(e) => {
                          if (it.transition) it.transition = { ...it.transition, durationMs: Number(e.currentTarget.value) };
                          touch(`items[${i}].transition`);
                        }}
                      >
                        {#each durationOptions(it.transition.durationMs) as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                      </select>
                    </label>
                  {:else}
                    <span class="dur" aria-hidden="true"></span>
                  {/if}
                  {#if canEdit}
                    <span class="iact">
                      <Button size="sm" variant="ghost" iconOnly icon={ArrowUp} aria-label={`Move item ${i + 1} up`} title="Move up" disabled={i === 0} onclick={() => move(i, i - 1)} />
                      <Button size="sm" variant="ghost" iconOnly icon={ArrowDown} aria-label={`Move item ${i + 1} down`} title="Move down" disabled={i === draft.items.length - 1} onclick={() => move(i, i + 2)} />
                      <Button size="sm" variant="ghost" iconOnly icon={X} aria-label={`Remove item ${i + 1}`} title="Remove" onclick={() => remove(i)} />
                    </span>
                  {/if}
                </div>
{#if canEdit || it.notes}
                                <label class="fld notes">
                  <span class="sr">Notes for item {i + 1}</span>
                  <input type="text" maxlength={2000} bind:value={it.notes} readonly={!canEdit} placeholder={canEdit ? "Notes for the operator (shown on the switcher while it's next or on air)" : ""} aria-invalid={!!err(`items[${i}].notes`)} oninput={() => touch(`items[${i}].notes`)} />
                </label>
                {/if}
                {#each ["title", "scene", "length", "transition", "notes"] as f (f)}
                  {#if err(`items[${i}].${f}`)}<p class="msg" role="alert">{err(`items[${i}].${f}`)}</p>{/if}
                {/each}
              </li>
            {/each}
          </ol>
        {/if}

        {#if canEdit}
          <div class="add">
            <Plus size={14} aria-hidden="true" />
            <label class="sr" for="rundown-add">Add an item showing a scene</label>
            <select id="rundown-add" class="ui-select" onchange={addScene} disabled={!scenes.length || draft.items.length >= 200} data-testid="rundown-add">
              <option value="">{scenes.length ? "Add an item from a scene…" : "No scenes yet: add cameras or scenes first"}</option>
              {#each scenes as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
            </select>
          </div>
          <div class="foot">
            {#if general}<p class="msg general" role="alert">{general}</p>{/if}
            <span class="quiet">{dirty ? "Not saved yet" : "Saved"}</span>
            <Button disabled={!dirty || busy} onclick={revert}>Revert</Button>
            <Button type="submit" variant="primary" disabled={!dirty || busy} data-testid="rundown-save">Save</Button>
          </div>
        {/if}
      </form>
    {/if}
  </section>
</div>

{#if removing}
  {@const r = removing}
  <Dialog title={`Delete ${rundownLabel(r)}?`} width={440} escape onclose={() => (removing = null)}>
    <p class="confirm">Its {r.items.length} item{r.items.length === 1 ? "" : "s"} go with it. Scenes aren't changed.{r.id === session.transept?.rundown?.rundown ? " It is the switcher's active rundown: the switcher is left without one." : ""}</p>
    {#snippet footer()}
      <Button onclick={() => (removing = null)}>Cancel</Button>
      <Button variant="danger" disabled={busy} onclick={() => void confirmRemove()}>Delete</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .editor {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    background: var(--surface-app);
  }
  .ihead {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 30px;
  }
  .label {
    margin: 0;
    flex: 1;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .ihead .label {
    flex: none;
  }
  .quiet {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .pad {
    padding: 4px 0;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .empty {
    height: 100%;
    display: grid;
    place-items: center;
  }
  .form {
    max-width: 1100px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 20px 24px;
  }
  .top {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    flex-wrap: wrap;
  }
  .fld {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .fld input,
  .fld select {
    width: 100%;
  }
  .lbl {
    font-size: var(--fs-xs);
    color: var(--text-label);
    font-weight: 600;
  }
  .name {
    flex: 1 1 280px;
    max-width: 480px;
  }
  .date {
    width: 170px;
  }
  .topact {
    margin-left: auto;
    align-self: flex-end;
    display: flex;
    gap: 6px;
  }
  .readonly {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .items {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-panel);
    position: relative;
  }
  .item.dragging {
    opacity: 0.45;
  }
  .item.drop-before::before,
  .item.drop-after::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    height: 2px;
    background: var(--accent-ring);
  }
  .item.drop-before::before {
    top: -4px;
  }
  .item.drop-after::after {
    bottom: -4px;
  }
  .row1 {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .grip {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 28px;
    color: var(--text-meta);
    cursor: grab;
  }
  .n {
    flex: none;
    width: 22px;
    text-align: right;
    font-size: var(--fs-sm);
    font-weight: 700;
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
  }
  .title {
    flex: 2 1 180px;
  }
  .scene {
    flex: 1 1 140px;
  }
  .len {
    flex: none;
    width: 76px;
  }
  .tr {
    flex: 1 1 130px;
    max-width: 180px;
  }
  .dur {
    flex: none;
    width: 76px;
  }
  .iact {
    flex: none;
    display: flex;
    gap: 2px;
  }
  .notes {
    padding-left: 48px;
  }
  .notes input {
    font-size: var(--fs-sm);
  }
  input[aria-invalid="true"],
  select[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .msg {
    margin: 0;
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .item .msg {
    padding-left: 48px;
  }
  .add {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .add select {
    max-width: 320px;
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .foot .general {
    margin-right: auto;
  }
  .confirm {
    margin: 0;
    line-height: 1.5;
  }
</style>
