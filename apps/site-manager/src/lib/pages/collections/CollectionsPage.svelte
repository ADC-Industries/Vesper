<script lang="ts">
  // Collections: every collection of the Codex with its colour, description and size, then the
  // collection trash; on the right the one picked: its name, colour and description (each saved
  // as it changes), what it holds and its size on the disk, Delete (into the trash), and for a
  // deleted one Restore and "Delete for good" (two confirmations). For the site's admins; which
  // collection a Vesper shows is picked in Vesper Oriel's Library.
  import Layers from "lucide-svelte/icons/layers";
  import Plus from "lucide-svelte/icons/plus";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import { Button, EmptyState } from "@vesper/ui";
  import { formatWhen } from "@vesper/client/site";
  import { formatBytes, plural } from "../../format";
  import { useSite } from "../../site/host";
  import { SWATCHES, facts, hexOf, syncedText, toColor } from "./collections";

  const { page: site, collections: cols } = useSite();

  let live = $derived(cols.current);
  let gone = $derived(cols.currentDeleted);
  // (A viewer can't; an operator is asked to unlock admin when it saves.)
  let canEdit = $derived(site.status?.you.role !== "viewer");
  let held = $derived(live || gone ? facts((live ?? gone)!.counts) : []);
  let storage = $derived(site.storage?.collections.find((c) => c.collection === (live?.collection.id ?? gone?.collection.id)) ?? null);

  // The fields keep what is being typed while another field's change is saved (no rebuild
  // when the revision changes); a change that failed shows the stored value again.
  async function rename(input: HTMLInputElement) {
    const name = input.value.trim();
    if (!live || !name || name === live.collection.name) return;
    if (!(await cols.update(live, { name }, `Renaming ${live.collection.name ?? "the collection"}`))) input.value = live?.collection.name ?? "";
  }
  async function describe(input: HTMLTextAreaElement) {
    const v = input.value;
    if (!live || v === (live.collection.description ?? "")) return;
    if (!(await cols.update(live, { description: v.trim() ? v : null }, "Changing the description"))) input.value = live?.collection.description ?? "";
  }
  function colour(hex: string | null) {
    if (live) void cols.update(live, { color: hex ? toColor(hex) : null }, "Changing the colour");
  }
</script>

<div class="st-head">
  <h1>Collections</h1>
  <span class="sub">Each holds the songs, media, themes and playlists of a campus, a ministry or a room.</span>
  <span class="st-grow"></span>
  <Button size="sm" variant="primary" icon={Plus} disabled={!canEdit || cols.busy} onclick={() => cols.create()}>New collection</Button>
