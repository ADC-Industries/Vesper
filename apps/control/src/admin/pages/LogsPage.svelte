<script lang="ts">
  // Maintenance ▸ Logs: this Vesper server's own log (`GET /server/log`, kept since it
  // started), the server machine's Vesper Launcher's (`GET /server-machine/log`), both read
  // again every few seconds and downloadable (admins); and each site machine's log snapshots
  // as the Site Manager keeps them (`…/devices/{fp}/logs`, the same as Site ▸ Devices ▸ Logs
  // in Oriel), for the machines that run an IDN Node.
  import type { SiteDevice } from "$protocol";
  import { Button } from "../../lib/ui";
  import { useSite } from "../../lib/site/host";
  import { deviceName } from "../../lib/pages/site/logic";
  import DeviceLogs from "../../lib/pages/site/DeviceLogs.svelte";
  import type { AdminState } from "../admin.svelte";
  import { logChoice, logSourceText, logValue } from "../status";

  let { admin }: { admin: AdminState } = $props();
  const { page: site } = useSite();
  let withLogs = $derived(site.devices.filter((d) => d.node && d.health !== "removed"));
  let choice = $derived(admin.logChoice);
  let device = $derived<SiteDevice | undefined>(choice.kind === "node" ? withLogs.find((d) => d.fingerprint === choice.fingerprint) : undefined);
  let log = $derived(admin.log);
  let pre = $state<HTMLPreElement | null>(null);
  // Newest at the bottom, in view (unless someone scrolled up to read).
  let pinned = $state(true);
  $effect(() => {
    void log;
    if (pre && pinned) pre.scrollTop = pre.scrollHeight;
  });
</script>

<div class="st-head">
  <h1>Logs</h1>
  <span class="st-grow"></span>
  <select aria-label="Log" data-testid="logs-choice" value={logValue(choice)} onchange={(e) => admin.chooseLog(logChoice(e.currentTarget.value))}>
    <option value="server">This server (Vesper)</option>
    <option value="launcher">Vesper Launcher on the server machine</option>
    {#if withLogs.length}
      <optgroup label="IDN Node log snapshots">
        {#each withLogs as d (d.fingerprint)}<option value="node:{d.fingerprint}">{deviceName(d)}</option>{/each}
      </optgroup>
    {/if}
  </select>
</div>

{#if choice.kind === "node"}
  {#if site.problems.devices}<p class="st-problem">Couldn't read the machines: {site.problems.devices}</p>{/if}
  {#if device}
    {#key device.fingerprint}
      <section class="st-card" data-testid="admin-logs"><DeviceLogs {device} height={480} /></section>
    {/key}
  {:else}
    <p class="st-empty">That machine isn't in the site any more.</p>
  {/if}
{:else}
  <section class="st-card" data-testid="admin-own-log">
    <div class="st-row">
      <span class="st-strong">{choice.kind === "server" ? "Vesper server" : "Vesper Launcher"}</span>
      {#if log}<span class="st-meta" data-testid="log-source">{logSourceText(log)}</span>{/if}
      <span class="st-grow"></span>
      <Button size="sm" onclick={() => void admin.loadLog()}>Refresh</Button>
      <Button size="sm" disabled={!log || log.source === "none"} onclick={() => void admin.downloadLog()} data-testid="log-download">Download</Button>
    </div>
    {#if admin.logProblem}
      <p class="st-problem" data-testid="log-problem">{admin.logProblem}</p>
    {/if}
    {#if log && log.text}
      <pre bind:this={pre} onscroll={() => pre && (pinned = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 8)} data-testid="log-text">{log.text}</pre>
    {:else if log}
      <p class="st-empty">{log.note ?? "Nothing logged yet."}</p>
    {:else if !admin.logProblem}
      <p class="st-empty">Reading…</p>
    {/if}
  </section>
  <p class="st-note">
    {choice.kind === "server"
      ? "The server keeps the last 4 MB of its log since it started; Download saves all of it."
      : "The Launcher installs, updates and runs Vesper's programs on the server machine."} Read again every few seconds.
  </p>
{/if}

<style>
  select {
    min-width: 260px;
  }
  pre {
    margin: 0;
    height: min(60vh, 560px);
    overflow: auto;
    padding: 10px;
    border-radius: var(--r);
    background: var(--surface-well);
    font-family: var(--mono);
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
