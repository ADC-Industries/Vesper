<script lang="ts">
  // The all-collections view's list (plan 4.2 "All collections view", round 4): every collection
  // of the Codex with its colour, description and how much is in it. Selecting one opens it on the
  // right (CollectionPanel). Deleted ones are Vesper Site Manager's.
  import { libraryPage } from "../../state/library.svelte";
  import { cssColor } from "../../model";
  import { plural } from "./logic";
  import { syncedText } from "./sync";
</script>

<div class="list" role="listbox" aria-label="Collections">
  {#each libraryPage.collections as c (c.collection.id)}
    {@const id = c.collection.id}
    <button type="button" class="row" class:on={libraryPage.selected === id} role="option" aria-selected={libraryPage.selected === id} onclick={() => libraryPage.select(id)}>
      <span class="swatch" style:background={cssColor(c.collection.color, 1) ?? "var(--line-strong)"} aria-hidden="true"></span>
      <span class="main">
        <span class="name">{c.collection.name ?? "Untitled"}{#if c.active}<span class="here">shown here</span>{/if}</span>
        <span class="sub">{c.collection.description || `${plural(c.counts.presentations, "song")} · ${plural(c.counts.mediaAssets, "media file")}`}</span>
        {#if syncedText(c.boxes)}<span class="synced" class:behind={!syncedText(c.boxes)?.ok}>{syncedText(c.boxes)?.text}</span>{/if}
      </span>
    </button>
  {:else}
    <p class="empty">{libraryPage.loading ? "Loading…" : "No collections."}</p>
  {/each}
</div>

<style>
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    border-top: 1px solid var(--surface-raised);
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 12px;
    border: 0;
    border-bottom: 1px solid #1f2126;
    background: transparent;
    color: var(--text);
    text-align: left;
  }
  .synced {
    font-size: var(--fs-xs);
    color: var(--ok-text);
  }
  .synced.behind {
    color: var(--live);
  }
  .row:hover {
    background: var(--surface-raised);
  }
  .row.on {
    background: var(--accent-sel);
  }
  .swatch {
    width: 12px;
    height: 12px;
    border-radius: 3px;
    flex: none;
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .here {
    margin-left: 8px;
    font-size: 10.5px;
    font-weight: 600;
    color: var(--accent-link);
  }
  .sub {
    font-size: var(--fs-xs);
    color: var(--text-meta);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    margin: 0;
    padding: 12px;
    color: var(--text-label);
  }
</style>
