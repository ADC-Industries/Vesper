<script lang="ts">
  // A delete's questions in one dialog (shell.askDelete): what happens to a folder's or bin's
  // contents (only the choices the server allows for it), then, in a collection synced with
  // other campuses, the owner's question "only here, or at all synced locations?" with
  // "Only here" the default button. Not synced: one Delete button. Also asks the scope of taking
  // items out of a bin (`act`), only when synced.
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import type { DeleteContents } from "$protocol";
  import { shell } from "../state/shell.svelte";
  import { contentsLabel, contentsOptions, scopeQuestion } from "../contentChoices";

  const ask = $derived(shell.deleteAsk!);
  const options = $derived(ask.contents ? contentsOptions(ask.contents.holder) : []);
  // A playlist folder's contents move into a folder; a bin's or bin folder's items into a bin.
  const targetWord = $derived(ask.contents?.holder === "playlistFolder" ? "folder" : "bin");
  let contents = $state<DeleteContents | null>(null);
  let to = $state("");
  $effect(() => {
    if (ask.contents && contents === null) contents = options[0] ?? null;
    if (!to && ask.contents?.targets[0]) to = ask.contents.targets[0].value;
  });
  /** A move needs somewhere to go (a playlist folder's "" is the top level). */
  const ready = $derived(!ask.contents || (contents !== null && (contents !== "move" || ask.contents.targets.some((t) => t.value === to))));

  function finish(everywhere: boolean | null) {
    const req = shell.deleteAsk;
    if (!req) return;
    shell.deleteAsk = null;
    if (everywhere === null) return req.resolve(null);
    req.resolve({
      everywhere,
      ...(req.contents && contents ? { contents, ...(contents === "move" ? { to: to || null } : {}) } : {}),
    });
  }
</script>

<Dialog title={ask.title} onclose={() => finish(null)} width={480}>
  <div class="body" data-testid="delete-dialog">
    <p>{ask.message}</p>
    {#if ask.contents}
      <div class="q">
        <p class="what">{ask.contents.what} What should happen to {ask.contents.holder === "bin" ? "its items" : "them"}?</p>
        <div class="list" role="radiogroup" aria-label="What happens to the contents">
          {#each options as o (o)}
            <label class="row" class:sel={contents === o}>
              <input type="radio" name="delete-contents" value={o} bind:group={contents} disabled={o === "move" && !ask.contents.targets.length} />
              <span>{contentsLabel(o, targetWord)}</span>
            </label>
          {/each}
        </div>
        {#if contents === "move"}
          {#if ask.contents.targets.length}
            <Select options={ask.contents.targets} bind:value={to} label={`Move them to which ${targetWord}`} />
          {:else}
            <p class="meta">There is no other {targetWord} to move them to.</p>
          {/if}
        {/if}
      </div>
    {/if}
    {#if ask.campuses}
      <p class="scope" data-testid="delete-scope">{scopeQuestion(ask.campuses, ask.act)}</p>
    {/if}
  </div>
  {#snippet footer()}
    <Button onclick={() => finish(null)}>Cancel</Button>
    {#if ask.campuses}
      <Button variant="danger" disabled={!ready} onclick={() => finish(true)}>At all synced locations</Button>
      <Button variant="primary" disabled={!ready} onclick={() => finish(false)} {@attach (n: HTMLButtonElement) => queueMicrotask(() => n.focus())}>Only here</Button>
    {:else}
      <Button variant="danger" disabled={!ready} onclick={() => finish(false)} {@attach (n: HTMLButtonElement) => queueMicrotask(() => n.focus())}>Delete</Button>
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
  .q {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .what {
    font-weight: 600;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r-control, 6px);
    cursor: pointer;
  }
  .row.sel {
    background: var(--surface-raised);
  }
  .scope {
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }
  .meta {
    color: var(--text-meta);
  }
</style>
