<script lang="ts">
  // The Duplicates screen (lane LIB-UI), opened from the media browser: the media library's
  // copies of the same file, one group per file, the copy to keep pre-selected with the reason
  // (the library's suggestion, which prefers the copy Vesper's media use) and the person free to
  // pick another; "Merge" per group and "Merge all shown". Nothing merges by itself. Copies the
  // library may not change (a share it only reads) are shown with why and left alone; a merge's
  // refusals show the library's reason. "Still looking at N files" while it hashes.
  import CopyCheck from "lucide-svelte/icons/copy-check";
  import type { Connection } from "@vesper/client";
  import type { DuplicateGroup } from "$protocol";
  import { Button, Dialog, EmptyState } from "@vesper/ui";
  import { CodexClient } from "../../server/codex";
  import { libraryPage } from "../../state/library.svelte";
  import { keeperOf, mergeBody, mergeLine, sizeText, stillLooking, usesText } from "./libraryItems";

  let { conn, readOnly }: { conn: Connection; readOnly: boolean } = $props();

  let codex = $derived(new CodexClient(conn.rest));
  let d = $derived(libraryPage.duplicates);
  let groups = $derived(d?.groups ?? []);
  let open = $derived(groups.filter((g) => !libraryPage.merged[g.sha256] && mergeBody(g, keeperOf(g, libraryPage.keepers[g.sha256]))));
  let busyGroup = $state<string | null>(null);

  function ending(path: string): string {
    return /\.([A-Za-z0-9]{1,8})$/.exec(path)?.[1]?.toLowerCase() ?? "bin";
  }
  function name(path: string): string {
    return path.split("/").pop() ?? path;
  }
  function folder(path: string): string {
    const i = path.lastIndexOf("/");
    return i > 0 ? path.slice(0, i) : "(top folder)";
  }
  function pick(g: DuplicateGroup, id: string) {
    libraryPage.keepers = { ...libraryPage.keepers, [g.sha256]: id };
  }
  async function merge(g: DuplicateGroup) {
    busyGroup = g.sha256;
    try {
      await libraryPage.mergeGroup(g);
    } finally {
      busyGroup = null;
    }
  }
  function close() {
    libraryPage.duplicatesOpen = false;
    if (Object.keys(libraryPage.merged).length) void libraryPage.loadMedia();
  }
</script>

