<script lang="ts">
  // The header's Record button (Cantor Live): Record starts a multitrack recording of the
  // channels the Recordings page chose (every channel on the desk by default); while the desk
  // records it shows the time running, and Stop asks once more before it ends the recording.
  import Circle from "lucide-svelte/icons/circle";
  import Square from "lucide-svelte/icons/square";
  import { session } from "../session.svelte";
  import { recorder } from "./recorder.svelte";
  import { clockNow, clockText } from "./recordings";

  let rec = $derived(recorder.recording);
  let sc = $derived(recorder.soundcheck);
  let elapsed = $derived(rec ? clockNow(rec.position, session.deskReadAt, recorder.now) : 0);
  let confirming = $state(false);
  let disarm: ReturnType<typeof setTimeout> | null = null;

  $effect(() => recorder.follow());

  async function press() {
    if (recorder.busy) return;
    if (!rec) {
      await recorder.start();
      return;
    }
    if (!confirming) {
      confirming = true;
      if (disarm) clearTimeout(disarm);
      disarm = setTimeout(() => (confirming = false), 3000);
      return;
    }
    confirming = false;
    await recorder.stop();
  }

  let title = $derived(
    rec
      ? confirming
        ? "Click again to stop the recording"
        : `Recording “${rec.name}”: ${rec.tracks} ${rec.tracks === 1 ? "track" : "tracks"}. Click to stop`
      : sc
        ? "No recording during a soundcheck of a recording: end the soundcheck first"
        : `Record ${recorder.channels === null ? "every channel on the desk" : `${recorder.chosen.length} chosen channels`} (Recordings page: which channels)`,
  );
</script>

<button
  class="rec"
  class:on={!!rec}
  class:confirm={confirming}
  disabled={recorder.busy || (!rec && !!sc)}
  {title}
  aria-label={rec ? (confirming ? "Confirm: stop recording" : "Stop recording") : "Record"}
  onclick={press}
  data-testid="record-button"
>
  {#if rec}
    <Square size={12} fill="currentColor" aria-hidden="true" />
    <span>{confirming ? "Stop?" : "Stop"}</span>
    <span class="time" data-testid="record-time">{clockText(elapsed)}</span>
  {:else}
    <Circle size={12} fill="currentColor" class="dot" aria-hidden="true" />
    <span>Record</span>
  {/if}
</button>

<style>
  .rec {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 12px;
    border-radius: var(--r-pill);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
    font-weight: 600;
    white-space: nowrap;
  }
  .rec :global(.dot) {
    color: var(--danger);
  }
  .rec:hover:not(:disabled) {
    border-color: var(--line-hover);
  }
  .rec:disabled {
    opacity: 0.5;
  }
  .rec.on {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
    animation: pulse 2s ease-in-out infinite;
  }
  .rec.confirm {
    animation: none;
    outline: 2px solid var(--text-strong);
  }
  .time {
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    min-width: 4ch;
  }
  @keyframes pulse {
    50% {
      background: color-mix(in srgb, var(--danger) 75%, black);
    }
  }
</style>
