<script lang="ts">
  // One machine's own side under Devices: what its IDN Node reports (kind, services, system, its
  // display screens), its link to the site with IDN's test, and Identify, Restart (a service of
  // it; a Vesper server's are under Services), Logs and Display machine. A relay mark can be
  // turned off, or on for a Vesper box (M-6: the server refuses any other machine).
  import type { DeviceService, SiteDevice } from "$protocol";
  import { onMount } from "svelte";
  import { Button, StatusDot } from "@vesper/ui";
  import { errorText } from "@vesper/client";
  import { machineLines, productName } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import { canRestartService, connectionText, deviceKindLine, formatWhen, idnCompatBadge, isSiteDisplay, linkLine, relayToggle, serviceState, slowText, testLine } from "./logic";
  import DisplayUpkeep from "../../displays/DisplayUpkeep.svelte";
  import { boxSummary } from "../../displays/displays";
  import DeviceLogs from "./DeviceLogs.svelte";

  let {
    device: d,
    server = false,
  }: {
    device: SiteDevice;
    /** It is a Vesper server. */
    server?: boolean;
  } = $props();
  const { page: sitePage, displays } = useSite();

  let open = $state<"" | "restart" | "logs" | "display">("");
  let identifying = $state(false);
  let testing = $state(false);
  let refused = $state<string | null>(null);
  let now = $state(Date.now());
  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 5000);
    return () => clearInterval(t);
  });

  let box = $derived(displays.of(d.fingerprint));
  let off = $derived(d.health === "offline" || d.health === "restarting" || !d.node);
  let canTest = $derived(!!sitePage.status?.you && sitePage.status.you.role !== "viewer");
  let services = $derived<DeviceService[]>(d.services ?? []);
  let facts = $derived(d.machine ? machineLines(d.machine, { online: d.health !== "offline" && d.health !== "removed", nodeStartedAt: d.nodeStartedAt }) : []);
  // An Android display: its name is shown through the site's link, once it is on it; there is no
  // IDN Node to restart or to ask for logs.
  let android = $derived(isSiteDisplay(d));
  const toggle = (what: typeof open) => (open = open === what ? "" : what);

  // Read again every 2 s while its link is tested.
  $effect(() => {
    if (d.link?.test?.state !== "running") return;
    const t = setInterval(() => void sitePage.loadDevices(), 2000);
    return () => clearInterval(t);
  });
  async function testLink() {
    const s = sitePage.client();
    if (!s) return;
    testing = true;
    refused = null;
    try {
      await s.linkTest(d.fingerprint);
    } catch (e) {
      refused = errorText(e);
    } finally {
      testing = false;
      void sitePage.loadDevices();
    }
  }
  async function identify() {
    const ok = android ? displays.identify(d.fingerprint, d.name) : sitePage.act(`Identifying ${d.name}`, (s) => s.identify(d.fingerprint, { seconds: 10 }));
    if (!(await ok)) return;
    identifying = true;
    setTimeout(() => (identifying = false), 10_000);
  }
  async function restart() {
    if (services.length) return void toggle("restart");
    // No services reported: ask for the service's id.
    const service = await sitePage.askText(`Restart a service on ${d.name}`, "", "Restart", "Service");
    if (service) await sitePage.act(`Restarting ${d.name}`, (s) => s.restart(d.fingerprint, { service }), sitePage.loadDevices);
  }
  async function restartService(s: DeviceService) {
    if (await sitePage.act(`Restarting ${s.name} on ${d.name}`, (c) => c.restart(d.fingerprint, { service: s.id }), sitePage.loadDevices)) open = "";
  }
  async function setRelay(on: boolean) {
    await sitePage.act(on ? `Letting ${d.name} relay pairings` : `Stopping ${d.name} relaying pairings`, (s) => s.setRelay(d.fingerprint, { on }), sitePage.loadDevices);
  }
</script>

