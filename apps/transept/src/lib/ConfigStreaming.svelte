<script lang="ts">
  // Config ▸ Streaming (the owner's TranseptConfig): where the stream goes. Each destination
  // with its service, ingest, key (only whether one is set, and its last 4), quality and
  // whether Go live starts it; add, edit and remove (admins; a live one can't change until it
  // stops). Operators see it read-only. Going live is on the Switcher.
  import Lock from "lucide-svelte/icons/lock";
  import Pencil from "lucide-svelte/icons/pencil";
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import Radio from "lucide-svelte/icons/radio";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import EmptyState from "@vesper/ui/EmptyState.svelte";
  import type { TranseptDestination } from "$protocol";
  import { session } from "./session.svelte";
  import { streams } from "./streams.svelte";
  import { STREAM_MBPS, destWhere, keyText, liveIds, qualityName, scaledMbps, serviceName, streamState } from "./streams";
  import DestinationDialog from "./DestinationDialog.svelte";

  let canEdit = $derived(session.role === "admin");
  let settings = $derived(streams.settings);
  let destinations = $derived(settings?.destinations ?? []);
  let live = $derived(liveIds(streams.status));
  let byId = $derived(new Map((streams.status?.streams ?? []).map((s) => [s.destination, s])));
  let format = $derived(session.transept?.runningFormat ?? session.transept?.format ?? null);

  /** The dialog: a destination edited, "new", or closed. */
  let editing = $state.raw<TranseptDestination | "new" | null>(null);
  let removing = $state.raw<TranseptDestination | null>(null);

  let taken = $derived(destinations.filter((d) => editing === "new" || d.id !== (editing as TranseptDestination | null)?.id).map((d) => d.name));

  async function remove() {
    if (removing && (await streams.removeDestination(removing))) removing = null;
  }
</script>

<div class="streaming" data-testid="config-streaming">
  {#if !canEdit}
    <span class="readonly" data-testid="streaming-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin changes where the stream goes. You can see it here, and go live from the Switcher.</span>
  {/if}
  {#if !settings}
    <p class="quiet">Reading the destinations…</p>
  {:else if !destinations.length}
    <div class="empty">
      <EmptyState icon={Radio} title="No destinations yet">
        Add YouTube, Facebook, or any server that takes RTMP, RTMPS or SRT. Going live sends program to the ticked ones.
      </EmptyState>
    </div>
  {:else}
    <ul class="list" aria-label="Destinations">
      {#each destinations as d (d.id)}
        {@const s = byId.get(d.id)}
        {@const isLive = live.has(d.id)}
        <li class="card" class:live={isLive} data-testid="dest-row">
          <div class="top">
            <h2>{d.name}</h2>
            <span class="svc">{serviceName(d.service)}</span>
            {#if s}
              {@const st = streamState(s)}
              <span class={`state ${st.tone}`}>{st.text}</span>
            {:else}
              <span class="state">{d.selected ? "Ticked for Go live" : "Not ticked"}</span>
            {/if}
            <div class="spacer"></div>
            {#if canEdit}
              <Button size="sm" icon={Pencil} disabled={isLive} title={isLive ? "Live: stop it on the Switcher first" : undefined} onclick={() => (editing = d)}>Edit</Button>
              <Button size="sm" icon={Trash} disabled={isLive} title={isLive ? "Live: stop it on the Switcher first" : undefined} onclick={() => (removing = d)}>Remove</Button>
            {/if}
          </div>
          <dl>
            <dt>Sends to</dt>
            <dd class="mono">{destWhere(d)}</dd>
            <dt>Stream key</dt>
            <dd class:missing={!d.keySet && d.service !== "custom"} data-testid="dest-key">{keyText(d)}{!d.keySet && d.service !== "custom" ? ": it can't go live" : ""}</dd>
            <dt>Quality</dt>
            <dd>{qualityName(d.quality)} · {scaledMbps(STREAM_MBPS[d.quality], format)} Mb/s{d.adaptive ? ", lowered while the upload can't keep up" : ", fixed"}</dd>
          </dl>
        </li>
      {/each}
    </ul>
  {/if}
  {#if canEdit && settings}
    <div class="add">
      <Button icon={Plus} disabled={destinations.length >= 16} onclick={() => (editing = "new")} data-testid="dest-add">Add a destination</Button>
      <span class="quiet">{destinations.length >= 16 ? "16 is the most." : "YouTube, Facebook, or any server that takes RTMP, RTMPS or SRT."}</span>
    </div>
  {/if}
  <p class="quiet note">Signing in to YouTube comes later; paste the stream key from YouTube Studio.</p>
</div>

{#if editing}
  <DestinationDialog destination={editing === "new" ? null : editing} {taken} {format} onclose={() => (editing = null)} />
{/if}

{#if removing}
  <Dialog title={`Remove ${removing.name}?`} width={440} escape onclose={() => (removing = null)}>
    <p class="confirm">Its URL and stream key are forgotten on the server. Adding it again needs the key again.</p>
    {#snippet footer()}
      <Button onclick={() => (removing = null)}>Cancel</Button>
      <Button variant="danger" onclick={() => void remove()} data-testid="dest-remove-confirm">Remove</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .streaming {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 860px;
  }
  .readonly {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .quiet {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .empty {
    display: grid;
    place-items: center;
    min-height: 240px;
    border: 1px dashed var(--line);
    border-radius: var(--r-card);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .card.live {
    border-color: #e5484d;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: var(--fs-md);
    font-weight: 800;
  }
  .svc {
    padding: 2px 8px;
    border-radius: var(--r-xs);
    background: var(--surface-raised);
    color: var(--text-2);
    font-size: var(--fs-xs);
    font-weight: 600;
  }
  .state {
    font-size: var(--fs-xs);
    font-weight: 700;
    color: var(--text-meta);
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
  .spacer {
    flex: 1;
  }
  dl {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 6px 12px;
    margin: 0;
    font-size: var(--fs-sm);
  }
  dt {
    color: var(--text-label);
  }
  dd {
    margin: 0;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  dd.mono {
    font-family: var(--mono);
    font-size: var(--fs-xs);
    line-height: 1.7;
  }
  dd.missing {
    color: var(--danger-text);
  }
  .add {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .note {
    font-size: var(--fs-xs);
  }
  .confirm {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
</style>
