<script lang="ts">
  // File ▸ Open from… and the Library's collections card (state/openFrom, server/openFrom):
  // pick another Codex of the site (a card each), then one of its collections, then its
  // presentations and playlists and the collection of this Codex they go into; they move with
  // their progress and Cancel; each conflict is asked (the package import's rules); then they
  // are imported here.
  import Database from "lucide-svelte/icons/database";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Info from "lucide-svelte/icons/info";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog } from "@vesper/ui";
  import { bytesText, classCounts, classCountsText } from "../server/packages";
  import { progressFraction, stageText } from "../server/sendTo";
  import { filterItems } from "../server/openFrom";
  import { codexLine } from "../server/siteCodexes";
  import { NEW_COLLECTION, openFrom as s } from "../state/openFrom.svelte";
  import { codexes } from "../state/codexes.svelte";
  import CollisionPanel from "./CollisionPanel.svelte";

  let title = $derived(s.source ? `Open from ${s.source.name}` : "Open from…");
  let counts = $derived(s.preview ? classCounts(s.preview.items) : null);
  let here = $derived(codexes.current?.name ?? "this Codex");
  let playlists = $derived(filterItems(s.items?.playlists ?? [], s.query));
  let presentations = $derived(filterItems(s.items?.presentations ?? [], s.query));
</script>

