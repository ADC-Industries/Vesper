<script lang="ts">
  // The footer's status line (CantorConsoleB): how the desk stands on the left; its sample rate,
  // block size and round trip, and the DSP's load, on the right while it runs; with the
  // console, where the inputs come from (stage boxes, Vesper, …) and the in-ears; the desk
  // falling behind real time (a quiet warning while it is, the last time's figures after).
  import StatusDot from "@vesper/ui/StatusDot.svelte";
  import { session } from "./session.svelte";
  import { behindLine, deskLine, engineLine, type MainState } from "./logic";
  import { iemLine, sourcesLine } from "./console/status";

  let { view }: { view: MainState } = $props();
  let desk = $derived(deskLine(view));
  // The desk's format and load only with the pages (not over Cantor off, not allowed, no Cantor).
  let engine = $derived(engineLine(view.kind === "on" ? session.deskInfo : null));
  let deskView = $derived(view.kind === "on" ? session.deskView : null);
  let sources = $derived(sourcesLine(deskView));
  let iem = $derived(iemLine(deskView));
  let behind = $derived(view.kind === "on" ? behindLine(session.cantor?.behind) : null);
</script>

<footer class="status" data-testid="status-line">
  <span class="item"><StatusDot status={desk.status} />{desk.text}</span>
  {#if behind}<span class="item behind" class:now={behind.status === "warn"} title={behind.title} data-testid="status-behind"><StatusDot status={behind.status} />{behind.text}</span>{/if}
  {#if sources}<span class="item" title="Where the desk's inputs come from" data-testid="status-sources">{sources}</span>{/if}
  {#if iem}<span class="item" data-testid="status-iem">{iem}</span>{/if}
  <div class="spacer"></div>
  {#if engine.format}<span class="item">{engine.format}</span>{/if}
  {#if engine.dsp}<span class="item">{engine.dsp}</span>{/if}
</footer>

<style>
  .status {
    flex: none;
    height: 28px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 0 14px;
    background: var(--surface-panel);
    border-top: 1px solid var(--line);
    color: var(--text-label);
    font-size: 12px;
    white-space: nowrap;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .behind.now {
    color: var(--warn);
  }
  .spacer {
    flex: 1;
  }
</style>
