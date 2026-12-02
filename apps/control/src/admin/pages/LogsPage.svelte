<script lang="ts">
  // Maintenance ▸ Logs: a machine's log snapshots as the site keeps them (the Site Manager's
  // `…/devices/{fp}/logs`, the same as Site ▸ Devices ▸ Logs in Oriel), for any machine of the
  // site that runs an IDN Node.
  import type { SiteDevice } from "$protocol";
  import { useSite } from "../../lib/site/host";
  import { deviceName } from "../../lib/pages/site/logic";
  import DeviceLogs from "../../lib/pages/site/DeviceLogs.svelte";

  const { page: site } = useSite();
  let withLogs = $derived(site.devices.filter((d) => d.node && d.health !== "removed"));
  let chosen = $state<string | null>(null);
  let device = $derived<SiteDevice | undefined>(withLogs.find((d) => d.fingerprint === chosen) ?? withLogs[0]);
</script>

<div class="st-head">
  <h1>Logs</h1>
  <span class="sub">Each machine's IDN Node sends its logs when asked.</span>
  <span class="st-grow"></span>
  {#if withLogs.length}
    <select aria-label="Machine" value={device?.fingerprint} onchange={(e) => (chosen = e.currentTarget.value)}>
      {#each withLogs as d (d.fingerprint)}<option value={d.fingerprint}>{deviceName(d)}</option>{/each}
    </select>
  {/if}
</div>

{#if site.problems.devices}<p class="st-problem">Couldn't read the machines: {site.problems.devices}</p>{/if}
{#if device}
  {#key device.fingerprint}
    <section class="st-card" data-testid="admin-logs"><DeviceLogs {device} height={480} /></section>
  {/key}
{:else}
  <p class="st-empty">No machine with an IDN Node in the site yet.</p>
{/if}