<Dialog {title} onclose={() => s.close()} width={680}>
  {#if s.step === "source"}
    <div class="col">
      <p class="hint">
        <Info size={14} />
        <span>Copies presentations and playlists from another Codex of the site into {here}, with what they use. Media {here} has already isn't copied again. The other Codex stays as it is.</span>
      </p>
      <div class="cards" data-testid="open-sources">
        {#each s.sources as c (c.serverId)}
          <button type="button" class="card" disabled={!c.online || s.busy} onclick={() => void s.pick(c)}>
            <Database size={20} strokeWidth={1.6} />
            <span class="name">{c.name}</span>
            <span class="meta">{codexLine(c)}</span>
            <span class="state" class:on={c.online}><span class="dot"></span>{c.online ? "Online" : "Offline"}</span>
          </button>
        {/each}
      </div>
      <p class="note">
        {#if s.scanning}<Loader size={12} class="spin" /> Looking for the site's Codexes…
        {:else if !s.sources.length}No other Codex in the site. A Vesper offers its own once it is set to show it (in Vesper Site Manager, under Devices).
        {/if}
        <button type="button" class="link" disabled={s.scanning} onclick={() => void s.scan()}><RefreshCw size={12} /> Look again</button>
      </p>
    </div>
  {:else if s.step === "collection"}
    <div class="col">
      <p class="summary">Which collection of <strong>{s.source?.name}</strong>?</p>
      <div class="list" data-testid="open-collections">
        {#each s.collections as c (c.collection.id)}
          <button type="button" class="row pick" disabled={s.busy} onclick={() => void s.pickCollection(c)}>
            <span class="name">{c.collection.name}</span>
            <span class="meta">{c.counts.presentations} presentations · {c.counts.playlists} playlists</span>
          </button>
        {:else}
          <span class="note">{s.source?.name} has no collection.</span>
        {/each}
      </div>
    </div>
  {:else if s.step === "items"}
    <div class="col">
      <p class="summary">From <strong>{s.source?.name} ▸ {s.from?.collection.name}</strong>: pick what to copy.</p>
      <input class="filter" type="search" placeholder="Filter by name" aria-label="Filter by name" bind:value={s.query} />
      <div class="list items" data-testid="open-items">
        {#if playlists.length}<span class="group">Playlists</span>{/if}
        {#each playlists as p (p.id)}
          <label class="row" class:sel={s.isPicked("playlist", p.id)}>
            <input type="checkbox" checked={s.isPicked("playlist", p.id)} onchange={() => s.toggle("playlist", p.id)} />
            <span class="name">{p.name}</span>
            {#if p.place}<span class="meta">{p.place}</span>{/if}
          </label>
        {/each}
        {#if presentations.length}<span class="group">Presentations</span>{/if}
        {#each presentations as p (p.id)}
          <label class="row" class:sel={s.isPicked("presentation", p.id)}>
            <input type="checkbox" checked={s.isPicked("presentation", p.id)} onchange={() => s.toggle("presentation", p.id)} />
            <span class="name">{p.name}</span>
            {#if p.place}<span class="meta">{p.place}</span>{/if}
          </label>
        {/each}
        {#if !playlists.length && !presentations.length}<span class="note">{s.query ? "Nothing matches." : "Nothing to copy in this collection."}</span>{/if}
      </div>
      <div class="into">
        <label for="open-into">Into</label>
        <select id="open-into" class="ui-select" bind:value={s.into}>
          {#each s.targets as t (t.collection.id)}<option value={t.collection.id}>{t.collection.name}</option>{/each}
          <option value={NEW_COLLECTION}>New collection…</option>
        </select>
        {#if s.into === NEW_COLLECTION}<input class="newname" aria-label="New collection's name" bind:value={s.newName} placeholder={s.from?.collection.name ?? "Name"} />{/if}
        <span class="meta grow">of {here}</span>
      </div>
    </div>
  {:else if s.step === "sending" || s.step === "applying"}
    <div class="col" data-testid="open-progress">
      {#if s.step === "applying"}
        <p class="summary">Importing into {here}…</p>
      {:else if s.progress}
        <p class="summary">{stageText(s.progress, s.source?.name ?? "", here, "the items")}</p>
        <div class="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progressFraction(s.progress) * 100)}>
          <span style:width={`${Math.round(progressFraction(s.progress) * 100)}%`}></span>
        </div>
        {#if s.progress.total > 0}<p class="note">{bytesText(s.progress.done)} of {bytesText(s.progress.total)}</p>{/if}
      {:else}
        <p class="summary">Starting…</p>
      {/if}
    </div>
  {:else if s.step === "collisions" && s.preview && s.collisions}
    <div class="col" data-testid="open-collisions">
      <p class="summary">Into <strong>{here} ▸ {s.intoName}</strong>: {counts ? classCountsText(counts) : ""}.</p>
      {#if s.omitted}<p class="note">{s.omitted} media file{s.omitted === 1 ? " was" : "s were"} here already and {s.omitted === 1 ? "wasn't" : "weren't"} copied again.</p>{/if}
      <CollisionPanel state={s.collisions} mode="send" onchange={(c) => (s.collisions = c)} />
    </div>
  {/if}
  {#if s.problem}<p class="problem" role="alert"><TriangleAlert size={14} /> <span>{s.problem}</span></p>{/if}

  {#snippet footer()}
    {#if s.step === "source"}
      <Button onclick={() => s.close()}>Cancel</Button>
    {:else if s.step === "collection"}
      <Button onclick={() => s.back()}>Back</Button>
    {:else if s.step === "items"}
      <Button onclick={() => s.back()}>Back</Button>
      <span class="picked">{s.picked.size ? s.pickedText : ""}</span>
      <Button variant="primary" disabled={s.busy || !s.picked.size} title={s.picked.size ? undefined : "Pick at least one item"} onclick={() => void s.send()}>Copy Here</Button>
    {:else if s.step === "sending"}
      <Button onclick={() => s.cancelTransfer()}>Cancel</Button>
    {:else if s.step === "collisions"}
      <Button onclick={() => s.close()}>Cancel</Button>
      <Button variant="primary" disabled={s.busy || !s.ready} title={s.ready ? undefined : "Answer each conflict first"} onclick={() => void s.apply()}>Import Here</Button>
    {:else}
      <Button disabled>Cancel</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .hint,
  .problem {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .problem {
    color: var(--danger-text);
    margin-top: 10px;
  }
  .summary {
    margin: 0;
    color: var(--text);
  }
  .note {
    display: flex;
    gap: 8px;
    align-items: center;
    margin: 0;
    font-size: 12px;
    color: var(--text-meta);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: 10px;
  }
  .card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    padding: 12px;
    border: 1px solid var(--line-strong);
    border-radius: 10px;
    background: var(--surface-raised, var(--surface-sunk));
    color: var(--text-2);
    text-align: left;
    cursor: pointer;
  }
  .card:hover:not(:disabled) {
    border-color: var(--accent-ring);
  }
  .card:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .name {
    font-weight: 600;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .meta {
    font-size: 12px;
    color: var(--text-meta);
  }
  .state {
    display: inline-flex;
    gap: 5px;
    align-items: center;
    font-size: 11px;
    color: var(--text-meta);
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-meta);
  }
  .state.on .dot {
    background: var(--ok-text);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 320px;
    overflow: auto;
  }
  .row {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: pointer;
  }
  .row.sel {
    border-color: var(--accent-ring);
  }
  .row .meta {
    margin-left: auto;
  }
  .newname {
    margin-left: auto;
    width: 220px;
  }
  .bar {
    height: 8px;
    border-radius: 4px;
    background: var(--surface-sunk);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .link {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent-text, var(--accent));
    cursor: pointer;
    font-size: 12px;
  }
  :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .row.pick {
    background: none;
    color: var(--text);
    text-align: left;
    font: inherit;
  }
  .row.pick:hover:not(:disabled) {
    border-color: var(--accent-ring);
  }
  .items {
    max-height: 300px;
  }
  .group {
    margin-top: 4px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .filter {
    width: 100%;
    box-sizing: border-box;
  }
  .into {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .into .newname {
    margin-left: 0;
  }
  .grow {
    flex: 1;
  }
  .picked {
    margin-right: auto;
    font-size: 12px;
    color: var(--text-meta);
  }
</style>
