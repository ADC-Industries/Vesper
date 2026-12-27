<script lang="ts">
  // Devices: the site's view of each machine (health, problems, version) with
  // Identify, Restart (a picker of the device's services as its Node reports them, or the
  // service's id typed when it reports none), Logs and Remove from site (confirmed in place, as
  // drawn). Vesper's own
  // services on the site's server (the Codex, the sound desk: `builtIn`) are no machines: listed
  // under the server, not counted. A pairing relay (a Vesper box the
  // site's server marked itself, IDN Beta11) says "Relays pairings"; an admin can turn that off
  // or on (Relay off / Relay on) for the rare manual case: Relay on only for a Vesper box
  // (M-6: the server refuses any other machine), Relay off for any machine marked. G9: "This Vesper" (version, OS, CPU,
  // GPU, uptime, products: `GET /server/details`) above the table, and under each machine's
  // name its products (the services its Node reports) and its details as its Node reports them
  // (`SiteDevice.machine`: system, CPU, GPUs, memory, uptime; in the same words as "This
  // Vesper"). A device whose Node doesn't report them (an older Node, no Node) shows none.
  // A display machine (Vesper Mosaic) has "Display machine": its program, address and
  // diagnostics (`lib/displays`), and one never reached is listed with its address. A machine reached over the site's link shows its link (in use
  // up/down, loss, round trip), a "Slow link" warning with IDN's reasons and the last link test
  // with its time; "Test link" (operators and admins) runs IDN's test (at most 16 MiB or 5 s
  // each way), refused plainly while the link is busy. The site's need of a link is one line
  // above the table. `site_link_slow` / `site_link_tested` refetch the devices; while a test
  // runs the list is read again every 2 s as well.
  import type { DeviceService, SiteDevice } from "$protocol";
  import { Button, StatusDot } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { HEALTH, formatWhen, canRestartService, connectionText, deviceKindLine, deviceSummary, healthText, idnCompatBadge, linkLine, needText, relayToggle, serviceState, slowText, testLine } from "./logic";
  import { errorText } from "@vesper/client";
  import { machineLines, productName } from "@vesper/client/site";
  import AddressForm from "../../displays/AddressForm.svelte";
  import DisplayUpkeep from "../../displays/DisplayUpkeep.svelte";
  import { boxSummary, notReached } from "../../displays/displays";
  import DeviceLogs from "./DeviceLogs.svelte";
  import BoxCodexPicker from "./BoxCodexPicker.svelte";

  const { page: sitePage, displays } = useSite();

  let { here = null }: { /** "This Vesper" in lines (`detailsLines` of `GET /server/details`), null: not shown. */ here?: string[] | null } = $props();
  let displayOpen = $state<string | null>(null);
  let unreached = $derived(notReached(displays.state));
  /** Who installs a machine's updates, when another program carries its IDN Node. */
  const updatesNote = (d: SiteDevice): string | null => (d.updateManagedBy ? `Carried by ${productName(d.updateManagedBy)}` : null);
  const facts = (d: SiteDevice): string[] =>
    d.machine ? machineLines(d.machine, { online: d.health !== "offline" && d.health !== "removed", nodeStartedAt: d.nodeStartedAt }) : [];
  const products = (d: SiteDevice): string => (d.services ?? []).map((s) => s.name).filter((n) => n).join(", ");

  let identifying = $state<Record<string, boolean>>({});
  let logsOpen = $state<string | null>(null);
  let removeAsk = $state<string | null>(null);
  let restartOpen = $state<string | null>(null);

  let list = $derived(sitePage.devices.filter((d) => d.health !== "removed" && !d.builtIn));
  /** The server's own services in its site. */
  let own = $derived(sitePage.devices.filter((d) => d.health !== "removed" && d.builtIn));

  // The link test: operators and admins; a refusal (busy) shown on the device's row.
  let canTest = $derived(!!sitePage.status?.you && sitePage.status.you.role !== "viewer");
  let testing = $state<Record<string, boolean>>({});
  let testRefused = $state<Record<string, string>>({});
  let anyOnLink = $derived(list.some((d) => d.link));
  let running = $derived(list.some((d) => d.link?.test?.state === "running"));
  let now = $state(Date.now());
  // Read again every 2 s while a link is tested, else every 15 s: a device can go without the
  // site telling an event.
  $effect(() => {
    const t = setInterval(() => void sitePage.loadDevices(), running ? 2000 : 15_000);
    return () => clearInterval(t);
  });
  $effect(() => {
    if (sitePage.devices) now = Date.now();
  });
  async function testLink(d: SiteDevice) {
    const s = sitePage.client();
    if (!s) return;
    testing = { ...testing, [d.fingerprint]: true };
    testRefused = Object.fromEntries(Object.entries(testRefused).filter(([k]) => k !== d.fingerprint));
    try {
      await s.linkTest(d.fingerprint);
    } catch (e) {
      testRefused = { ...testRefused, [d.fingerprint]: errorText(e) };
    } finally {
      testing = { ...testing, [d.fingerprint]: false };
      void sitePage.loadDevices();
    }
  }
  let removed = $derived(sitePage.devices.filter((d) => d.health === "removed"));

  async function identify(d: SiteDevice) {
    const ok = await sitePage.act(`Identifying ${d.name}`, (s) => s.identify(d.fingerprint, { seconds: 10 }));
    if (!ok) return;
    identifying = { ...identifying, [d.fingerprint]: true };
    setTimeout(() => (identifying = { ...identifying, [d.fingerprint]: false }), 10_000);
  }
  async function identifyAll() {
    for (const d of list) if (d.node && d.health !== "offline") void identify(d);
  }
  const services = (d: SiteDevice): DeviceService[] => d.services ?? [];
  async function restart(d: SiteDevice) {
    if (services(d).length) {
      removeAsk = null;
      logsOpen = null;
      restartOpen = restartOpen === d.fingerprint ? null : d.fingerprint;
      return;
    }
    // No services reported: ask for the service's id.
    const service = await sitePage.askText(`Restart a service on ${d.name}`, "", "Restart", "Service");
    if (!service) return;
    await sitePage.act(`Restarting ${d.name}`, (s) => s.restart(d.fingerprint, { service }), sitePage.loadDevices);
  }
  async function restartService(d: SiteDevice, s: DeviceService) {
    const ok = await sitePage.act(`Restarting ${s.name} on ${d.name}`, (c) => c.restart(d.fingerprint, { service: s.id }), sitePage.loadDevices);
    if (ok) restartOpen = null;
  }
  function toggleLogs(d: SiteDevice) {
    removeAsk = null;
    restartOpen = null;
    logsOpen = logsOpen === d.fingerprint ? null : d.fingerprint;
  }
  async function remove(d: SiteDevice) {
    removeAsk = null;
    await sitePage.act(`Removing ${d.name}`, (s) => s.removeDevice(d.fingerprint), () => Promise.all([sitePage.loadDevices(), sitePage.loadEvents()]));
  }
  async function setRelay(d: SiteDevice, on: boolean) {
    await sitePage.act(on ? `Letting ${d.name} relay pairings` : `Stopping ${d.name} relaying pairings`, (s) => s.setRelay(d.fingerprint, { on }), sitePage.loadDevices);
  }
  async function allow(d: SiteDevice) {
    await sitePage.act(`Letting ${d.name} ask again`, (s) => s.allowDevice(d.fingerprint), sitePage.loadDevices);
  }