</div>
{#if cols.problem}<p class="st-problem">Couldn't read the collections: {cols.problem}</p>{/if}

<div class="split" data-testid="collections">
<div class="list" role="listbox" aria-label="Collections">
  {#each cols.list as c (c.collection.id)}
    {@const id = c.collection.id}
    <button type="button" class="row" class:on={cols.selected === id} role="option" aria-selected={cols.selected === id} onclick={() => (cols.selected = id)}>
      <span class="swatch" style:background={hexOf(c.collection.color) ?? "var(--line-strong)"} aria-hidden="true"></span>
      <span class="main">
        <span class="cname">{c.collection.name ?? "Untitled"}{#if c.active}<span class="here">shown here</span>{/if}</span>
        <span class="sub">{c.collection.description || `${plural(c.counts.presentations, "song")} · ${plural(c.counts.mediaAssets, "media file")}`}</span>
        {#if syncedText(c.boxes)}<span class="synced" class:behind={!syncedText(c.boxes)?.ok}>{syncedText(c.boxes)?.text}</span>{/if}
      </span>
      <span class="size">{formatBytes(c.documentBytes + c.mediaBytes)}</span>
    </button>
  {:else}
    <p class="empty">{!cols.loaded ? "Loading…" : "No collections."}</p>
  {/each}

  <h2 class="cap"><Trash2 size={13} strokeWidth={1.8} aria-hidden="true" /> Collection trash</h2>
  {#each cols.trash as d (d.collection.id)}
    {@const id = `trash:${d.collection.id}`}
    <button type="button" class="row deleted" class:on={cols.selected === id} role="option" aria-selected={cols.selected === id} onclick={() => (cols.selected = id)}>
      <span class="swatch" style:background={hexOf(d.collection.color) ?? "var(--line-strong)"} aria-hidden="true"></span>
      <span class="main">
        <span class="cname">{d.collection.name ?? "Untitled"}</span>
        <span class="sub">Deleted {formatWhen(d.deletedAt)}{d.by.client ? ` by ${d.by.client}` : ""} · {plural(d.counts.presentations, "song")}</span>
      </span>
      <span class="size">{formatBytes(d.documentBytes + d.mediaBytes)}</span>
    </button>
  {:else}
    <p class="empty small">Deleted collections wait here, with no time limit, until an admin restores them or deletes them for good.</p>
  {/each}
</div>

  <section class="item" aria-label="Collection">
  {#if live || gone}
  <div class="head">
    <span class="kind">{gone ? "Deleted collection" : "Collection"}</span>
    <h2>{live?.collection.name ?? gone?.collection.name}</h2>
    <span class="meta">{live?.active ? "Shown on this server" : gone ? `Deleted ${formatWhen(gone.deletedAt)}` : ""}</span>
    {#if gone}
      <Button size="sm" variant="primary" icon={RotateCcw} disabled={cols.busy} onclick={() => cols.restore(gone!)}>Restore</Button>
    {/if}
  </div>
  {/if}

  <div class="body">
    {#if live}
      {#key live.collection.id}
        <div class="form">
          <label class="kv">
            <span>Name</span>
            <input type="text" value={live.collection.name ?? ""} maxlength="200" disabled={!canEdit || live.readOnly} onchange={(e) => void rename(e.currentTarget)} />
          </label>
          <div class="kv">
            <span>Colour</span>
            <span class="swatches" role="radiogroup" aria-label="Colour">
              {#each SWATCHES as hex (hex)}
                <button
                  type="button"
                  class="sw"
                  role="radio"
                  aria-checked={hexOf(live.collection.color) === hex}
                  aria-label={hex}
                  style:background={hex}
                  disabled={!canEdit || live.readOnly}
                  onclick={() => colour(hex)}
                ></button>
              {/each}
              <button type="button" class="none" role="radio" aria-checked={!live.collection.color} disabled={!canEdit || live.readOnly} onclick={() => colour(null)}>None</button>
            </span>
          </div>
          <label class="kv top">
            <span>Description</span>
            <textarea rows="3" placeholder="What this collection is for (a campus, a ministry, a room)" disabled={!canEdit || live.readOnly} onchange={(e) => void describe(e.currentTarget)}
              value={live.collection.description ?? ""}
            ></textarea>
          </label>
          <p class="saved">Changes are saved as you make them.</p>
        </div>
      {/key}
    {/if}

    {#if live || gone}
      <div class="facts">
        <h3 class="cap">In it</h3>
        <div class="grid">
          {#each held as [label, n] (label)}
            <div class="fact"><span class="n">{n}</span><span class="l">{label}</span></div>
          {/each}
        </div>
        <h3 class="cap">On disk</h3>
        <div class="kv"><span>Documents</span><span>{formatBytes((live ?? gone)!.documentBytes)}</span></div>
        <div class="kv"><span>Media it uses</span><span>{formatBytes((live ?? gone)!.mediaBytes)}</span></div>
        {#if storage}
          <div class="kv"><span>Only it uses</span><span>{formatBytes(storage.uniqueMediaBytes)}</span></div>
          {#if storage.missing}<div class="kv"><span>Missing files</span><span class="missing">{storage.missing}</span></div>{/if}
        {/if}
        {#if live?.collection.createdAt}<div class="kv"><span>Created</span><span>{formatWhen(live.collection.createdAt)}</span></div>{/if}
        {#if gone}
          <div class="kv"><span>Deleted by</span><span>{gone.by.client || "—"}</span></div>
          <div class="kv"><span>Deleted items</span><span>{plural(gone.trashItems, "item")}</span></div>
        {/if}
      </div>

      <div class="danger">
        {#if live}
          <Button size="sm" variant="danger" icon={Trash2} disabled={live.active || cols.busy} onclick={() => cols.remove(live!)}>Delete collection…</Button>
          <span class="note">{live.active ? "This server shows it: show another collection in Vesper Oriel's Library first." : "It goes to the collection trash and can be restored."}</span>
        {:else if gone}
          <Button size="sm" variant="danger" icon={Trash2} disabled={cols.busy} onclick={() => cols.purge(gone!)}>Delete for good…</Button>
          <span class="note">Its songs, playlists and change log go for good. Media files stay in the media library.</span>
        {/if}
      </div>
    {:else}
      <EmptyState icon={Layers} title="Collections in the Codex">
        Each collection holds the songs, media, themes and playlists of a campus, a ministry or a room. Pick one to rename it, colour it or describe it. Deleted collections wait in the collection
        trash.
      </EmptyState>
    {/if}
  </div>
  </section>
</div>

<style>
  .split {
    display: flex;
    min-height: 420px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    overflow: hidden;
    background: var(--surface-panel);
  }
  @media (max-width: 1000px) {
    .split {
      flex-direction: column;
    }
    .split .list {
      flex: none;
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
  }
  .list {
    flex: 0 0 320px;
    min-width: 0;
    overflow-y: auto;
    border-right: 1px solid var(--line);
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 12px;
    border: 0;
    border-bottom: 1px solid var(--line);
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
  .row.deleted .cname {
    color: var(--text-2);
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
  .cname {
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
  .size {
    font-size: var(--fs-xs);
    color: var(--text-label);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .cap {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 18px 12px 6px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .empty {
    margin: 0;
    padding: 12px;
    color: var(--text-label);
  }
  .empty.small {
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.4;
  }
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
  .head h2 {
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
  .form,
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
  .kv.top {
    align-items: start;
  }
  .kv > span:first-child {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  input,
  textarea {
    width: 100%;
    box-sizing: border-box;
  }
  textarea {
    resize: vertical;
    font: inherit;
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
    border-radius: 6px;
    border: 2px solid transparent;
  }
  .sw[aria-checked="true"] {
    border-color: var(--text-strong);
    box-shadow: 0 0 0 2px var(--accent-ring);
  }
  .none {
    padding: 2px 8px;
    border-radius: 6px;
    border: 1px solid var(--line-strong);
    background: none;
    color: var(--text-label);
    font-size: var(--fs-xs);
  }
  .none[aria-checked="true"] {
    border-color: var(--accent);
    color: var(--text);
  }
  .saved {
    margin: 0 0 0 140px;
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .item .cap {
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
  .missing {
    color: var(--live);
  }
  .danger {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--surface-raised);
  }
  .note {
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
</style>
