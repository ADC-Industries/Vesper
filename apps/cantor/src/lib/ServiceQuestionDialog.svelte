<script lang="ts">
  // One question before Cantor is turned off (`changeService`, `@vesper/client`): who and what
  // uses it, then what stops. Cancel has the focus.
  import type { ServiceQuestion } from "@vesper/client";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";

  let { q, onanswer }: { q: ServiceQuestion; onanswer: (yes: boolean) => void } = $props();
  const focus = (n: HTMLElement) => queueMicrotask(() => n.focus());
</script>

<Dialog title={q.title} onclose={() => onanswer(false)} width={440} escape>
  <div data-testid="service-question" data-step={q.step}>
    <p>{q.text}</p>
    {#if q.uses.length}
      <ul>
        {#each q.uses as u, i (i)}<li>{u}</li>{/each}
      </ul>
    {/if}
  </div>
  {#snippet footer()}
    <Button onclick={() => onanswer(false)} {@attach focus}>Cancel</Button>
    <Button variant="danger" onclick={() => onanswer(true)} data-testid="service-yes">{q.confirm}</Button>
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
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
</style>
