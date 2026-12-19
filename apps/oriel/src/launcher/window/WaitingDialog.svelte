<script lang="ts">
  // An app's update waits until the app is closed (it is open on this PC): "Vesper Oriel is
  // open. Close it and update now?" with Close and update / Later. The tray app brings the window
  // to the front for it; Esc is Later.
  import { onMount } from "svelte";
  import type { WaitingAsk } from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, ask }: { st: LauncherState; ask: WaitingAsk } = $props();
  let go = $state<HTMLButtonElement | null>(null);
  let busy = $state(false);
  onMount(() => go?.focus());
  const answer = (a: "closeAndUpdate" | "later") => {
    busy = true;
    void st.act(() => st.answerWaiting(ask.product, a)).finally(() => (busy = false));
  };
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && !busy && answer("later")} />

<div class="scrim">
  <div role="alertdialog" aria-modal="true" aria-labelledby="wait-t" aria-describedby="wait-b" class="dialog calm" data-testid="waiting-dialog">
    <h2 id="wait-t">{ask.title}</h2>
    <p id="wait-b" class="p">{ask.text}</p>
    <div class="row" style="justify-content:flex-end">
      <button type="button" class="btn" data-act="waiting-later" disabled={busy} onclick={() => answer("later")}>Later</button><button
        type="button"
        class="btn pri"
        data-act="waiting-close"
        disabled={busy}
        bind:this={go}
        onclick={() => answer("closeAndUpdate")}>Close and update</button
      >
    </div>
  </div>
</div>
