<script lang="ts">
  // Devices: every computer, server and display box of the site in one list (`machines.ts` puts
  // the site's machines, its paired PCs and the Vesper Launchers together): how it is, its
  // programs, what it may do (its role) and Update. Details opens the rest under it:
  // what is wrong on it (`MachineProblems`; its row counts what nobody acknowledged), its programs
  // one by one (`MachineApps`; on a Vesper server's line Services opens its switches,
  // `ServicesPanel`), its
  // own report with Identify, Restart, Logs and its link (`MachineDevice`), Rename and Remove.
  // The site's phones are rows of the list too, with a panel of their own (`PhoneDevice`).
  // Above the list: who is waiting to
  // be let in, Add a device (its button opens it), the server with its own services in the site
  // and the filters (All, Servers, Computers, Screens, Phones & tablets: `groupFilters`);
  // below, display machines never reached and removed devices, then the update settings.
  import type { PcRole, SiteDevice } from "$protocol";
  import { onDestroy, onMount, tick } from "svelte";
  import { Button, Segmented, StatusDot } from "@vesper/ui";
  import { launcherAlerts, updateFor } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import AddressForm from "../../displays/AddressForm.svelte";
  import { notReached } from "../../displays/displays";
  import { PC_ROLE_NAME, displayOnly, pcApps, removePcText } from "./access";
  import { countsText, machineCounts } from "./faults";
  import { HEALTH, formatWhen, healthText, isSiteDisplay, needText } from "./logic";
  import { SERVER_PRODUCT, groupFilters, isServer, machineGroup, machineKind, machineStatus, machines, machinesSummary, ownServer, readyUpdates, type Group, type Machine } from "./machines";
  import AddDevice from "./AddDevice.svelte";
  import MachineApps from "./MachineApps.svelte";
  import MachineDevice from "./MachineDevice.svelte";
  import MachineProblems from "./MachineProblems.svelte";
  import PhoneDevice from "./PhoneDevice.svelte";
  import { PHONE_NAME_MAX, givenChip } from "./phones";
  import ServicesPanel from "./ServicesPanel.svelte";
  import WaitingDevices from "./WaitingDevices.svelte";
  import UpdateSettings from "./UpdateSettings.svelte";

  let {
    here = null,
    elsewhere = null,
  }: {
    /** This server in lines (`detailsLines`), null: not shown. */
    here?: string[] | null;
    /** The site's server, when this one is part of another server's site. */
    elsewhere?: string | null;
  } = $props();
  const { page: site, displays, updates } = useSite();

  let hasUpdates = $derived(site.has("updates"));
  let now = $state(Date.now());
  onMount(() => {
    if (hasUpdates) updates.open();
    if (site.showServices) {
      site.showServices = false;
      open = OWN;
      servicesOpen = true;
      void tick().then(() => document.querySelector('[data-testid="services-panel"]')?.scrollIntoView({ block: "center" }));
    }
    const shown = list.find((m) => m.key === site.showDevice);
    site.showDevice = null;
    if (shown) {
      open = keyOf(shown);
      void tick().then(() => document.querySelector('[data-testid="device-details"]')?.scrollIntoView({ block: "center" }));
    }
    // A device can go without the site telling an event.
    const t = setInterval(() => ((now = Date.now()), void site.loadDevices(), void site.loadPhones()), 15_000);
    return () => clearInterval(t);
  });
  onDestroy(() => updates.close());

  let you = $derived(site.status?.you);
  let canAdmin = $derived(you?.role === "admin");
  let list = $derived(machines(site.devices, site.pcs, hasUpdates ? updates.launchers : [], site.phones));
  let own = $derived(site.devices.filter((d) => d.health !== "removed" && d.builtIn));
  let removed = $derived(site.devices.filter((d) => d.health === "removed"));
  let unreached = $derived(notReached(displays.state));

  let adding = $state(false);
  /** The server this app is connected to: its row, or (none) its card above the list. */
  const OWN = "own";
  let ownNode = $derived(site.status?.idnNode.fingerprint ?? null);
  let ownRow = $derived(ownServer(list, { fingerprint: ownNode, name: site.serverName }));
  const keyOf = (m: Machine) => (m === ownRow ? OWN : m.key);
  /** The filter above the list; one whose last machine left is All again. */
  let picked = $state<Group | "all">("all");
  let filters = $derived(groupFilters(list, ownRow, now, site.acked));
  let group = $derived(filters.some((f) => f.value === picked) ? picked : "all");
  let rows = $derived(group === "all" ? list : list.filter((m) => machineGroup(m, m === ownRow || isServer(m)) === group));
  /** The row whose panel is open. */
  let open = $state<string | null>(null);
  /** In that panel the server's services are open. */
  let servicesOpen = $state(false);
  function toggle(key: string) {
    open = open === key ? null : key;
    servicesOpen = false;
  }
  let renaming = $state<string | null>(null);
  let draft = $state("");

  function startRename(m: Machine) {
    renaming = m.key;
    draft = m.name;
  }
  function commit(m: Machine) {
    if (renaming !== m.key) return;
    const n = draft.trim();
    renaming = null;
    if (!n || n === m.name) return;
    const { phone, pc } = m;
    if (phone) void site.act(`Renaming ${phone.name}`, (s) => s.patchPhone(phone.id, { name: n }), site.loadPhones);
    else if (pc) void site.putPc(pc, { name: n }, `Renaming ${pc.name}`);
  }
  const focus = (node: HTMLInputElement) => queueMicrotask(() => node.select());
  const setRole = (m: Machine, role: PcRole) => m.pc && site.putPc(m.pc, { role }, `Making ${m.name} an ${PC_ROLE_NAME[role]} PC`);

  async function remove(m: Machine) {
    const { phone } = m;
    if (phone) {
      const text = "It stops working with every program of the site right away. To use it again, add it as a new device.";
      if (await site.confirm(`Remove ${phone.name}?`, text, "Remove")) await site.act(`Removing ${phone.name}`, (s) => s.removePhone(phone.id), site.loadPhones);
      return;
    }
    const mine = !!m.pc && m.pc.id === you?.pc?.id;
    const text = m.pc ? removePcText(m.pc, mine) : "It stops working with the site right away and will need to join again.";
    if (!(await site.confirm(`Remove ${m.name}?`, text, "Remove"))) return;
    const { device, pc } = m;
    if (pc) await site.removePc(pc);
    // (A PC that joined at its Launcher's pairing leaves with its row: `SiteDevice.pc`.)
    if (device && !(pc && device.pc === pc.id)) await site.act(`Removing ${m.name}`, (s) => s.removeDevice(device.fingerprint), () => Promise.all([site.loadDevices(), site.loadEvents()]));
  }
  async function allow(d: SiteDevice) {
    await site.act(`Letting ${d.name} ask again`, (s) => s.allowDevice(d.fingerprint), site.loadDevices);
  }
  async function update(m: Machine) {
    if (!m.launcher) return;
    for (const u of readyUpdates(m.launcher)) if (!(await updates.queue(m.launcher.report.machineId, { type: "update", product: u.product, version: u.version }))) return;
  }
  async function identifyAll() {
    for (const { device: d } of list) {
      if (!d || d.health === "offline") continue;
      // (An Android display is asked over the site's link, when it is on it.)
      if (isSiteDisplay(d)) {
        if (displays.of(d.fingerprint)?.viaSite) void displays.identify(d.fingerprint, d.name);
      } else if (d.node) void site.act(`Identifying ${d.name}`, (s) => s.identify(d.fingerprint, { seconds: 10 }));
    }
  }

  interface Chip {
    text: string;
    /** `off`: not installed yet, or not running. */
    tone: "ok" | "off" | "bad";
    note?: string;
  }
  /** A machine's programs in short: its Launcher's report, else the keys its apps hold. */
  function chips(m: Machine): Chip[] {
    if (m.phone) {
      const given = givenChip(m.phone);
      return given ? [{ text: given, tone: m.phone.state === "active" ? "ok" : "off" }] : [];
    }
    if (m.launcher)
      return m.launcher.report.products.map((p) => {
        const next = updateFor(m.launcher!, p.product);
        return { text: p.version ? `${p.name.replace(/^Vesper (?=\S)/, "")} ${p.version}` : `${p.name.replace(/^Vesper (?=\S)/, "")}: not installed yet`, tone: p.state === "failed" ? "bad" : p.version ? "ok" : "off", note: next ? `→ ${next}` : undefined };
      });
    if (m.pc) return pcApps(m.pc).filter((a) => a.state === "ok").map((a) => ({ text: a.text, tone: "ok" }));
    return (m.device?.services ?? []).filter((s) => s.state === "running").map((s) => ({ text: s.name, tone: "ok" }));
  }