{#if libraryPage.duplicatesOpen}
  <Dialog title="Duplicates" onclose={close} width={820} escape>
    <div class="dups" data-testid="duplicates">
      <p class="intro">The media library holds these files more than once. Pick the copy to keep and merge the others into it: everything that used a merged copy plays the kept one, nothing else changes. A merged copy's file goes into the library's trash.</p>
      {#if d && stillLooking(d.unhashed)}<p class="looking" role="status">{stillLooking(d.unhashed)}</p>{/if}
      {#if libraryPage.duplicatesError}
        <p class="error" role="alert">Couldn't read the duplicates: {libraryPage.duplicatesError}</p>
      {:else if !d}
        <p class="muted">Looking…</p>
      {:else if !groups.length}
        <EmptyState icon={CopyCheck} title="No duplicates">
          {d.unhashed ? "None found so far. Files still being read may show up here later." : "Every media file is in the library once."}
        </EmptyState>
      {:else}
        <div class="groups">
          {#each groups as g (g.sha256)}
            {@const keep = keeperOf(g, libraryPage.keepers[g.sha256])}
            {@const done = libraryPage.merged[g.sha256]}
            {@const first = g.copies[0]!}
            <section class="group" aria-label={`Copies of ${name(first.path)}`}>
              <header>
                <span class="thumb">{#if first.kind !== "sound"}<img src={codex.blobThumbnailUrl(g.sha256, ending(first.path))} alt="" loading="lazy" draggable="false" />{/if}</span>
                <span class="gt">
                  <span class="gname">{name(first.path)}</span>
                  <span class="gsub">{g.copies.length} copies · {sizeText(first.size)} each</span>
                  {#if !done}<span class="why">{keep === g.suggest ? `Keeping the suggested copy: ${g.suggestWhy}` : "Keeping the copy you picked."}</span>{/if}
                </span>
                {#if done}
                  <span class="done" role="status">{mergeLine(done)}</span>
                {:else}
                  <Button size="sm" variant="primary" disabled={readOnly || libraryPage.busy || busyGroup !== null || !mergeBody(g, keep)} onclick={() => merge(g)}>{busyGroup === g.sha256 ? "Merging…" : "Merge"}</Button>
                {/if}
              </header>
              <div class="copies" role="radiogroup" aria-label="The copy to keep">
                {#each g.copies as c (c.id)}
                  {@const refused = done?.refused.find((r) => r.id === c.id)}
                  {@const gone = done?.merged.includes(c.id)}
                  <label class="copy" class:keep={c.id === keep} class:gone>
                    <input type="radio" name={`keep-${g.sha256}`} checked={c.id === keep} disabled={!!done || readOnly} onchange={() => pick(g, c.id)} />
                    <span class="cmain">
                      <span class="cpath" title={c.path}>{folder(c.path)} / {name(c.path)}</span>
                      <span class="cuse">{usesText(c)}</span>
                    </span>
                    <span class="ctags">
                      {#if c.id === g.suggest}<span class="tag">Suggested</span>{/if}
                      {#if c.id === keep}<span class="tag on">{done ? "Kept" : "Keep"}</span>{/if}
                      {#if gone}<span class="tag">Merged</span>{/if}
                      {#if !c.writable}<span class="tag warn" title="The library may only read the folder this copy is in, so it can't be merged away.">Read-only share</span>{/if}
                    </span>
                    {#if refused}<span class="refused">Not merged: {refused.why}</span>
                    {:else if !c.writable && c.id !== keep}<span class="refused">Stays: the media library may only read the folder this copy is in.</span>{/if}
                  </label>
                {/each}
              </div>
            </section>
          {/each}
        </div>
      {/if}
    </div>
    {#snippet footer()}
      <Button variant="secondary" onclick={() => void libraryPage.loadDuplicates()}>Look again</Button>
      <Button variant="secondary" onclick={close}>Close</Button>
      <Button variant="primary" disabled={readOnly || libraryPage.busy || busyGroup !== null || !open.length} onclick={() => void libraryPage.mergeAll(open)}>
        {open.length > 1 ? `Merge all shown (${open.length})` : "Merge all shown"}
      </Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .dups {
    display: flex;
    flex-direction: column;
    gap: 10px;
    max-height: 62vh;
    overflow-y: auto;
  }
  .intro,
  .muted {
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .looking {
    margin: 0;
    padding: 6px 10px;
    border-radius: var(--r);
    background: var(--surface-well);
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .error {
    margin: 0;
    color: var(--live);
  }
  .groups {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .group {
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-panel);
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
  }
  .thumb {
    flex: none;
    width: 80px;
    aspect-ratio: 16 / 9;
    border-radius: 4px;
    overflow: hidden;
    background: var(--surface-well);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .gt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .gname {
    font-weight: 600;
    color: var(--text-strong);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gsub,
  .why {
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .done {
    font-size: var(--fs-sm);
    color: var(--ok-text);
  }
  .copies {
    display: flex;
    flex-direction: column;
  }
  .copy {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: center;
    gap: 4px 10px;
    padding: 6px 10px;
    cursor: pointer;
  }
  .copy + .copy {
    border-top: 1px solid var(--line);
  }
  .copy.keep {
    background: var(--accent-sel-2);
  }
  .copy.gone {
    opacity: 0.55;
  }
  .cmain {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .cpath {
    font-family: var(--mono);
    font-size: var(--fs-xs);
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cuse {
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .ctags {
    display: flex;
    gap: 4px;
  }
  .tag {
    padding: 0 6px;
    border-radius: 3px;
    background: rgba(0, 0, 0, 0.35);
    font-size: 10px;
    font-weight: 800;
    white-space: nowrap;
  }
  .tag.on {
    background: var(--accent);
    color: var(--text-strong);
  }
  .tag.warn {
    background: var(--live);
    color: var(--live-ink);
  }
  .refused {
    grid-column: 2 / -1;
    font-size: var(--fs-xs);
    color: var(--live);
  }
</style>
