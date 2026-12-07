<script lang="ts">
  // Version history (the editor's Presentation inspector ▸ Version History…): a presentation's
  // earlier versions on the Codex, newest first, with who replaced each; Restore makes one the
  // presentation again as a new change (what it replaces is kept as a version too, so a restore
  // can be undone the same way). state/packages (versionHistory), server/packages.
  import History from "lucide-svelte/icons/history";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog } from "@vesper/ui";
  import { bytesText, versionBy, versionTime } from "../server/packages";
  import { versionHistory as h } from "../state/packages.svelte";

  let list = $derived(h.list);
  let settings = $derived(list?.settings);
</script>

<Dialog title={`Version History: ${h.target?.name ?? ""}`} onclose={() => h.close()} width={560}>
  <div class="col">
    {#if !list}
      <!-- (A failed load shows its problem below, not "Loading…" forever.) -->
      {#if !h.problem}<p class="note">Loading…</p>{/if}
    {:else if list.versions.length === 0}
      <p class="empty"><History size={18} strokeWidth={1.5} /> <span>No earlier versions yet. One is kept when it changes, at most one every {settings?.minIntervalMinutes ?? 10} minutes.</span></p>
    {:else}
      <ol class="versions" aria-label="Earlier versions">
        {#each list.versions as v, i (v.id)}
          <li class:restored={h.restored === v.id}>
            <div class="what">
              <span class="when">{versionTime(v.savedAt)}</span>
              <span class="meta">“{v.name || "Untitled"}” · {bytesText(v.size)} · replaced by {versionBy(v)}{#if i === 0 && h.restored} (before the restore){/if}</span>
            </div>
            {#if v.revision === list.current}
              <span class="same">Same as now</span>
            {:else}
              <Button size="sm" disabled={h.busy || !list.current} onclick={() => void h.restore(v.id)} data-testid="version-restore">Restore</Button>
            {/if}
          </li>
        {/each}
      </ol>
      <p class="note">
        Restoring keeps the presentation where it is (its library) and keeps what it replaces as a version. Up to {settings?.keep} versions are kept for
        {settings?.maxAgeDays} days.
      </p>
    {/if}
    {#if list && !list.current}<p class="warn"><TriangleAlert size={14} /> <span>It was deleted: restore it from the trash first.</span></p>{/if}
    {#if h.problem}<p class="warn" role="alert"><TriangleAlert size={14} /> <span>{h.problem}</span></p>{/if}
  </div>

  {#snippet footer()}
    <Button variant="primary" onclick={() => h.close()}>Done</Button>
  {/snippet}
</Dialog>

<style>
  .col {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .versions {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 360px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .versions li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
  }
  .versions li:last-child {
    border-bottom: 0;
  }
  .versions li.restored {
    background: var(--accent-sel);
  }
  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .when {
    font-weight: 600;
    color: var(--text);
  }
  .meta,
  .note,
  .same {
    font-size: 12px;
    color: var(--text-meta);
    margin: 0;
  }
  .meta {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty,
  .warn {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: 0;
    font-size: 13px;
    color: var(--text-2);
  }
  .warn {
    color: var(--warn);
    font-size: 12px;
  }
</style>
