<script lang="ts">
  // Overview: this server and its services (green running, red crashed, grey off), what needs
  // attention (each with a button to the page that deals with it), and what happened lately.
  import { Button, StatusDot } from "@vesper/ui";
  import { setupView } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import { eventLine } from "../site/logic";
  import { machineStatus, machines, machinesSummary } from "../site/machines";
  import { tabDot } from "../site/cloudBackup";
  import { attentionItems } from "./overview";
  import { services, type ServiceFacts } from "./services";

  let {
    here = null,
    running = null,
  }: {
    /** The server in lines (`detailsLines`), null: not read yet. */
    here?: string[] | null;
    /** What the server runs, null: not read yet. */
    running?: ServiceFacts | null;
  } = $props();
  const { page: site, updates, go } = useSite();

  let list = $derived(machines(site.devices, site.pcs, site.has("updates") ? updates.launchers : []));
  let states = $derived(list.map((m) => machineStatus(m).status));
  let own = $derived(running ? services(running) : null);
  let items = $derived(
    attentionItems({
      setup: setupView(site.status?.setup),
      needAttention: states.filter((s) => s === "warn").length,
      offline: states.filter((s) => s === "error").length,
      crashed: own?.filter((s) => s.status === "error").length ?? 0,
      waiting: site.pairings.length + site.joinRequests.length,
      failedRestores: site.restores.filter((r) => r.state === "failed").length,
      cloud: tabDot(site.cloudBackup),
    }),
  );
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
    <h2>Services</h2>
    {#if own}
      <ul>
        {#each own as s (s.name)}
          <li>
            <span>{s.name}</span>
            <StatusDot status={s.status} label={s.text} />
            {#if s.note}<span class="st-meta note">{s.note}</span>{/if}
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
  {#each items as i (i.page + i.text)}
    <div class="st-row">
      <StatusDot status={i.tone} label={i.text} />
      <span class="st-grow"></span>
      <Button size="sm" onclick={() => go(i.page)}>{i.open}</Button>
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
