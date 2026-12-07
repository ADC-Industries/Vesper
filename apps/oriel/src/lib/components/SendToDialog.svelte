<script lang="ts">
  // File ▸ Send to… and a playlist's "Send to…" (state/sendTo, server/sendTo): pick another
  // Vesper (a card each, plus Another Vesper…), then one of its Codex's collections (or a new
  // one); the playlist moves with its progress and Cancel; each conflict is asked (Replace
  // first); then it is imported there.
  import Server from "lucide-svelte/icons/server";
  import Plus from "lucide-svelte/icons/plus";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Info from "lucide-svelte/icons/info";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog } from "@vesper/ui";
  import { bytesText, classCounts, classCountsText } from "../server/packages";
  import { hostOf, progressFraction, stageText } from "../server/sendTo";
  import { NEW_COLLECTION, sendTo as s } from "../state/sendTo.svelte";
  import { session } from "../state/session.svelte";
  import CollisionPanel from "./CollisionPanel.svelte";

  let title = $derived(s.playlist ? `Send “${s.playlist.name}” to…` : "Send to…");
  let counts = $derived(s.preview ? classCounts(s.preview.items) : null);
  let source = $derived(session.server?.name ?? "this Vesper");
</script>

<Dialog {title} onclose={() => s.close()} width={640}>
  {#if s.step === "target"}
    <div class="col">
      <p class="hint">
        <Info size={14} />
        <span>The playlist with its presentations, their libraries and themes, and the media they use. Media the other Vesper has already isn't sent again.</span>
      </p>
      <div class="cards" data-testid="send-targets">
        {#each s.targets as t (t.id)}
          <button type="button" class="card" disabled={!t.online || s.busy || !s.playlist} onclick={() => void s.pick(t)}>
            <Server size={20} strokeWidth={1.6} />
            <span class="name">{t.name}</span>
            <span class="meta">{hostOf(t.baseUrl)}{t.site ? ` · ${t.site}` : ""}</span>
            <span class="state" class:on={t.online}><span class="dot"></span>{t.online ? "Online" : "Offline"}</span>
          </button>
        {/each}
        <button type="button" class="card other" disabled={s.busy || !s.playlist} onclick={() => void s.another()} data-testid="send-another">
          <Plus size={20} strokeWidth={1.6} />
          <span class="name">Another Vesper…</span>
          <span class="meta">By its address (pairs first if needed)</span>
        </button>
      </div>
      <p class="note">
        {#if s.scanning}<Loader size={12} class="spin" /> Looking for the Vespers this computer is paired with…
        {:else if !s.targets.length}No other paired Vesper found.
        {/if}
        <button type="button" class="link" disabled={s.scanning} onclick={() => void s.scan()}><RefreshCw size={12} /> Look again</button>
      </p>
    </div>
  {:else if s.step === "collection"}
    <div class="col">
      <p class="summary">Into which collection of <strong>{s.target?.name}</strong>?</p>
      <div class="list" role="radiogroup" aria-label="Collection" data-testid="send-collections">
        {#each s.collections as c (c.collection.id)}
          <label class="row" class:sel={s.collection === c.collection.id}>
            <input type="radio" name="send-col" value={c.collection.id} bind:group={s.collection} />
            <span class="name">{c.collection.name}</span>
            <span class="meta">{c.counts.presentations} presentations · {c.counts.playlists} playlists</span>
          </label>
        {/each}
        <label class="row" class:sel={s.collection === NEW_COLLECTION}>
          <input type="radio" name="send-col" value={NEW_COLLECTION} bind:group={s.collection} />
          <span class="name">New collection…</span>
          {#if s.collection === NEW_COLLECTION}<input class="newname" aria-label="New collection's name" bind:value={s.newName} placeholder={s.playlist?.name ?? "Name"} />{/if}
        </label>
      </div>
    </div>
  {:else if s.step === "sending" || s.step === "applying"}
    <div class="col" data-testid="send-progress">
      {#if s.step === "applying"}
        <p class="summary">Importing on {s.target?.name}…</p>
      {:else if s.progress}
        <p class="summary">{stageText(s.progress, source, s.target?.name ?? "")}</p>
        <div class="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progressFraction(s.progress) * 100)}>
          <span style:width={`${Math.round(progressFraction(s.progress) * 100)}%`}></span>
        </div>
        {#if s.progress.total > 0}<p class="note">{bytesText(s.progress.done)} of {bytesText(s.progress.total)}</p>{/if}
      {:else}
        <p class="summary">Starting…</p>
      {/if}
    </div>
  {:else if s.step === "collisions" && s.preview && s.collisions}
    <div class="col" data-testid="send-collisions">
      <p class="summary">Into <strong>{s.target?.name} ▸ {s.collectionName}</strong>: {counts ? classCountsText(counts) : ""}.</p>
      {#if s.omitted}<p class="note">{s.omitted} media file{s.omitted === 1 ? " was" : "s were"} there already and {s.omitted === 1 ? "wasn't" : "weren't"} sent again.</p>{/if}
      <CollisionPanel state={s.collisions} mode="send" onchange={(c) => (s.collisions = c)} />
    </div>
  {/if}
  {#if s.problem}<p class="problem" role="alert"><TriangleAlert size={14} /> <span>{s.problem}</span></p>{/if}

  {#snippet footer()}
    {#if s.step === "target"}
      <Button onclick={() => s.close()}>Cancel</Button>
    {:else if s.step === "collection"}
      <Button onclick={() => s.backToTargets()}>Back</Button>
      <Button variant="primary" disabled={s.busy} onclick={() => void s.send()}>Send</Button>
    {:else if s.step === "sending"}
      <Button onclick={() => s.cancelTransfer()}>Cancel</Button>
    {:else if s.step === "collisions"}
      <Button onclick={() => s.close()}>Cancel</Button>
      <Button variant="primary" disabled={s.busy || !s.ready} title={s.ready ? undefined : "Answer each conflict first"} onclick={() => void s.apply()}>Import There</Button>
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
  .card.other {
    border-style: dashed;
    background: var(--surface-sunk);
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
</style>
