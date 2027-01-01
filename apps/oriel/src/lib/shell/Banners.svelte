<script lang="ts">
  // The connection banners under the header (docs/ORIEL-REDESIGN-PLAN.md 3.4): red while the
  // server can't be reached (attempt count, Retry now), green for 3.5 s once it is back.
  // Commands are never queued (a slide must not fire late), so the banner says they wait.
  // Quiet lines: a site that isn't set up yet, and a server whose screens are turned off (its
  // Screens service), each saying where that is changed.
  import { onDestroy } from "svelte";
  import Alert from "lucide-svelte/icons/triangle-alert";
  import { SERVICES_PLACE, type Connection } from "@vesper/client";
  import { session } from "../state/session.svelte";
  import { servicesState } from "../state/services.svelte";
  import { siteState } from "../state/site.svelte";

  let { conn }: { conn: Connection } = $props();
  // svelte-ignore state_referenced_locally
  const status = conn.status;

  const BACK_MS = 3500;

  // The first attempt right after the connect screen is not "offline" yet.
  // Through the Launcher's link while it is down: it says it waits for that connection.
  let linkDown = $derived(session.link.linkDown);
  let offline = $derived(
    !!linkDown || $status.phase === "reconnecting" || $status.phase === "incompatible" || ($status.phase === "connecting" && $status.attempt > 0),
  );
  let back = $state(false);
  let wasOffline = false;
  let timer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    if (offline) {
      wasOffline = true;
      back = false;
    } else if (wasOffline && $status.phase === "online") {
      wasOffline = false;
      back = true;
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => (back = false), BACK_MS);
    }
  });
  onDestroy(() => timer && clearTimeout(timer));
</script>

{#if offline}
  <div class="banner off" role="alert" aria-live="assertive">
    <Alert size={16} strokeWidth={1.8} aria-hidden="true" />
    {#if $status.phase === "incompatible"}
      <strong>This server runs an incompatible version.</strong>
      <span class="detail">Update Oriel or the server.</span>
    {:else}
      <strong>{linkDown ?? "Not connected to the Vesper server — reconnecting…"}</strong>
      <span class="detail">Attempt {Math.max(1, $status.attempt)} · Slides and edits wait until the connection is back.</span>
      <span class="fill"></span>
      <button onclick={() => conn.socket.retryNow()}>Retry now</button>
    {/if}
  </div>
{:else if back}
  <div class="banner ok" role="status">
    <span class="dot" aria-hidden="true"></span>Reconnected — everything is back in sync.
  </div>
{/if}
{#if siteState.notSetUp && !offline}
  <div class="banner setup" role="status" data-testid="site-not-set-up">
    <strong>This site isn't set up yet.</strong>
    <span class="detail">Finish the setup in Vesper Site Manager.</span>
  </div>
{/if}
{#if servicesState.screensOff && !offline}
  <div class="banner setup" role="status" data-testid="screens-off">
    <strong>The screens are turned off on this server.</strong>
    <span class="detail">Slides and videos aren't shown anywhere. An admin turns them on in {SERVICES_PLACE}.</span>
  </div>
{/if}

<style>
  .banner {
    flex: none;
    position: relative;
    z-index: 40;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 14px;
    padding: 8px 14px;
    font-size: var(--fs);
  }
  .off {
    background: var(--danger-bg);
    color: var(--text-strong);
  }
  .setup {
    padding: 6px 14px;
    background: var(--surface-raised);
    border-bottom: 1px solid var(--line);
    color: var(--text-strong);
    font-size: 12.5px;
  }
  .ok {
    gap: 8px;
    padding: 6px 14px;
    background: var(--ok-bg);
    color: var(--ok-bg-text);
    font-size: 12.5px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }
  strong {
    font-weight: 700;
  }
  .detail {
    font-size: 12.5px;
    opacity: 0.9;
  }
  .fill {
    flex: 1 1 10px;
  }
  button {
    padding: 5px 12px;
    border: 1px solid rgba(255, 255, 255, 0.6);
    border-radius: var(--r);
    background: transparent;
    color: var(--text-strong);
    font-size: var(--fs-sm);
    font-weight: 600;
  }
  button:hover {
    background: rgba(255, 255, 255, 0.12);
    border-color: var(--text-strong);
  }
</style>
