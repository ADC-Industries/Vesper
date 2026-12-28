<script lang="ts">
  // Overview: the site and its server, what needs attention (each with a button to the
  // page that deals with it), the site code for new devices, and what happened lately.
  import { Button, StatusDot } from "@vesper/ui";
  import { attentionCount, setupView } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import SiteCode from "../site/SiteCode.svelte";
  import { deviceSummary, eventLine } from "../site/logic";
  import { tabDot } from "../site/cloudBackup";
  import { attentionItems } from "./overview";

  let { here = null }: { /** The server in lines (`detailsLines`), null: not read yet. */ here?: string[] | null } = $props();
  const { page: site, updates, go } = useSite();

  let devices = $derived(site.devices.filter((d) => !d.builtIn));
  let items = $derived(
    attentionItems({
      setup: setupView(site.status?.setup),
      needAttention: devices.filter((d) => d.health === "needsAttention").length,
      offline: devices.filter((d) => d.health === "offline").length,
      joinRequests: site.joinRequests.length,
      pairings: site.pairings.length,
      updates: site.has("updates") ? attentionCount(updates.launchers) : 0,
      failedRestores: site.restores.filter((r) => r.state === "failed").length,
      cloud: tabDot(site.cloudBackup),
    }),
  );
  let recent = $derived(site.events.slice(0, 12));
</script>

<div class="st-head">
  <h1>{site.status?.name || site.serverName || "This site"}</h1>
  <span class="sub" data-testid="site-summary">{site.devices.length ? deviceSummary(site.devices) : ""}</span>
</div>

<div class="cols">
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

  <section class="st-card">
    <h2>This server</h2>
    {#if here}
      {#each here as line, i (i)}<span class:st-strong={i === 0}>{line}</span>{/each}
    {:else}
      <span class="st-empty">Reading…</span>
    {/if}
  </section>
</div>

{#if site.status?.running}
  <section class="st-card">
    <h2>Add a device</h2>
    <SiteCode />
    <span class="st-meta">Type it on a new display or server machine to join it to this site. How devices may join is under Join requests; computers pair with a code from Pairing codes.</span>
  </section>
{/if}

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
    align-items: start;
  }
  .warn {
    color: var(--live);
  }
</style>