<div class="part" data-testid="machine-device">
  <div class="line">
    <span class="st-meta"
      >{deviceKindLine(d)}{connectionText(d) ? ` · ${connectionText(d)}` : ""}{#if relayToggle(d)}
        <button
          type="button"
          class="relay"
          onclick={() => setRelay(!d.relay)}
          title={d.relay
            ? "Stop showing the site's pairing codes here: pairings through it wait for an admin's approval"
            : "Show the site's pairing codes here, so a computer typing one pairs without approval"}
          >{d.relay ? "Relay off" : "Relay on"}</button
        >{/if}</span
    >
    <span class="st-grow"></span>
    {#if android}
      <Button size="sm" onclick={identify} disabled={off || !box?.viaSite} title={box?.viaSite ? undefined : "This display can't be reached from here yet: it isn't on the site's link."}>{identifying ? "Identifying…" : "Identify"}</Button>
    {:else if d.node}
      <Button size="sm" onclick={identify} disabled={off}>{identifying ? "Identifying…" : "Identify"}</Button>
      {#if !server}<Button size="sm" onclick={restart} disabled={off} aria-expanded={services.length ? open === "restart" : undefined}>Restart</Button>{/if}
      <Button size="sm" onclick={() => toggle("logs")} aria-expanded={open === "logs"}>Logs</Button>
    {/if}
    {#if box}<Button size="sm" onclick={() => toggle("display")} aria-expanded={open === "display"}>Display machine</Button>{/if}
  </div>
  {#if box}<span class="st-meta" class:mwarn={!box.reachable} data-testid="device-display">{boxSummary(box)}</span>{/if}
  {#if facts.length}
    <span class="st-meta" data-testid="device-machine">{facts.join(" · ")}</span>
  {/if}
  {#if d.version}
    <span class="st-meta ver"
      >IDN {d.version}{#if idnCompatBadge(d)}{@const b = idnCompatBadge(d)!}<span class="compat" data-testid="device-idn-compat" title={b.title}>{b.label}</span>{/if}{d.updateManagedBy ? ` · updated with ${productName(d.updateManagedBy)}` : ""}</span
    >
  {/if}
  {#if d.link}
    {@const slow = slowText(d.link, sitePage.linkNeed)}
    <div class="link-block">
      <div class="st-meta" data-testid="device-link">{linkLine(d.link)}</div>
      {#if slow}<div class="slow" role="status" data-testid="device-link-slow">{slow}{d.link.slowSince ? ` (since ${formatWhen(d.link.slowSince, now)})` : ""}</div>{/if}
      {#if d.link.test}{@const t = testLine(d.link.test, now)}<div class="test" data-testid="device-link-test"><StatusDot status={t.status} pulse={d.link.test.state === "running"} label={t.text} /></div>{/if}
      {#if refused}<div class="refused" role="alert" data-testid="device-link-refused">{refused}</div>{/if}
      {#if canTest}
        <div class="test-btn">
          <Button size="sm" onclick={() => testLink()} disabled={testing || d.link.test?.state === "running"} title="Measure what this machine's link carries: at most 16 MiB or 5 s each way. Refused while the link is busy (over 2 Mbit/s).">{d.link.test?.state === "running" || testing ? "Testing…" : "Test link"}</Button>
        </div>
      {/if}
    </div>
  {/if}
  {#if open === "restart" && services.length}
    <div class="services">
      <span class="st-strong">Restart a service on {d.name}</span>
      <ul data-testid="device-services" aria-label={`Services of ${d.name}`}>
        {#each services as s (s.id)}
          {@const st = serviceState(d.restarting.includes(s.id) ? "restarting" : s.state)}
          <li>
            <span class="svc-name">{s.name}</span>
            <StatusDot status={st.status} label={st.label} />
            <Button size="sm" onclick={() => restartService(s)} disabled={!canRestartService(s, d.restarting)}>Restart</Button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
  {#if box && open === "display"}<div class="services"><DisplayUpkeep {box} {displays} /></div>{/if}
  {#if open === "logs"}<div class="services"><DeviceLogs device={d} /></div>{/if}
</div>

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .mwarn,
  .slow {
    color: var(--warn);
  }
  .slow,
  .refused {
    font-size: var(--fs-sm);
  }
  .refused {
    color: var(--danger-text);
  }
  .ver {
    font-variant-numeric: tabular-nums;
  }
  /* A machine's IDN that doesn't work with the site's Site Manager. */
  .compat {
    margin-left: 6px;
    padding: 0 6px;
    border-radius: 999px;
    border: 1px solid var(--warn);
    color: var(--warn);
    font-size: 11px;
    line-height: 16px;
    white-space: nowrap;
  }
  .test :global(.ui-status .label) {
    white-space: normal;
  }
  .test-btn {
    margin-top: 4px;
  }
  .services {
    margin-top: 6px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-app);
  }
  .services ul {
    list-style: none;
    margin: 8px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .services li {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .svc-name {
    min-width: 160px;
    color: var(--text);
  }
  .services li :global(.ui-status) {
    min-width: 170px;
  }
  .relay {
    margin-left: 8px;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: var(--accent-link);
    cursor: pointer;
  }
  .relay:hover {
    text-decoration: underline;
  }
</style>
