<script lang="ts">
  // Overview: this server and its services (named and lit as in Devices, where they are switched
  // and a button opens them), what needs
  // attention (each with a button to the page that deals with it), and what happened lately.
  import type { ServerServices } from "$protocol";
  import { serviceLight, serviceNote } from "@vesper/client";
  import { Button, StatusDot } from "@vesper/ui";
  import { setupView } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import { eventLine } from "../site/logic";
  import { brokenMachines } from "../site/faults";
  import { machineStatus, machines, machinesSummary, ownServer } from "../site/machines";
  import { tabDot } from "../site/cloudBackup";
  import { attentionItems, type AttentionItem } from "./overview";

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
  let broken = $derived(brokenMachines(list));
  const isBroken = (key: string | undefined) => broken.some((b) => b.key === key);
  let states = $derived(list.filter((m) => !isBroken(m.key)).map((m) => machineStatus(m).status));
  let ownRow = $derived(ownServer(list, { fingerprint: site.status?.idnNode.fingerprint ?? null, name: site.serverName }));
  let own = $derived(running?.services ?? null);
  let items = $derived(
    attentionItems({
      setup: setupView(site.status?.setup),
      needAttention: states.filter((s) => s === "warn").length,
      offline: states.filter((s) => s === "error").length,
      broken,
      // (This server's own entry says it already.)
      crashed: isBroken(ownRow?.key) ? 0 : (own?.filter((s) => s.state === "down").length ?? 0),
      waiting: site.pairings.length + site.joinRequests.length,
      failedRestores: site.restores.filter((r) => r.state === "failed").length,
      cloud: tabDot(site.cloudBackup),
    }),
  );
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
  <span class="sub" data-testid="site-summary">{list.length ? machinesSummary(list) : ""}</span>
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
      <Button size="sm" onclick={() => open(i)}>{i.open}</Button>
    </div>
  {:else}
    <StatusDot status="ok" label="Nothing needs you right now." />
  {/each}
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
