<script lang="ts">
  // "Previous versions" of a media file of the library (lane LIB-UI): what overwrites of its
  // item replaced, newest first (kept for the library trash's days), each with Restore. A
  // restore made against the item's revision as seen; a change since asks first (the conflict
  // prompt).
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import type { CollectionMedia, LibraryVersion } from "$protocol";
  import { Button } from "@vesper/ui";
  import { libraryPage } from "../../state/library.svelte";
  import { versionLine } from "./libraryItems";

  let { media, readOnly }: { media: CollectionMedia; readOnly: boolean } = $props();

  let id = $derived(media.library?.id ?? null);
  let versions = $state.raw<LibraryVersion[] | null>(null);
  let failed = $state(false);
  $effect(() => {
    const item = id;
    void libraryPage.libraryVersion;
    versions = null;
    failed = false;
    if (!item) return;
    let gone = false;
    void libraryPage.libraryVersions(item).then((v) => {
      if (gone) return;
      if (v) versions = v;
      else failed = true;
    });
    return () => {
      gone = true;
    };
  });
</script>

{#if id}
  <h3 class="cap">Previous versions</h3>
  <div class="versions" data-testid="previous-versions">
    {#if failed}
      <p class="muted">Can't be read on this box.</p>
    {:else if !versions}
      <p class="muted">Looking…</p>
    {:else if !versions.length}
      <p class="muted">None: nothing has overwritten this file's settings.</p>
    {:else}
      {#each versions as v (v.id)}
        {@const l = versionLine(v)}
        <div class="v">
          <span class="vt"><span class="who">{l.when} · {l.by}</span><span class="what">{l.what}</span></span>
          <Button size="sm" variant="secondary" icon={RotateCcw} disabled={readOnly} onclick={() => void libraryPage.restoreVersion(v.id, media.library?.rev ?? undefined, `“${media.asset.name}”`)}>Restore</Button>
        </div>
      {/each}
    {/if}
  </div>
{/if}

<style>
  .cap {
    margin: 14px 0 6px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .versions {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .muted {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-meta);
  }
  .v {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .vt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    font-size: var(--fs-xs);
    color: var(--text-2);
  }
  .who {
    color: var(--text);
  }
  .what {
    color: var(--text-meta);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
