<script lang="ts">
  // Devices: every computer, server and display box of the site in one list (`machines.ts` puts
  // the site's machines, its paired PCs and the Vesper Launchers together): how it is, its
  // programs, what it may do (its role) and Update. Details opens the rest under it: its
  // programs one by one (`MachineApps`), its own report with Identify, Restart, Logs and its
  // link (`MachineDevice`), Rename and Remove. Above the list: who is waiting to
  // be let in, Add a device (its button opens it) and the server with its own services in the site;
  // below, display machines never reached and removed devices, then the update settings.
  import type { PcRole, SiteDevice } from "$protocol";
  import { onDestroy, onMount } from "svelte";
  import { Button, StatusDot } from "@vesper/ui";
  import { updateFor } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import AddressForm from "../../displays/AddressForm.svelte";
  import { notReached } from "../../displays/displays";
  import { PC_ROLE_NAME, displayOnly, pcApps, removePcText } from "./access";
  import { HEALTH, formatWhen, healthText, needText } from "./logic";
  import { machineKind, machineStatus, machines, machinesSummary, readyUpdates, type Machine } from "./machines";
  import AddDevice from "./AddDevice.svelte";
  import MachineApps from "./MachineApps.svelte";
  import MachineDevice from "./MachineDevice.svelte";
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
    // A device can go without the site telling an event.
    const t = setInterval(() => ((now = Date.now()), void site.loadDevices()), 15_000);
    return () => clearInterval(t);
  });
  onDestroy(() => updates.close());

  let you = $derived(site.status?.you);
  let canAdmin = $derived(you?.role === "admin");
  let list = $derived(machines(site.devices, site.pcs, hasUpdates ? updates.launchers : []));
  let own = $derived(site.devices.filter((d) => d.health !== "removed" && d.builtIn));
  let removed = $derived(site.devices.filter((d) => d.health === "removed"));
  let unreached = $derived(notReached(displays.state));

  let adding = $state(false);
  let open = $state<string | null>(null);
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
    if (m.pc && n && n !== m.pc.name) void site.putPc(m.pc, { name: n }, `Renaming ${m.pc.name}`);
  }
  const focus = (node: HTMLInputElement) => queueMicrotask(() => node.select());
  const setRole = (m: Machine, role: PcRole) => m.pc && site.putPc(m.pc, { role }, `Making ${m.name} an ${PC_ROLE_NAME[role]} PC`);

  async function remove(m: Machine) {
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
    for (const { device: d } of list) if (d?.node && d.health !== "offline") void site.act(`Identifying ${d.name}`, (s) => s.identify(d.fingerprint, { seconds: 10 }));
  }

  interface Chip {
    text: string;
    /** `off`: not installed yet, or not running. */
    tone: "ok" | "off" | "bad";
    note?: string;
  }
  /** A machine's programs in short: its Launcher's report, else the keys its apps hold. */
  function chips(m: Machine): Chip[] {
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
  <span class="sub" data-testid="devices-summary">{machinesSummary(list, now)}</span>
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
{#if updates.problem}<p class="st-problem">Couldn't read the updates: {updates.problem}</p>{/if}
{#if site.linkNeed && list.some((m) => m.device?.link)}<p class="st-meta need" data-testid="site-link-need">{needText(site.linkNeed)}</p>{/if}

{#if here || own.length}
  <section class="here" aria-label="This server" data-testid="this-vesper">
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
    <thead><tr><th class="dev">Device</th><th class="state">Status</th><th>Programs</th><th>Role</th><th aria-label="Actions"></th></tr></thead>
    <tbody>
      {#each list as m (m.key)}
        {@const s = machineStatus(m, now)}
        {@const ready = readyUpdates(m.launcher)}
        <tr data-testid="site-device">
          <td>
            {#if renaming === m.key}
              <input
                use:focus
                type="text"
                class="rename"
                maxlength={40}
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
                <span class="st-meta">{machineKind(m)}</span>
              </span>
            {/if}
          </td>
          <td class="status"><StatusDot status={s.status} label={s.text} /></td>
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
            <Button size="sm" onclick={() => (open = open === m.key ? null : m.key)} aria-expanded={open === m.key}>Details</Button>
          </td>
        </tr>
        {#if open === m.key}
          <tr>
            <td colspan="5" class="details" data-testid="device-details">
              {#if m.launcher}<MachineApps entry={m.launcher} {canAdmin} />{/if}
              {#if m.device}{#key m.device.fingerprint}<MachineDevice device={m.device} />{/key}{/if}
              <div class="st-row foot">
                {#if m.pc}<span class="st-meta">Paired {formatWhen(m.pc.pairedAt, now)}{m.pc.via ? ` through ${m.pc.via}` : ""}</span>{/if}
                <span class="st-grow"></span>
                {#if canAdmin && m.pc}<Button size="sm" onclick={() => startRename(m)}>Rename</Button>{/if}
                {#if canAdmin && (m.pc || m.device)}<Button size="sm" onclick={() => void remove(m)}>Remove from site…</Button>{/if}
              </div>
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

{#if hasUpdates}<UpdateSettings />{/if}

<style>
  th.dev {
    width: 24%;
  }
  .state {
    min-width: 170px;
  }
  td.status :global(.ui-status .label) {
    white-space: normal;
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
</style>
