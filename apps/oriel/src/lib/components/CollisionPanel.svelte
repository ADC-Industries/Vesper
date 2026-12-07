<script lang="ts">
  // The collision part of the import and Send to dialogs (server/collisions): each conflict
  // asked in turn (Replace / Keep existing / Keep both, Replace all / Skip all for the ones
  // left), then the same-name documents with their choice, then (a re-import) the documents
  // deleted here since the last import, each restored only when ticked. `program`: a
  // re-import's program ("ProPresenter"): its words, and the suffix of a document kept both.
  // `suffix`: the suffix alone (a server's look import: no re-import, no history).
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Select } from "@vesper/ui";
  import {
    answeredText,
    back,
    CHOICE_LABEL,
    choose,
    chooseRest,
    currentConflict,
    KIND_WORD,
    restart,
    restoring,
    sameNameChoice,
    sameNameLabel,
    sameNameOptions,
    setRestore,
    setSameName,
    suggested,
    type CollisionMode,
    type CollisionState,
  } from "../server/collisions";
  import type { CollisionChoice } from "$protocol";

  let {
    state,
    mode,
    onchange,
    program,
    suffix: keepBothSuffix,
  }: { state: CollisionState; mode: CollisionMode; onchange: (s: CollisionState) => void; program?: string; suffix?: string } = $props();

  const suffix = $derived(keepBothSuffix ?? (program ? `(${program})` : "(imported)"));

  let cur = $derived(currentConflict(state));
  let left = $derived(state.conflicts.length - state.asked);
  const first = $derived(suggested(mode));
  const order: CollisionChoice[] = ["replace", "keepExisting", "keepBoth"];
</script>

{#if state.conflicts.length}
  {#if cur}
    <div class="ask" data-testid="collision-ask">
      <p class="q">
        <TriangleAlert size={14} />
        <span>
          <span class="n">Conflict {state.asked + 1} of {state.conflicts.length}:</span>
          the {KIND_WORD[cur.kind] ?? "item"} <strong>“{cur.name || "Untitled"}”</strong>
          {#if program}was changed in {program} and here since the last import.{:else}is different here.{/if}
        </span>
      </p>
      <div class="row">
        {#each order as c (c)}
          <Button size="sm" variant={c === first ? "primary" : "secondary"} onclick={() => onchange(choose(state, c))}>{CHOICE_LABEL[c]}</Button>
        {/each}
        <span class="gap"></span>
        {#if state.asked > 0}<Button size="sm" variant="ghost" onclick={() => onchange(back(state))}>Back</Button>{/if}
      </div>
      {#if left > 1}
        <div class="row rest">
          <span>The {left} left:</span>
          <Button size="sm" variant="ghost" onclick={() => onchange(chooseRest(state, "replace"))}>Replace all</Button>
          <Button size="sm" variant="ghost" onclick={() => onchange(chooseRest(state, "keepExisting"))}>Skip all</Button>
        </div>
      {/if}
      <p class="note">{#if keepBothSuffix}Replace: the incoming one takes the place of the one here.{:else}Replace: the version here goes to its history.{/if} Keep both: the incoming one is added with “{suffix}” after its name.</p>
    </div>
  {:else}
    <p class="note" data-testid="collision-answered">
      {state.conflicts.length} {program ? "changed on both sides" : "different here"}: {answeredText(state)}.
      <button type="button" class="link" onclick={() => onchange(restart(state))}>Ask again</button>
    </p>
  {/if}
{/if}
{#if state.sameName.length}
  <div class="same" data-testid="collision-same-name">
    <h4>Names used here <span class="n">{state.sameName.length}</span></h4>
    <ul>
      {#each state.sameName as it (`${it.kind}:${it.id}`)}
        <li>
          <span class="name" title={it.existing ? `“${it.existing.name}” is here already` : undefined}>{it.name || "Untitled"} <span class="kind">{KIND_WORD[it.kind] ?? ""}</span></span>
          <Select
            label={`What to do with “${it.name}”`}
            options={sameNameOptions(it).map((c, n) => ({ value: c, label: sameNameLabel(it, c) + (n === 0 ? " (default)" : "") }))}
            value={sameNameChoice(state, it)}
            onchange={(c) => onchange(setSameName(state, it, c))}
          />
        </li>
      {/each}
    </ul>
  </div>
{/if}
{#if state.deleted.length}
  <div class="same" data-testid="collision-deleted">
    <h4>Deleted here since the last import <span class="n">{state.deleted.length}</span></h4>
    <ul>
      {#each state.deleted as it (`${it.kind}:${it.id}`)}
        <li>
          <span class="name">{it.name || "Untitled"} <span class="kind">{KIND_WORD[it.kind] ?? ""}</span></span>
          <label class="restore">
            <input type="checkbox" checked={restoring(state, it)} onchange={(e) => onchange(setRestore(state, it, e.currentTarget.checked))} />
            Restore
          </label>
        </li>
      {/each}
    </ul>
    <p class="note">Not brought back unless ticked.</p>
  </div>
{/if}

<style>
  .restore {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-size: 12px;
    color: var(--text-2);
  }
  .ask {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border: 1px solid var(--line-strong);
    border-radius: 10px;
    background: var(--surface-sunk);
  }
  .q {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    color: var(--text);
  }
  .q :global(svg) {
    color: var(--warn);
    flex: none;
    margin-top: 3px;
  }
  .n {
    color: var(--text-meta);
    font-weight: 400;
  }
  .row {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .rest {
    font-size: 12px;
    color: var(--text-2);
  }
  .gap {
    flex: 1;
  }
  .note {
    margin: 0;
    font-size: 12px;
    color: var(--text-meta);
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent-text, var(--accent));
    cursor: pointer;
    font-size: 12px;
  }
  .same h4 {
    margin: 0 0 4px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-meta);
  }
  .same ul {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 160px;
    overflow: auto;
  }
  .same li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    padding: 2px 0;
    font-size: 13px;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kind {
    color: var(--text-meta);
    font-size: 11px;
  }
</style>
