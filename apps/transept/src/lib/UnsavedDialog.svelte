<script lang="ts">
  // The unsaved-changes question (unsaved.svelte.ts): Save / Discard / Cancel.
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import { unsaved } from "./unsaved.svelte";
</script>

{#if unsaved.asking}
  <Dialog title="Save your changes?" width={440} escape onclose={() => unsaved.cancel()}>
    <p class="text" data-testid="unsaved-prompt">Your changes to {unsaved.asking.guard.what()} aren't saved yet.</p>
    {#snippet footer()}
      <Button onclick={() => unsaved.cancel()} data-testid="unsaved-cancel">Cancel</Button>
      <Button variant="danger" disabled={unsaved.saving} onclick={() => unsaved.discard()} data-testid="unsaved-discard">Discard</Button>
      <Button variant="primary" disabled={unsaved.saving} onclick={() => void unsaved.save()} data-testid="unsaved-save">Save</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .text {
    margin: 0;
    line-height: 1.5;
  }
</style>
