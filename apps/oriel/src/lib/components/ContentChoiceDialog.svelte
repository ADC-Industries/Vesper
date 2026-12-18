<script lang="ts">
  // The choice between this campus's version of a document and another campus's
  // (contentChoices.dialog): what happened in one sentence, both sides side by side, "Load
  // their copy" or "Keep mine (overwrite)"; after loading theirs, Undo puts this campus's
  // version back from the history. A held document (a newer Vesper's) says so, no buttons.
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import { contentChoices } from "../state/contentChoices.svelte";
  import { HELD_SENTENCE, campusOf, kindWord, sideLines, whySentence } from "../contentChoices";
  import { shortTime } from "../pages/library/logic";

  const d = $derived(contentChoices.dialog!);
  const when = (t: string | number) => shortTime(typeof t === "number" ? new Date(t).toISOString() : t);
  const title = $derived(
    d.entry.type === "held" ? `“${d.entry.held.name}”` : `Two versions of this ${kindWord(d.entry.choice.kind)}`,
  );
</script>

<Dialog title={title} onclose={() => contentChoices.close()} width={560}>
  <div class="body" data-testid="choice-dialog">
    {#if d.entry.type === "held"}
      <p>{HELD_SENTENCE}</p>
    {:else if d.loaded}
      <p>Loaded {campusOf(d.entry.choice, d.entry.campuses)}'s copy of “{d.loaded.name}”.{d.loaded.undo ? " Your version is kept in its history." : ""}</p>
    {:else}
      {@const c = d.entry.choice}
      <p>{whySentence(c, d.entry.campuses)}</p>
      <div class="sides">
        <section class="side" aria-label="This campus's version">
          <h3>Here</h3>
          <strong class="name">{c.mine?.name ?? "—"}</strong>
          {#each sideLines(c.kind, "mine", c.mine, when) as line (line)}<span class="meta">{line}</span>{/each}
        </section>
        <section class="side" aria-label="The other campus's version">
          <h3>{campusOf(c, d.entry.campuses)}</h3>
          <strong class="name">{c.theirs?.name ?? "—"}</strong>
          {#each sideLines(c.kind, "theirs", c.theirs, when) as line (line)}<span class="meta">{line}</span>{/each}
        </section>
      </div>
    {/if}
    {#if contentChoices.error}<p class="err">{contentChoices.error}</p>{/if}
  </div>
  {#snippet footer()}
    {#if d.entry.type === "held"}
      <Button onclick={() => contentChoices.close()}>Close</Button>
    {:else if d.loaded}
      {#if d.loaded.undo}<Button disabled={contentChoices.busy} onclick={() => void contentChoices.undoLoad()}>Undo</Button>{/if}
      <Button variant="primary" onclick={() => contentChoices.close()}>Done</Button>
    {:else}
      <Button onclick={() => contentChoices.close()}>Later</Button>
      <Button variant="danger" disabled={contentChoices.busy || !d.entry.choice.mine} onclick={() => void contentChoices.choose("mine")}>Keep mine (overwrite)</Button>
      <Button variant="primary" disabled={contentChoices.busy || !d.entry.choice.theirs} onclick={() => void contentChoices.choose("theirs")}>Load their copy</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  p {
    margin: 0;
    line-height: 1.45;
  }
  .sides {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    min-width: 0;
  }
  h3 {
    margin: 0 0 2px;
    font-size: var(--fs-xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-label);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    color: var(--text-meta);
    font-size: var(--fs-sm, var(--fs));
  }
  .err {
    color: var(--live);
  }
</style>