</script>

<div class="st-head">
  <h1>Devices</h1>
  <span class="sub">{deviceSummary(sitePage.devices)}</span>
  <span class="st-grow"></span>
  <Button size="sm" onclick={identifyAll} disabled={!list.some((d) => d.node && d.health !== "offline")}>Identify all</Button>
</div>

{#if sitePage.problems.devices}<p class="st-problem">Couldn't read the devices: {sitePage.problems.devices}</p>{/if}

{#if anyOnLink && sitePage.linkNeed}<p class="st-meta need" data-testid="site-link-need">{needText(sitePage.linkNeed)}</p>{/if}

{#if here || own.length}
  <section class="here" aria-label="This Vesper" data-testid="this-vesper">
    <span class="st-strong">{here?.[0] ?? "The site's server"}</span>
    {#if here}<span class="st-meta">{here.slice(1).join(" · ")}</span>{/if}
    {#if own.length}
      <ul class="own" aria-label="Built-in services" data-testid="site-own-services">
        {#each own as d (d.fingerprint)}
          <li>
            <span>{d.name}</span>
            <StatusDot status={HEALTH[d.health]?.status ?? "off"} label={healthText(d)} />
            {#each d.problems.filter((p) => p.text !== d.reason) as p (p.problem)}<span class="st-meta">{p.text}</span>{/each}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

<div class="st-table-wrap">
  <table class="st" data-testid="site-devices">
    <thead><tr><th class="dev">Device</th><th class="state">Status</th><th>Version</th><th aria-label="Actions"></th></tr></thead>
    <tbody>
      {#each list as d (d.fingerprint)}
        {@const off = d.health === "offline" || d.health === "restarting" || !d.node}
        {@const f = facts(d)}
        {@const box = displays.of(d.fingerprint)}
        <tr class:ident={identifying[d.fingerprint]}>
          <td>
            <span class="st-two">
              <span class="st-strong">{d.name}</span>
              <span class="st-meta"
                >{deviceKindLine(d)}{#if relayToggle(d)}
                  <button
                    type="button"
                    class="relay"
                    onclick={() => setRelay(d, !d.relay)}
                    title={d.relay
                      ? "Stop showing the site's pairing codes here: pairings through it wait for an admin's approval"
                      : "Show the site's pairing codes here, so a computer typing one pairs without approval"}
                    >{d.relay ? "Relay off" : "Relay on"}</button
                  >{/if}</span
              >
              {#if products(d)}<span class="st-meta">Runs {products(d)}</span>{/if}
              <BoxCodexPicker fingerprint={d.fingerprint} />
              {#if box}<span class="st-meta" class:mwarn={!box.reachable} data-testid="device-display">{boxSummary(box)}</span>{/if}
              {#if f.length}
                <span class="st-meta facts" data-testid="device-machine" title={f.join("\n")}>
                  {#each f as x, i (i)}<span class="fact">{x}{i < f.length - 1 ? " ·" : ""}</span>{" "}{/each}
                </span>
              {/if}
            </span>
            {#if d.link}
              {@const slow = slowText(d.link, sitePage.linkNeed)}
              <div class="link-block">
                <div class="st-meta" data-testid="device-link">{linkLine(d.link)}</div>
                {#if slow}<div class="slow" role="status" data-testid="device-link-slow">{slow}{d.link.slowSince ? ` (since ${formatWhen(d.link.slowSince, now)})` : ""}</div>{/if}
                {#if d.link.test}{@const t = testLine(d.link.test, now)}<div class="test" data-testid="device-link-test"><StatusDot status={t.status} pulse={d.link.test.state === "running"} label={t.text} /></div>{/if}
                {#if testRefused[d.fingerprint]}<div class="refused" role="alert" data-testid="device-link-refused">{testRefused[d.fingerprint]}</div>{/if}
                {#if canTest}
                  <div class="test-btn">
                    <Button size="sm" onclick={() => testLink(d)} disabled={testing[d.fingerprint] || d.link.test?.state === "running"} title="Measure what this machine's link carries: at most 16 MiB or 5 s each way. Refused while the link is busy (over 2 Mbit/s).">{d.link.test?.state === "running" || testing[d.fingerprint] ? "Testing…" : "Test link"}</Button>
                  </div>
                {/if}
              </div>
            {/if}
          </td>
          <td class="status">
            <StatusDot status={HEALTH[d.health]?.status ?? "off"} label={healthText(d)} />
            {#if connectionText(d)}<div class="st-meta" data-testid="device-connection">{connectionText(d)}</div>{/if}
            {#each d.problems.filter((p) => p.text !== d.reason) as p (p.problem)}
              <div class="st-meta problem">{p.text}</div>
            {/each}
          </td>
          <td class="ver">
            {d.version ?? "–"}
            {#if idnCompatBadge(d)}{@const b = idnCompatBadge(d)!}<span class="compat" data-testid="device-idn-compat" title={b.title}>{b.label}</span>{/if}
            {#if updatesNote(d)}<div class="st-meta managed" data-testid="device-updates" title="The application that carries this machine's IDN Node and installs its updates">{updatesNote(d)}</div>{/if}
          </td>
          <td class="actions">
            {#if d.node}
              <Button size="sm" onclick={() => identify(d)} disabled={off}>{identifying[d.fingerprint] ? "Identifying…" : "Identify"}</Button>
              <Button size="sm" onclick={() => restart(d)} disabled={off} aria-expanded={services(d).length ? restartOpen === d.fingerprint : undefined}>Restart</Button>
              <Button size="sm" onclick={() => toggleLogs(d)} aria-expanded={logsOpen === d.fingerprint}>Logs</Button>
            {/if}
            {#if box}<Button size="sm" onclick={() => (displayOpen = displayOpen === d.fingerprint ? null : d.fingerprint)} aria-expanded={displayOpen === d.fingerprint}>Display machine</Button>{/if}
            <Button size="sm" onclick={() => ((removeAsk = removeAsk === d.fingerprint ? null : d.fingerprint), (logsOpen = null), (restartOpen = null))} aria-expanded={removeAsk === d.fingerprint}>Remove from site</Button>
          </td>
        </tr>
        {#if restartOpen === d.fingerprint && services(d).length}
          <tr>
            <td colspan="4" class="services">
              <span class="st-strong">Restart a service on {d.name}</span>
              <ul data-testid="device-services" aria-label={`Services of ${d.name}`}>
                {#each services(d) as s (s.id)}
                  {@const st = serviceState(d.restarting.includes(s.id) ? "restarting" : s.state)}
                  <li>
                    <span class="svc-name">{s.name}</span>
                    <StatusDot status={st.status} label={st.label} />
                    <Button size="sm" onclick={() => restartService(d, s)} disabled={!canRestartService(s, d.restarting)}>Restart</Button>
                  </li>
                {/each}
              </ul>
            </td>
          </tr>
        {/if}
        {#if box && displayOpen === d.fingerprint}
          <tr>
            <td colspan="4" class="services"><DisplayUpkeep {box} {displays} /></td>
          </tr>
        {/if}
        {#if logsOpen === d.fingerprint}
          <tr>
            <td colspan="4" class="logs">
              <DeviceLogs device={d} />
            </td>
          </tr>
        {/if}
        {#if removeAsk === d.fingerprint}
          <tr>
            <td colspan="4">
              <div class="st-confirm" role="alertdialog" aria-label={`Remove ${d.name} from the site`}>
                <span class="st-two st-grow">
                  <span class="st-strong">Remove {d.name} from the site?</span>
                  <span class="st-meta">It stops working with the site right away and will need to join again.</span>
                </span>
                <Button size="sm" onclick={() => (removeAsk = null)}>Cancel</Button>
                <Button size="sm" variant="danger" onclick={() => remove(d)}>Remove from site</Button>
              </div>
            </td>
          </tr>
        {/if}
      {:else}
        <tr><td colspan="4" class="st-empty">No other machines in the site yet.</td></tr>
      {/each}
    </tbody>
  </table>
</div>

{#if displays.problem}<p class="st-problem">Couldn't read the display machines: {displays.problem}</p>{/if}
{#if unreached.length}
  <section class="st-card" data-testid="displays-not-reached">
    <h2>Display machines not reached yet</h2>
    <span class="st-meta">Their screens show in Vesper Oriel once this server reaches them. Set the address when a machine isn't where the site sees it.</span>
    {#each unreached as b (b.machine)}
      <div class="st-two"><span class="st-strong">{b.name}</span>{#if b.problem}<span class="st-problem">{b.problem}</span>{/if}</div>
      <AddressForm box={b} {displays} />
    {/each}
  </section>
{/if}

{#if removed.length}
  <h2 class="st-section">Removed</h2>
  {#each removed as d (d.fingerprint)}
    <div class="st-row">
      <span>{d.name}</span>
      <span class="st-meta">removed or refused</span>
      <Button size="sm" onclick={() => allow(d)}>Let it ask again</Button>
    </div>
  {/each}
{/if}

<p class="st-note">Each machine's details come from its IDN Node, which reports every 30 s; older Nodes don't report them. Roles appear here once the site reports them. A Vesper box that joins is set to relay pairings: it shows the site's pairing codes, so a computer typing one there pairs without approval.</p>

<style>
  .mwarn {
    color: var(--warn);
  }
  tr.ident {
    background: #24223a;
  }
  .ver {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .managed {
    font-variant-numeric: normal;
  }
  /* A machine's IDN that doesn't work with the site's Site Manager. */
  .compat {
    display: inline-block;
    margin-left: 6px;
    padding: 0 6px;
    border-radius: 999px;
    border: 1px solid var(--warn);
    color: var(--warn);
    font-size: 11px;
    line-height: 16px;
    font-variant-numeric: normal;
    white-space: nowrap;
  }
  .problem {
    margin-top: 2px;
  }
  .slow {
    margin-top: 2px;
    color: var(--warn);
    font-size: var(--fs-sm);
  }
  .refused {
    margin-top: 2px;
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .test :global(.ui-status .label) {
    white-space: normal;
  }
  .need {
    margin: 0 0 10px;
  }
  .test-btn {
    margin-top: 4px;
  }
  .link-block {
    margin-top: 6px;
  }
  /* A machine's details: each fact whole on a line where it fits. */
  .fact {
    display: inline-block;
    max-width: 100%;
  }
  /* (Room for them: the status's reason wraps instead.) */
  th.dev {
    width: 36%;
  }
  .state {
    min-width: 170px;
  }
  /* A narrow window: the buttons go under each other instead of out of sight. */
  @media (max-width: 1250px) {
    :global(.st-page) td.actions {
      white-space: normal;
      min-width: 180px;
    }
    :global(.st-page) td.actions > :global(*) {
      margin-top: 4px;
    }
  }
  td.status :global(.ui-status .label) {
    white-space: normal;
  }
  .logs,
  .services {
    background: var(--surface-sunk);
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
  /* The relay toggle: a small link in the kind line (the actions stay one row at 1366). */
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
  .own {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 24px;
    margin: 6px 0 0;
    padding: 0;
    list-style: none;
  }
  .own li {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .here {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0 0 12px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-raised);
    border: 1px solid var(--line-strong);
  }
</style>
