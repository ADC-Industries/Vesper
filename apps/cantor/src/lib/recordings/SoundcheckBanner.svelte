<script lang="ts">
  // The always-visible banner while a virtual soundcheck is on (Cantor Live): the room hears a
  // recording, not the stage. On every page, under the header; "End soundcheck" puts the
  // stage back at once.
  import Disc from "lucide-svelte/icons/disc-3";
  import Button from "@vesper/ui/Button.svelte";
  import { session } from "../session.svelte";
  import { recorder } from "./recorder.svelte";
  import { soundcheck } from "./recordings";

  let sc = $derived(recorder.soundcheck);
  let title = $derived(
    sc ? (recorder.list?.recordings.find((r) => r.name === sc.name)?.title ?? sc.name) : "",
  );
  let kept = $derived(sc ? sc.live.filter(Boolean).length : 0);
  // The title is the list's (a rename); on another page the list may not be read yet.
  $effect(() => {
    if (sc && !recorder.list) void recorder.refresh();
  });

  async function end() {
    await recorder.run(() => session.command([soundcheck(null)]));
  }
</script>

{#if sc}
  <div class="banner" role="alert" data-testid="soundcheck-banner">
    <Disc size={18} aria-hidden="true" />
    <strong>Virtual soundcheck</strong>
    <span>
      The room hears the recording “{title}”, not the stage{kept ? ` (${kept} ${kept === 1 ? "channel" : "channels"} kept live)` : ""}.
      {sc.playing ? "Playing." : "Paused."}
    </span>
    <span class="spacer"></span>
    {#if session.page !== "recordings"}
      <Button size="sm" variant="ghost" onclick={() => session.go("recordings")}>Transport</Button>
    {/if}
    <Button size="sm" variant="primary" disabled={recorder.busy} onclick={end} data-testid="end-soundcheck">End soundcheck</Button>
  </div>
{/if}

<style>
  .banner {
    flex: none;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    padding: 8px 12px;
    background: color-mix(in srgb, var(--warn) 22%, var(--surface-panel));
    border-bottom: 2px solid var(--warn);
    color: var(--text-strong);
  }
  .spacer {
    flex: 1;
  }
</style>
