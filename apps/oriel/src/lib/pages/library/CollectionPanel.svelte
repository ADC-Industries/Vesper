<script lang="ts">
  // The all-collections view's right part: what a collection is and holds, "Show on this box",
  // and "New collection" while none is picked. Renaming, colours, deleting and what it takes on
  // disk are Vesper Site Manager's.
  import Layers from "lucide-svelte/icons/layers";
  import Plus from "lucide-svelte/icons/plus";
  import { Button, EmptyState } from "@vesper/ui";
  import { cssColor } from "../../model";
  import { libraryPage } from "../../state/library.svelte";
  import { shortTime } from "./logic";

  let { readOnly }: { readOnly: boolean } = $props();

  let sel = $derived(libraryPage.collections.find((c) => c.collection.id === libraryPage.selected) ?? null);
  let facts = $derived(
    sel
      ? [
          ["Songs", sel.counts.presentations],
          ["Shelves", sel.counts.libraries],
          ["Playlists", sel.counts.playlists],
          ["Media files", sel.counts.mediaAssets],
          ["Themes", sel.counts.themes],
          ["Props", sel.counts.props],
          ["Stage themes", sel.counts.stageLayouts],
          ["Transept scenes", sel.counts.transeptScenes],
          ["Transept titles", sel.counts.transeptTitles],
        ]
      : [],
  );
</script>

<main class="item" aria-label="Collection">
  <div class="head">
    <span class="kind">Collection</span>
    {#if sel}<span class="swatch" style:background={cssColor(sel.collection.color, 1) ?? "var(--line-strong)"} aria-hidden="true"></span>{/if}
    <h2>{sel ? (sel.collection.name ?? "Untitled") : "Collections"}</h2>
    <span class="meta">{sel?.active ? "Shown on this box" : ""}</span>
    {#if !sel}
      <Button size="sm" variant="outline" icon={Plus} disabled={readOnly || libraryPage.busy} onclick={() => libraryPage.createCollection()}>New collection</Button>
    {:else if !sel.active}
      <Button size="sm" variant="outline" disabled={readOnly || libraryPage.busy} onclick={() => libraryPage.switchCollection(sel!)}>Show on this box</Button>
    {/if}
  </div>

  <div class="body">
    {#if sel}
      {#if sel.collection.description}<p class="about">{sel.collection.description}</p>{/if}
      <div class="facts">
        <h3 class="cap">In it</h3>
        <div class="grid">
          {#each facts as [label, n] (label)}
            <div class="fact"><span class="n">{n}</span><span class="l">{label}</span></div>
          {/each}
        </div>
        {#if sel.collection.createdAt}<div class="kv"><span>Created</span><span>{shortTime(sel.collection.createdAt)}</span></div>{/if}
      </div>
      <p class="note">Rename or delete it in Vesper Site Manager.</p>
    {:else}
      <EmptyState icon={Layers} title="Collections in the Codex">
        Each collection holds the songs, media, themes and playlists of a campus, a ministry or a room. Pick one to see what is in it or to show it on this box.
      </EmptyState>
    {/if}
  </div>
</main>

<style>
  .item {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    background: var(--surface-app);
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--surface-raised);
  }
  .kind {
    padding: 2px 8px;
    border-radius: 10px;
    background: var(--surface-raised);
    font-size: 10.5px;
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
    white-space: nowrap;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 800;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .meta {
    flex: 1;
    min-width: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 640px;
  }
  .body > :global(.ui-empty) {
    margin: auto;
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .kv {
    display: grid;
    grid-template-columns: 130px minmax(0, 1fr);
    gap: 10px;
    align-items: center;
    min-height: 28px;
    font-size: 12.5px;
  }
  .kv > span:first-child {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .cap {
    margin: 6px 0 2px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(110px, 1fr));
    gap: 8px;
  }
  .fact {
    display: flex;
    flex-direction: column;
    padding: 8px 10px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .n {
    font-size: 18px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .l {
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .swatch {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 4px;
  }
  .about {
    margin: 0;
    line-height: 1.5;
  }
  .note {
    margin: 0;
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
</style>
