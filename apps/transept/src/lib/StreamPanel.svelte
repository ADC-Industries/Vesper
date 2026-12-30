<script lang="ts">
  // The Switcher page's Stream & record panel (the owner's TranseptMain, right column): the
  // destinations with their state and numbers, the alerts, the recording with the disk's time
  // left, the encoder and a clock. Go live needs a ~0.5 s hold (as Fade to black); ending the
  // stream and stopping the recording ask first. Operators and admins use it.
  import { onMount } from "svelte";
  import Check from "lucide-svelte/icons/check";
  import AlertTriangle from "lucide-svelte/icons/triangle-alert";
  import OctagonX from "lucide-svelte/icons/octagon-x";
  import Pause from "lucide-svelte/icons/pause";
  import Play from "lucide-svelte/icons/play";
  import Settings from "lucide-svelte/icons/settings";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import type { TranseptDestination, TranseptStreamStatus } from "$protocol";
  import { session } from "./session.svelte";
  import { hasStreams, streams } from "./streams.svelte";
  import { airClock, alertAbout, cantGoLive, clock, diskLeft, isosText, liveIds, recordingState, sortedAlerts, streamNumbers, streamState, streamWhy, toGoLive, type Tone } from "./streams";
  import HoldButton from "./HoldButton.svelte";

  let { enabled }: { enabled: boolean } = $props();

  let settings = $derived(streams.settings);
  let status = $derived(streams.status);
  let destinations = $derived(settings?.destinations ?? []);
  let byId = $derived(new Map((status?.streams ?? []).map((s) => [s.destination, s])));
  let names = $derived(new Map(destinations.map((d) => [d.id, d.name])));
  let live = $derived(liveIds(status));
  let rec = $derived(status?.recording);
  let recState = $derived(recordingState(rec));
  let air = $derived(airClock(status));
  let alerts = $derived(sortedAlerts(status?.alerts ?? []));
  let disk = $derived(diskLeft(status?.disk));
  let encoder = $derived(settings?.encoder?.label ?? status?.streams[0]?.encoder ?? rec?.encoder ?? null);
  let noEncoder = $derived(!!settings && !settings.encoder);

  /** Ticks changed here (else each destination's `selected`). */
  let ticks = $state.raw(new Map<string, boolean>());
  let ticked = $derived(new Set(destinations.filter((d) => ticks.get(d.id) ?? d.selected).map((d) => d.id)));
  let starting = $derived(toGoLive(destinations, ticked, status));
  let blocked = $derived(destinations.filter((d) => starting.includes(d.id)).map(cantGoLive).filter((x): x is string => !!x));

  let confirm = $state<"stream" | "recording" | null>(null);

  let now = $state(new Date());
  onMount(() => {
    const t = setInterval(() => (now = new Date()), 1000);
    return () => clearInterval(t);
  });
  let wall = $derived(now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" }));

  function tick(d: TranseptDestination, on: boolean) {
    const m = new Map(ticks);
    m.set(d.id, on);
    ticks = m;
  }

  function stateOf(d: TranseptDestination, s: TranseptStreamStatus | undefined): { text: string; tone: Tone } {
    if (s) return streamState(s);
    if (cantGoLive(d)) return { text: "No key", tone: "error" };
    return { text: ticked.has(d.id) ? "Ready" : "Off", tone: "idle" };
  }

  async function endStream() {
    if (await streams.stop()) confirm = null;
  }

  async function stopRecording() {
    if (await streams.stopRecording()) confirm = null;
  }
</script>

<section class="stream" aria-label="Stream and record" data-testid="stream-panel">
  <div class="head">
    <h2 class="label">Stream &amp; record</h2>
    <span class="wall" title="The time here">{wall}</span>
    <span class="air" class:on={air.live} data-testid="air-clock">{air.text}</span>
  </div>

  {#if !hasStreams()}
    <p class="quiet">This server can't stream or record: update it.</p>
  {:else if !settings}
    <p class="quiet">Reading the streams…</p>
  {:else}
    {#if noEncoder}
      <p class="alert error" role="alert"><OctagonX size={14} aria-hidden="true" /> This server has no H.264 encoder: nothing can stream or record.</p>
    {/if}
    {#if alerts.length}
      <ul class="alerts" aria-label="Alerts" data-testid="stream-alerts">
        {#each alerts as a (a.about + a.text)}
          <li class={`alert ${a.level}`} role={a.level === "ok" ? "status" : "alert"}>
            {#if a.level === "error"}<OctagonX size={14} aria-hidden="true" />{:else if a.level === "ok"}<Check size={14} aria-hidden="true" />{:else}<AlertTriangle size={14} aria-hidden="true" />{/if}
            <span><b>{alertAbout(a, names)}:</b> {a.text}{#if a.level !== "ok"}{" "}<span class="since">for {clock((now.getTime() - a.sinceMs) / 1000)}</span>{/if}</span>
          </li>
        {/each}
      </ul>
    {/if}

    <div class="cards">
      <div class="dests" role="group" aria-label="Stream destinations">
        {#each destinations as d (d.id)}
          {@const s = byId.get(d.id)}
          {@const st = stateOf(d, s)}
          {@const why = s ? streamWhy(s) : null}
          <div class={`dest ${st.tone}`} data-testid="stream-dest">
            <div class="drow">
              {#if !s}
                <input
                  type="checkbox"
                  checked={ticked.has(d.id)}
                  disabled={!enabled || air.live}
                  aria-label={`Go live on ${d.name}`}
                  onchange={(e) => tick(d, e.currentTarget.checked)}
                />
              {/if}
              <span class="dname">{d.name}</span>
              <span class={`state ${st.tone}`}>{st.text}</span>
            </div>
            <span class="stat">{s ? streamNumbers(s) : d.keySet || d.service === "custom" ? "Not streaming" : "Add the key in Config"}</span>
            {#if why}<span class="why" title={why}>{why}</span>{/if}
            {#if s?.backup}
              {@const b = streamState(s.backup)}
              <span class="stat">Backup: <span class={`state ${b.tone}`}>{b.text}</span> · {streamNumbers(s.backup)}</span>
            {/if}
          </div>
        {:else}
          <div class="dest empty">
            <span class="stat">No destinations yet.</span>
            {#if session.role === "admin"}
              <Button size="sm" icon={Settings} onclick={() => session.openConfig("streaming")}>Add one in Config</Button>
            {:else}
              <span class="stat">A site admin adds them in Config ▸ Streaming.</span>
            {/if}
          </div>
        {/each}
      </div>
      <div class={`rec ${recState.tone}`} data-testid="recording-card">
        <div class="drow"><span class="dname">Recording</span><span class={`state ${recState.tone}`}>{recState.text}</span></div>
        {#if rec}
          <span class="stat" title={rec.file}>{rec.file}</span>
          {#if rec.isos.length}<span class="stat">+ {isosText(rec.isos)}</span>{/if}
          {#if streamWhy(rec)}<span class="why">{streamWhy(rec)}</span>{/if}
        {:else}
          <span class="stat">{settings.recording.container.toUpperCase()}{settings.recording.iso ? " + cameras" : ""}</span>
        {/if}
        {#if disk}<span class="stat" class:low={disk.low} data-testid="disk-left">{disk.text}</span>{/if}
        {#if disk?.warn}<span class="why low" role="alert" data-testid="disk-warn">{disk.warn}</span>{/if}
      </div>
    </div>

    {#if blocked.length && !air.live}
      <p class="quiet warn">{blocked[0]}</p>
    {/if}

    <div class="buttons">
      {#if air.live}
        <Button class="end" disabled={!enabled || streams.busy} onclick={() => (confirm = "stream")} data-testid="end-stream">End the stream…</Button>
      {:else}
        <HoldButton
          disabled={!enabled || streams.busy || !starting.length || noEncoder}
          title={starting.length ? "Hold to go live" : "Tick a destination to go live on"}
          onhold={() => void streams.goLive(starting)}
          data-testid="go-live"
        >
          Hold to go live{starting.length && starting.length < destinations.length ? ` (${starting.length})` : ""}
        </HoldButton>
      {/if}
      {#if rec}
        <Button disabled={!enabled || streams.busy} onclick={() => (confirm = "recording")} data-testid="stop-recording"><span class="dot on" aria-hidden="true"></span>Stop recording</Button>
        <Button
          iconOnly
          icon={rec.paused ? Play : Pause}
          aria-label={rec.paused ? "Resume the recording" : "Pause the recording"}
          title={rec.paused ? "Resume the recording" : "Pause the recording"}
          disabled={!enabled || streams.busy}
          onclick={() => void streams.pause(!rec.paused)}
          data-testid="pause-recording"
        />
      {:else}
        <Button disabled={!enabled || streams.busy || noEncoder} onclick={() => void streams.startRecording()} data-testid="record"><span class="dot" aria-hidden="true"></span>Record</Button>
      {/if}
    </div>
    {#if encoder}<span class="encoder">Encoder: {encoder}</span>{/if}
  {/if}
</section>

{#if confirm === "stream"}
  <Dialog title="End the stream?" width={440} escape onclose={() => (confirm = null)}>
    <p class="confirm">Viewers on {[...live].map((id) => names.get(id) ?? "a destination").join(", ")} see the stream end. {rec ? "The recording keeps going." : ""}</p>
    {#snippet footer()}
      <Button onclick={() => (confirm = null)}>Keep streaming</Button>
      <Button variant="danger" disabled={streams.busy} onclick={() => void endStream()} data-testid="confirm-end-stream">End the stream</Button>
    {/snippet}
  </Dialog>
{:else if confirm === "recording"}
  <Dialog title="Stop the recording?" width={440} escape onclose={() => (confirm = null)}>
    <p class="confirm">The file is finished and closed. Recording again starts a new file.{air.live ? " The stream keeps going." : ""}</p>
    {#snippet footer()}
      <Button onclick={() => (confirm = null)}>Keep recording</Button>
      <Button variant="danger" disabled={streams.busy} onclick={() => void stopRecording()} data-testid="confirm-stop-recording">Stop recording</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .stream {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .label {
    flex: 1;
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .wall {
    font-size: var(--fs-xs);
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
  }
  .air {
    font-size: var(--fs-xs);
    font-weight: 800;
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
  }
  .air.on {
    color: #ffb3b8;
  }
  .quiet {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .quiet.warn {
    color: var(--danger-text);
  }
  .alerts {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .alert {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    padding: 6px 8px;
    border-radius: var(--r);
    font-size: var(--fs-sm);
    line-height: 1.35;
  }
  .alert :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .alert.error {
    background: var(--danger-soft);
    border: 1px solid var(--danger);
    color: var(--danger-text);
  }
  .alert.warning {
    background: #2a2614;
    border: 1px solid #4a4220;
    color: #e4d27a;
  }
  .alert.ok {
    background: var(--surface-sunk);
    border: 1px solid var(--line-strong);
    color: var(--text-2);
  }
  .alert b {
    color: var(--text-strong);
  }
  .since {
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
  }
  .cards {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .dests {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
    align-content: start;
  }
  .dest,
  .rec {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
    padding: 5px 8px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    border: 1px solid var(--line-strong);
  }
  .rec {
    padding: 6px 10px;
    gap: 2px;
  }
  .dest.empty {
    grid-column: 1 / -1;
    gap: 6px;
    align-items: flex-start;
  }
  .live {
    border-color: #e5484d;
  }
  .dest.warn,
  .rec.warn {
    border-color: var(--live);
  }
  .dest.error,
  .rec.error {
    border-color: var(--danger);
  }
  .dest.idle.error {
    border-color: var(--line-strong);
  }
  .drow {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .drow input {
    margin: 0;
    accent-color: var(--accent);
  }
  .dname {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-sm);
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    flex: none;
    font-size: var(--fs-2xs);
    font-weight: 800;
    color: var(--text-label);
    font-variant-numeric: tabular-nums;
  }
  .state.live {
    color: #ffb3b8;
  }
  .state.warn {
    color: var(--live);
  }
  .state.error {
    color: var(--danger-text);
  }
  .state.pending {
    color: var(--info-text);
  }
  .stat,
  .why {
    font-size: var(--fs-2xs);
    color: var(--text-label);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .why {
    color: var(--live);
  }
  .stat.low,
  .why.low {
    color: var(--danger-text);
    font-weight: 600;
  }
  .buttons {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 8px;
    margin-top: 2px;
  }
  .buttons:has(:global([data-testid="record"])) {
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
  }
  .buttons :global(button) {
    height: 36px;
    justify-content: center;
    white-space: nowrap;
  }
  .buttons :global(.end) {
    border-color: #8a2e35;
    color: #ffd9db;
    font-weight: 700;
  }
  .dot {
    display: inline-block;
    width: 9px;
    height: 9px;
    margin-right: 6px;
    border-radius: 50%;
    background: #5a5e68;
  }
  .dot.on {
    background: #e5484d;
  }
  .encoder {
    font-size: var(--fs-2xs);
    color: var(--text-meta);
  }
  .confirm {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
</style>