</script>

<div class="st-head">
  <h1>Devices</h1>
  <span class="sub" data-testid="devices-summary">{machinesSummary(list, now, site.acked)}</span>
  <span class="st-grow"></span>
  <Button size="sm" onclick={identifyAll} disabled={!list.some((m) => m.device?.node && m.device.health !== "offline")}>Identify all</Button>
  {#if !elsewhere}<Button size="sm" variant={adding ? "secondary" : "primary"} onclick={() => (adding = !adding)} aria-expanded={adding}>{adding ? "Close" : "Add a device"}</Button>{/if}
</div>

{#if elsewhere}
  <p class="st-note" data-testid="site-elsewhere">This server is part of the site at {elsewhere}. The site's devices are looked after there: connect Vesper Site Manager to that server.</p>
{/if}
{#if adding && !elsewhere}<AddDevice />{/if}
<WaitingDevices />
{#if site.problems.devices}<p class="st-problem">Couldn't read the devices: {site.problems.devices}</p>{/if}
{#if site.problems.pcs}<p class="st-problem">Couldn't read the computers: {site.problems.pcs}</p>{/if}
{#if site.problems.phones}<p class="st-problem">Couldn't read the phones: {site.problems.phones}</p>{/if}
{#if updates.problem}<p class="st-problem">Couldn't read the updates: {updates.problem}</p>{/if}
{#if site.linkNeed && list.some((m) => m.device?.link)}<p class="st-meta need" data-testid="site-link-need">{needText(site.linkNeed)}</p>{/if}

{#if here || own.length}
  <section class="here" aria-label="This server" data-testid="this-vesper">
    <span class="st-strong">{here?.[0] ?? "The site's server"}</span>
    {#if here}<span class="st-meta">{here.slice(1).join(" · ")}</span>{/if}
    {#if !ownRow}
      <div class="st-row"><Button size="sm" onclick={() => toggle(OWN)} aria-expanded={open === OWN}>Services</Button></div>
      {#if open === OWN}
        <div class="opened">
          <MachineProblems device={null} fingerprint={ownNode} name={site.serverName ?? "This server"} server {canAdmin} />
          <ServicesPanel fingerprint={ownNode} name={site.serverName ?? "this server"} {canAdmin} />
        </div>
      {/if}
    {/if}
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

{#if filters.length}
  <div class="filters" data-testid="device-filters"><Segmented options={filters} value={group} label="Which devices are shown" size="sm" onchange={(g) => (picked = g)} /></div>
{/if}
<div class="st-table-wrap">
  <table class="st" data-testid="site-devices">
    <thead><tr><th class="dev">Device</th><th class="state">Status</th><th>Programs</th><th>Role</th><th aria-label="Actions"></th></tr></thead>
    <tbody>
      {#each rows as m (m.key)}
        {@const s = machineStatus(m, now, site.acked)}
        {@const ready = readyUpdates(m.launcher)}
        {@const key = keyOf(m)}
        {@const server = m === ownRow || isServer(m)}
        {@const wrong = machineCounts(m, site.acked)}
        <tr data-testid="site-device">
          <td>
            {#if renaming === m.key}
              <input
                use:focus
                type="text"
                class="rename"
                maxlength={m.phone ? PHONE_NAME_MAX : 40}
                aria-label="Device name"
                bind:value={draft}
                onkeydown={(e) => {
                  if (e.key === "Enter") commit(m);
                  if (e.key === "Escape") renaming = null;
                }}
                onblur={() => commit(m)}
              />
            {:else}
              <span class="st-two">
                <span class="st-strong">{m.name}{#if m.pc && m.pc.id === you?.pc?.id}<span class="tag">This PC</span>{/if}{#if m.pc?.setupHolder}<span class="tag setup">Sets up the site</span>{/if}</span>
                <span class="st-meta">{machineKind(m, server)}</span>
              </span>
            {/if}
          </td>
          <td class="status">
            <span class="with-count">
              <StatusDot status={s.status} label={s.text} />
              {#if wrong.errors + wrong.warnings}<span class="count" class:bad={wrong.errors > 0} role="img" title={countsText(wrong)} aria-label={countsText(wrong)} data-testid="device-count">{wrong.errors + wrong.warnings}</span>{/if}
            </span>
          </td>
          <td>
            <span class="apps">
              {#each chips(m) as c (c.text)}
                <span class="app {c.tone}">{c.text}{#if c.note}<span class="next">{" "}{c.note}</span>{/if}</span>
              {/each}
            </span>
          </td>
          <td>
            {#if m.pc && !displayOnly(m.pc)}
              <select aria-label={`Role of ${m.name}`} value={m.pc.role} disabled={!canAdmin} onchange={(e) => void setRole(m, e.currentTarget.value as PcRole)}>
                <option value="operator">{PC_ROLE_NAME.operator}</option>
                <option value="admin">{PC_ROLE_NAME.admin}</option>
              </select>
            {:else}<span class="st-meta">–</span>{/if}
          </td>
          <td class="actions">
            {#if ready.length}
              <Button size="sm" variant="primary" onclick={() => void update(m)} title={ready.map((u) => `${u.name} ${u.version}`).join(", ")}>{ready.length === 1 ? "Update" : `Update ${ready.length} programs`}</Button>
            {/if}
            <Button size="sm" onclick={() => toggle(key)} aria-expanded={open === key}>Details</Button>
          </td>
        </tr>
        {#if open === key}
          {@const fingerprint = m === ownRow ? ownNode : (m.device?.fingerprint ?? null)}
          {@const services = server && (!!fingerprint || m === ownRow) ? { fingerprint, name: m.name } : null}
          <tr>
            <td colspan="5" class="details" data-testid="device-details">
              {#if m.device || m === ownRow || (m.launcher && (m.launcher.online || launcherAlerts(m.launcher).length))}
                {#key fingerprint}<MachineProblems device={m.device} launcher={m.launcher} {fingerprint} name={m.name} server={!!services} {canAdmin} />{/key}
              {/if}
              {#if services && !m.launcher?.report.products.some((p) => p.product === SERVER_PRODUCT)}
                <!-- No Launcher lists Vesper here, so there is no line to open them from. -->
                {#key fingerprint}<ServicesPanel {fingerprint} name={m.name} {canAdmin} />{/key}
              {:else if server && !services}
                <p class="st-note" data-testid="services-not-joined">{m.name} isn't connected to this site yet, so its services can't be shown here. The Vesper Launcher on that computer shows them.</p>
              {/if}
              {#if m.launcher}<MachineApps entry={m.launcher} {canAdmin} {services} bind:servicesOpen />{/if}
              {#if m.phone}{#key m.phone.id}<PhoneDevice phone={m.phone} {canAdmin} {now} />{/key}{/if}
              {#if m.device}{#key m.device.fingerprint}<MachineDevice device={m.device} {server} />{/key}{/if}
              {#if m.pc || (canAdmin && (m.device || m.phone))}<div class="st-row foot">
                {#if m.pc}<span class="st-meta">Paired {formatWhen(m.pc.pairedAt, now)}{m.pc.via ? ` through ${m.pc.via}` : ""}</span>{/if}
                <span class="st-grow"></span>
                {#if canAdmin && (m.pc || m.phone)}<Button size="sm" onclick={() => startRename(m)}>Rename</Button>{/if}
                {#if canAdmin && (m.pc || m.device || m.phone)}<Button size="sm" onclick={() => void remove(m)}>Remove from site…</Button>{/if}
              </div>{/if}
            </td>
          </tr>
        {/if}
      {:else}
        <tr><td colspan="5" class="st-empty">No other devices yet.</td></tr>
      {/each}
    </tbody>
  </table>
</div>
<p class="st-note">An Operator runs the show. An Admin may also change the site: how much that means is set under Security.</p>

{#if displays.problem}<p class="st-problem">Couldn't read the display machines: {displays.problem}</p>{/if}
{#if unreached.length && (group === "all" || group === "screens")}
  <section class="st-card" data-testid="displays-not-reached">
    <h2>Display machines not reached yet</h2>
    <span class="st-meta">Their screens show in Vesper Oriel once this server reaches them. Set the address when a machine isn't where the site sees it.</span>
    {#each unreached as b (b.machine)}
      <div class="st-two"><span class="st-strong">{b.name}</span>{#if b.problem}<span class="st-problem">{b.problem}</span>{/if}</div>
      <AddressForm box={b} {displays} />
    {/each}
  </section>
{/if}

{#if removed.length && group === "all"}
  <h2 class="st-section">Removed</h2>
  {#each removed as d (d.fingerprint)}
    <div class="st-row">
      <span>{d.name}</span>
      <span class="st-meta">removed or refused</span>
      <Button size="sm" onclick={() => allow(d)}>Let it ask again</Button>
    </div>
  {/each}
{/if}

{#if hasUpdates}<UpdateSettings />{/if}

<style>
  th.dev {
    width: 24%;
  }
  .state {
    min-width: 170px;
  }
  /* A small window: the buttons on two lines rather than a squeezed name. */
  @media (max-width: 1150px) {
    td.actions.actions.actions {
      min-width: 172px;
      white-space: normal;
      line-height: 2.4;
    }
  }
  td.status :global(.ui-status .label) {
    white-space: normal;
  }
  /* How many errors and warnings a machine has now. */
  .with-count {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .count {
    flex: none;
    display: inline-block;
    margin-left: 6px;
    padding: 0 6px;
    border-radius: 999px;
    border: 1px solid var(--warn);
    color: var(--warn);
    font-size: 11px;
    line-height: 16px;
    font-variant-numeric: tabular-nums;
  }
  .count.bad {
    border-color: var(--danger-text);
    color: var(--danger-text);
  }
  .tag {
    margin-left: 8px;
    padding: 1px 7px;
    border-radius: 9px;
    background: var(--accent-sel);
    color: var(--text-strong);
    font-size: var(--fs-xs);
    font-weight: 600;
  }
  .tag.setup {
    background: var(--surface-raised);
  }
  .apps {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 14px;
    font-variant-numeric: tabular-nums;
  }
  .app {
    white-space: nowrap;
  }
  .app.off {
    color: var(--text-label);
  }
  .app.bad {
    color: var(--warn);
  }
  .next {
    color: var(--accent-link);
  }
  .rename {
    width: 100%;
    max-width: 260px;
  }
  .details {
    background: var(--surface-sunk);
  }
  .details > :global(* + *) {
    margin-top: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .filters {
    margin: 0 0 10px;
  }
  .need {
    margin: 0 0 10px;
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
  .here .st-row {
    margin: 6px 0;
  }
  .opened {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
</style>
