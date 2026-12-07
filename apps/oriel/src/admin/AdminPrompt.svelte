<script lang="ts">
  // The admin panel's questions: a confirmation, or a line of text.
  import { untrack } from "svelte";
  import { Button, Dialog } from "@vesper/ui";
  import type { AdminState } from "./admin.svelte";

  let { admin }: { admin: AdminState } = $props();
  const p = untrack(() => admin.prompt)!;
  let value = $state(p.kind === "text" ? p.value : "");

  function submit(e: SubmitEvent) {
    e.preventDefault();
    admin.answer(p.kind === "text" ? value : true);
  }
</script>

<Dialog title={p.title} onclose={() => admin.answer(null)} width={460} escape>
  <form id="admin-prompt" onsubmit={submit}>
    {#if p.kind === "confirm"}
      <p>{p.message}</p>
    {:else}
      <!-- svelte-ignore a11y_autofocus -->
      <label>{p.label}<input type="text" bind:value autofocus /></label>
    {/if}
  </form>
  {#snippet footer()}
    <Button onclick={() => admin.answer(null)}>Cancel</Button>
    <Button variant={p.kind === "confirm" && p.danger ? "danger" : "primary"} type="submit" form="admin-prompt">{p.confirm}</Button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  label {
    display: grid;
    grid-template-columns: 90px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
</style>
