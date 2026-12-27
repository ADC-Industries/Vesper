<script lang="ts">
  // The Library's sync panel, in the collections card (on a box showing its own Codex in a
  // site): the active collection synced both ways with one of the site server's (newer edits
  // win; the other is kept in the history or as a "(conflict)" copy, flagged here until
  // dismissed; deletes go to the trash), or linking it.
  import { onMount } from "svelte";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import ArrowLeftRight from "lucide-svelte/icons/arrow-left-right";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Select } from "@vesper/ui";
  import { codexes } from "../../state/codexes.svelte";
  import { syncLinks } from "../../state/syncLinks.svelte";
  import { conflictText, syncLine } from "../../server/syncLinks";

  let { collection, readOnly = false }: { collection: { id: string; name: string } | null; readOnly?: boolean } = $props();

  onMount(() => void syncLinks.load());
  $effect(() => {
    // (The Codexes known: links and, unlinked, the site's collections to pick.)
    if (codexes.current) void syncLinks.load();
  });

  let link = $derived(syncLinks.of(collection?.id));
  let site = $derived(syncLinks.site);
  let line = $derived(link ? syncLine(link, Date.now()) : null);
</script>

{#if syncLinks.available && collection && site}
  <span class="cap gap">Sync</span>
  <div class="sync" data-testid="sync-panel">
    {#if link}
      <div class="row">
        <ArrowLeftRight size={14} strokeWidth={2} aria-hidden="true" />
        <span class="what"><strong>{collection.name}</strong> ⇄ {link.serverName} ▸ {link.remoteName}</span>
      </div>
      <span class="meta" class:warn={line?.problem}>{line?.text}</span>
      {#if link.conflicts.length}
        <div class="conflicts" data-testid="sync-conflicts">
          <span class="ctitle"><TriangleAlert size={13} aria-hidden="true" /> {link.conflicts.length === 1 ? "1 conflict" : `${link.conflicts.length} conflicts`}</span>
          {#each link.conflicts as c (c.doc + c.at)}
            <span class="conflict">{conflictText(c, link.serverName)}</span>
          {/each}
          <button type="button" class="link" disabled={syncLinks.busy} onclick={() => void syncLinks.dismiss(link!)}>Dismiss</button>
        </div>
      {/if}
      <div class="actions">
        <button type="button" class="link" disabled={syncLinks.busy} onclick={() => void syncLinks.run(link!)}><RefreshCw size={12} aria-hidden="true" /> Sync now</button>
        <button type="button" class="link" disabled={syncLinks.busy || readOnly} onclick={() => void syncLinks.unlink(link!)}>Unlink</button>
      </div>
    {:else if syncLinks.remote}
      <span class="meta">Sync <strong>{collection.name}</strong> both ways with a collection of {site.name}'s Codex:</span>
      <div class="actions">
        <Select
          label={`Collection of ${site.name}'s Codex`}
          options={syncLinks.remote.map((c) => ({ value: c.collection.id, label: c.collection.name ?? "Untitled" }))}
          bind:value={syncLinks.pick}
        />
        <Button variant="primary" size="sm" disabled={syncLinks.busy || readOnly || !syncLinks.pick} onclick={() => void syncLinks.link(collection.id)}>Sync</Button>
      </div>
      <span class="meta">Newer edits win; the other is kept. Deletes go to the trash.</span>
    {:else}
      <button type="button" class="link" disabled={readOnly || !site.online} onclick={() => void syncLinks.loadRemote()} data-testid="sync-start"><ArrowLeftRight size={12} aria-hidden="true" /> Sync with {site.name}'s Codex…</button>
    {/if}
    {#if syncLinks.problem}<span class="meta warn">{syncLinks.problem}</span>{/if}
  </div>
{/if}

<style>
  .cap {
    margin: 4px 0 0;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .sync {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    background: var(--surface-overlay);
  }
  .row {
    display: flex;
    gap: 6px;
    align-items: center;
    font-size: 12.5px;
    color: var(--text);
  }
  .what {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.4;
  }
  .warn {
    color: var(--danger-text);
  }
  .conflicts {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 4px 6px;
    border-left: 2px solid var(--warn-text, var(--danger-text));
  }
  .ctitle {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    font-size: var(--fs-xs);
    font-weight: 700;
    color: var(--warn-text, var(--danger-text));
  }
  .conflict {
    font-size: var(--fs-xs);
    color: var(--text);
    line-height: 1.4;
  }
  .actions {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .actions :global(select) {
    flex: 1;
    min-width: 0;
  }
  .link {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-link);
    font-size: var(--fs-sm);
  }
  .link:hover:not(:disabled) {
    color: var(--accent-link-hover);
    text-decoration: underline;
  }
</style>
