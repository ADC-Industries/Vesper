<script lang="ts">
  // The prompt a change of a media library item meets when someone changed the item elsewhere
  // meanwhile (a `409` with `LibraryConflict` to a relink or a restore), or when it changed at
  // two places of a synced library ("Needs a choice"): what changed, "Load their copy" or
  // "Overwrite". After an overwrite, a quiet "Undo" that gives back the version it replaced.
  import { Button, Dialog } from "@vesper/ui";
  import { libraryPage } from "../../state/library.svelte";
  import { conflictLines } from "./libraryItems";

  let { readOnly }: { readOnly: boolean } = $props();

  let p = $derived(libraryPage.conflict);
  let title = $derived(!p ? "" : p.kind === "choice" ? `“${p.m.asset.name}” needs a choice` : "Changed elsewhere meanwhile");
  let lines = $derived(!p || p.kind === "choice" ? [] : conflictLines(p.c));

  // The Undo bar goes after a while by itself.
  $effect(() => {
    if (!libraryPage.undo) return;
    const t = setTimeout(() => (libraryPage.undo = null), 30_000);
    return () => clearTimeout(t);
  });
</script>

{#if p}
  <Dialog {title} onclose={() => (libraryPage.conflict = null)} width={500} escape>
    <div class="conflict" data-testid="library-conflict">
      {#if p.kind === "choice"}
        <p>This file was changed at two places of the media library at once. Load the other place's copy, or overwrite it with this one.</p>
      {:else}
        <p>
          {p.kind === "relink" ? `Someone changed ${p.label} elsewhere since you picked it.` : `Someone changed ${p.name} elsewhere since you opened its versions.`}
          Nothing was changed yet.
        </p>
        <ul class="what">
          {#each lines as line, i (i)}<li>{line}</li>{/each}
        </ul>
        <p class="hint">Overwrite keeps their version: it can be brought back for a while (Previous versions, or Undo).</p>
      {/if}
    </div>
    {#snippet footer()}
      <Button variant="secondary" onclick={() => (libraryPage.conflict = null)}>Cancel</Button>
      <Button variant="secondary" disabled={readOnly} onclick={() => void libraryPage.loadTheirs()}>Load their copy</Button>
      <Button variant="primary" disabled={readOnly} onclick={() => void libraryPage.overwrite()}>Overwrite</Button>
    {/snippet}
  </Dialog>
{/if}

{#if libraryPage.undo}
  <div class="undo" role="status" data-testid="overwrite-undo">
    {#if libraryPage.undo.kind === "relink"}
      <span>Relinked over someone's change to {libraryPage.undo.label}.</span>
      <button type="button" title="Gives the file their version back (its name, tags and settings). The media stays linked to it." onclick={() => void libraryPage.undoOverwrite()}>Give theirs back</button>
    {:else}
      <span>Overwrote {libraryPage.undo.label}.</span>
      <button type="button" onclick={() => void libraryPage.undoOverwrite()}>Undo</button>
    {/if}
    <button type="button" class="x" aria-label="Dismiss" onclick={() => (libraryPage.undo = null)}>×</button>
  </div>
{/if}

<style>
  .conflict {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  p {
    margin: 0;
    color: var(--text-2);
    line-height: 1.45;
  }
  .what {
    margin: 0;
    padding: 8px 10px 8px 26px;
    border-radius: var(--r);
    background: var(--surface-well);
    color: var(--text);
    font-size: var(--fs-sm);
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .hint {
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .undo {
    position: fixed;
    left: 50%;
    bottom: 112px;
    transform: translateX(-50%);
    z-index: 40;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px 6px 14px;
    border-radius: var(--r-pill);
    background: var(--surface-overlay);
    border: 1px solid var(--line-strong);
    box-shadow: var(--shadow-toast);
    color: var(--text);
    font-size: var(--fs-sm);
  }
  .undo button {
    border: 0;
    background: none;
    color: var(--accent-link);
    font-weight: 700;
    cursor: pointer;
    padding: 2px 6px;
  }
  .undo .x {
    color: var(--text-meta);
    font-weight: 400;
  }
</style>
