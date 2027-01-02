<script lang="ts">
  // Overview: this server and its services (named and lit as in Devices, where they are switched
  // and a button opens them), what needs
  // attention (each with a button to the page that deals with it, and Acknowledge for admins),
  // what was acknowledged, and what happened lately.
  import type { ServerServices } from "$protocol";
  import { serviceLight, serviceNote } from "@vesper/client";
  import { Button, StatusDot } from "@vesper/ui";
  import { acknowledgedLines, isOpen, restoreAlerts, setupView } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import { eventLine } from "../site/logic";
  import AcknowledgedList from "../site/AcknowledgedList.svelte";
  import { brokenMachines, covered, offlineAlert } from "../site/faults";
  import { machineStatus, machines, machinesSummary, ownServer } from "../site/machines";
  import { alerts as copyAlerts, tabDot } from "../site/cloudBackup";
  import { acknowledgeTitle, attentionItems, type AttentionItem } from "./overview";

  let {
    here = null,
    running = null,
  }: {
    /** The server in lines (`detailsLines`), null: not read yet. */
    here?: string[] | null;
    /** Its services, null: not read yet. */
    running?: ServerServices | null;
  } = $props();
  const { page: site, updates, go } = useSite();

  let list = $derived(machines(site.devices, site.pcs, site.has("updates") ? updates.launchers : [], site.phones));
  let broken = $derived(brokenMachines(list, site.acked));
  const isBroken = (key: string | undefined) => broken.some((b) => b.key === key);
  let others = $derived(list.filter((m) => !isBroken(m.key)).map((m) => ({ m, status: machineStatus(m, Date.now(), site.acked).status })));
  let needAttention = $derived(others.filter((o) => o.status === "warn").map((o) => o.m));
  let offline = $derived(others.filter((o) => o.status === "error").map((o) => o.m));
  let ownRow = $derived(ownServer(list, { fingerprint: site.status?.idnNode.fingerprint ?? null, name: site.serverName }));
  let own = $derived(running?.services ?? null);
  let failedRestores = $derived(restoreAlerts(site.restores).filter((a) => isOpen(a, site.acked)));
  let cloud = $derived(tabDot(site.cloudBackup, site.acked));
  /** The copies its line is about: those failing, else those late. */
  let copies = $derived.by(() => {
    const { failing, late } = copyAlerts(site.cloudBackup, site.acked);
    const how = cloud === "error" ? "is failing" : "is late";
    return (cloud === "error" ? failing : late).map(({ job, ...a }) => ({ ...a, text: `The cloud copy of ${job} ${how}.` }));
  });
  let items = $derived(
    attentionItems({
      setup: setupView(site.status?.setup),
      needAttention: needAttention.length,
      offline: offline.length,
      broken,
      // (This server's own entry says it already, or somebody acknowledged it there.)
      crashed: isBroken(ownRow?.key) || ownRow?.device?.faults ? 0 : (own?.filter((s) => s.state === "down").length ?? 0),
      waiting: site.pairings.length + site.joinRequests.length,
      failedRestores: failedRestores.length,
      cloud,
      covers: {
        needAttention: covered(needAttention, site.acked),
        offline: { alerts: offline.flatMap((m) => (m.device ? [{ ...offlineAlert(m.device), machine: m.name }] : [])), servers: [] },
        restores: { alerts: failedRestores, servers: [] },
        cloud: { alerts: copies, servers: [] },
        broken: Object.fromEntries(list.filter((m) => isBroken(m.key)).map((m) => [m.key, covered([m], site.acked)])),
      },
    }),
  );
  let canAdmin = $derived(site.status?.you.role === "admin");
  let acknowledged = $derived(acknowledgedLines(site.acknowledged));
  let busy = $state(false);
  async function acknowledge(i: AttentionItem) {
    if (!i.covers) return;
    busy = true;
    await site.acknowledge(i.covers);
    busy = false;
  }
  function open(i: AttentionItem) {
    site.showDevice = i.machine ?? null;
    go(i.page);
  }
  function openServices() {
    site.showServices = true;
    go("devices");
  }
  let recent = $derived(site.events.slice(0, 12));
</script>

<div class="st-head">
  <h1>{site.status?.name || site.serverName || "This site"}</h1>
  <span class="sub" data-testid="site-summary">{list.length ? machinesSummary(list, Date.now(), site.acked) : ""}</span>
</div>

<div class="cols">
  <section class="st-card">
    <h2>This server</h2>
    {#if here}
      {#each here as line, i (i)}<span class:st-strong={i === 0}>{line}</span>{/each}
    {:else}
      <span class="st-empty">Reading…</span>
    {/if}
  </section>

  <section class="st-card" data-testid="services">
    <div class="st-row">
      <h2>Services</h2>
      <span class="st-grow"></span>
      <Button size="sm" onclick={openServices} aria-label="Open this server's services in Devices">Open in Devices</Button>
    </div>
    {#if own}
      <ul>
        {#each own as s (s.id)}
          {@const light = serviceLight(s)}
          {@const note = serviceNote(s)}
          <li>
            <span>{s.name}</span>
            <StatusDot status={light.status} label={light.text} />
            {#if note}<span class="st-meta note">{note}</span>{/if}
          </li>
        {/each}
      </ul>
    {:else}
      <span class="st-empty">Reading…</span>
    {/if}
  </section>
</div>

<section class="st-card" data-testid="attention">
  <h2>Needs attention</h2>
  {#each items as i (i.page + i.text + (i.machine ?? ""))}
    <div class="st-row">
      <StatusDot status={i.tone} label={i.text} />
      <span class="st-grow"></span>
      {#if canAdmin && i.covers}<Button size="sm" disabled={busy} onclick={() => void acknowledge(i)} title={acknowledgeTitle(i.covers)} aria-label={`Acknowledge: ${i.text}`}>Acknowledge</Button>{/if}
      <Button size="sm" onclick={() => open(i)}>{i.open}</Button>
    </div>
  {:else}
    <StatusDot status="ok" label="Nothing needs you right now." />
  {/each}
  <AcknowledgedList lines={acknowledged} {canAdmin} now={Date.now()} named />
</section>

<section class="st-card" data-testid="recent">
  <h2>Recently</h2>
  {#each recent as e, i (i)}
    <span class:warn={e.level === "warning" || e.level === "error"}>{eventLine(e)}</span>
  {:else}
    <span class="st-empty">Nothing yet.</span>
  {/each}
</section>

<style>
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: 14px;
    align-items: stretch;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  li {
    display: grid;
    grid-template-columns: 150px 1fr;
    gap: 0 12px;
  }
  .note {
    grid-column: 2;
  }
  .warn {
    color: var(--live);
  }
</style>
