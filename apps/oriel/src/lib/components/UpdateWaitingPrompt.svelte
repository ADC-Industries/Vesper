<script lang="ts">
  // "Vesper Oriel is open. Close it and update now?": Oriel's update waits on this PC until Oriel
  // is closed (the Launcher can't replace the program of an open app). Oriel asks itself, so the
  // Launcher's tray doesn't ask too (lib/updateWaiting.ts). Close and update: Oriel closes, the
  // Launcher updates it and opens it again. Later (or Esc): asked again only when the update is
  // started again. Desktop app only. Close and update first saves the Reflow typing; when it
  // can't be saved (offline, someone else's lock, a conflict) Oriel says so and stays open.
  import { onMount } from "svelte";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import type { WaitingUpdate } from "$protocol";
  import { shellCommand } from "../tauri";
  import { session } from "../state/session.svelte";
  import { UpdateWaiting, asks, text, title } from "../updateWaiting";

  let w = $state<WaitingUpdate | null>(null);
  let busy = $state(false);
  /** Why Close and update didn't close (Reflow typing not saved). */
  let unsaved = $state<string | null>(null);
  const u = new UpdateWaiting(shellCommand, (x) => (w = x));

  onMount(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let gone = false;
    const next = async () => {
      const ms = await u.tick();
      if (!gone) timer = setTimeout(() => void next(), ms);
    };
    timer = setTimeout(() => void next(), 1_000);
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  });

  async function answer(a: "closeAndUpdate" | "later") {
    busy = true;
    try {
      unsaved = await u.answer(a, () => session.saveEdits());
    } catch {
      // The Launcher went away: nothing to answer any more.
      w = null;
    } finally {
      busy = false;
    }
  }
</script>

{#if asks(w)}
  <Dialog title={title()} onclose={() => !busy && void answer("later")} width={480} escape>
    <p class="text" data-testid="update-waiting">{text(w.to)}</p>
    {#if unsaved}<p class="text unsaved" role="alert" data-testid="update-unsaved">{unsaved}</p>{/if}
    {#snippet footer()}
      <Button onclick={() => void answer("later")} disabled={busy}>Later</Button>
      <Button variant="primary" onclick={() => void answer("closeAndUpdate")} disabled={busy}>Close and update</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .text {
    margin: 0;
    line-height: 1.5;
  }
  .unsaved {
    margin-top: 10px;
    color: var(--warn, var(--text-meta));
  }
</style>
