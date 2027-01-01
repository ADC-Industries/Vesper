<script lang="ts">
  // The app's questions: a confirmation (with a list when a lot is at stake: Cancel then has the
  // focus), or a line of text.
  import { untrack } from "svelte";
  import { Button, Dialog } from "@vesper/ui";
  import type { AppState } from "./app.svelte";

  let { app }: { app: AppState } = $props();
  const p = untrack(() => app.prompt)!;
  let value = $state(p.kind === "text" ? p.value : "");

  const focus = (n: HTMLElement) => queueMicrotask(() => n.focus());

  function submit(e: SubmitEvent) {
    e.preventDefault();
    app.answer(p.kind === "text" ? value : true);
  }
</script>

<Dialog title={p.title} onclose={() => app.answer(null)} width={460} escape>
  <form id="app-prompt" onsubmit={submit}>
    {#if p.kind === "confirm"}
      <p>{p.message}</p>
      {#if p.list?.length}
        <ul>
          {#each p.list as line, i (i)}<li>{line}</li>{/each}
        </ul>
      {/if}
    {:else}
      <!-- svelte-ignore a11y_autofocus -->
      <label>{p.label}<input type="text" bind:value autofocus /></label>
    {/if}
  </form>
  {#snippet footer()}
    <Button onclick={() => app.answer(null)} {@attach p.kind === "confirm" && p.list ? focus : undefined}>Cancel</Button>
    <Button variant={p.kind === "confirm" && p.danger ? "danger" : "primary"} type="submit" form="app-prompt">{p.confirm}</Button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  ul {
    margin: 10px 0 0;
    padding: 10px 12px 10px 28px;
    border-radius: var(--r-card);
    background: var(--live-soft);
    color: var(--text);
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
  label {
    display: grid;
    grid-template-columns: 90px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
</style>
