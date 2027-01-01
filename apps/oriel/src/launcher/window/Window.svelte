<script lang="ts">
  // The Launcher's main window: home (this PC's name, its site and the apps) and, behind the
  // gear, the tabs (Programs, Services on a PC with the Vesper server, Diagnostics, Logs, This PC)
  // with this PC's numbers.
  import * as L from "../logic";
  import type { LauncherState, Tab } from "../state.svelte";
  import ArrowLeft from "lucide-svelte/icons/arrow-left";
  import Settings from "lucide-svelte/icons/settings";
  import Home from "./Home.svelte";
  import PcName from "./PcName.svelte";
  import SiteButton from "./SiteButton.svelte";
  import ProductsTab from "./ProductsTab.svelte";
  import ServicesTab from "./ServicesTab.svelte";
  import DiagTab from "./DiagTab.svelte";
  import LogsTab from "./LogsTab.svelte";
  import PcTab from "./PcTab.svelte";
  import LeaveDialog from "./LeaveDialog.svelte";
  import WaitingDialog from "./WaitingDialog.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov);
  let j = $derived(ov?.setup.join);
  let link = $derived(L.linkLine(ov));
  let pill = $derived<[string, string, string]>(
    j?.state === "joined"
      ? ov?.channel.problem
        ? [L.unanswered(ov) ?? "Can't reach the server", "bad", "bad"]
        : link?.kind === "again"
          ? ["Pair this PC again", "bad", "bad"]
          : link?.kind === "waiting"
            ? [`Connecting to ${L.siteName(ov)}…`, "work", ""]
            : ["Joined " + L.siteName(ov), "ok", ""]
      : j?.state === "waiting"
        ? ["Waiting for approval", "work", ""]
        : ["Not in a site", "off", ""],
  );
  let role = $derived(st.machine?.role ? st.roleName(st.machine.role) : "Not set up yet");
  let ask = $derived(L.waitingAsk(ov));
  let crashed = $derived((ov?.status.products ?? []).filter((p) => p.state === "failed").length);
  let updates = $derived(Object.keys(ov?.available ?? {}).length);
  let issues = $derived(st.diag.data?.doctor.problems ?? 0);
  let server = $derived(st.serverInstalled());
  // (The server was uninstalled while its services were shown.)
  let tab = $derived<Tab>(st.tab === "services" && !server ? "products" : st.tab);
  let tabs = $derived<[Tab, string, number, string][]>([
    ["products", "Programs", crashed + updates, crashed || (j?.state === "joined" && ov?.channel.problem) ? "bad" : ""],
    ...(server ? [["services", "Services", 0, ""] as [Tab, string, number, string]] : []),
    ["diag", "Diagnostics", st.diag.data ? st.diag.data.doctor.problems + st.diag.data.doctor.warnings : 0, "bad"],
    ["logs", "Logs", 0, ""],
    ["pc", "This PC", 0, ""],
  ]);
</script>

{#if !ov}
  <div class="frame">
    <div class="wait">
      <span class="spin" aria-hidden="true"></span>
      <h1 class="h">Waiting for the Vesper Launcher service</h1>
      <p class="p" style="max-width:420px">It runs in the background on this PC and starts with it. If this stays, restart the computer, or ask whoever looks after your church's Vesper setup.</p>
    </div>
  </div>
{:else}
  <div class="frame window">
    {#if st.tab === "home"}
      <div class="pc home">
        <span class="nm">{ov.status.machineName}</span>
        <span class="where {pill[2] ? 'c-bad' : ''}" title={link?.text}><span class="dot {pill[1]}" aria-hidden="true"></span>{pill[1] === "ok" ? L.siteName(ov) : pill[0]}</span>
        <span class="grow"></span>
        <button type="button" class="gear" data-act="gear" aria-label="Settings and details" title="Settings and details" onclick={() => void st.act(() => st.openTab("products"))}
          ><Settings size={18} />{#if issues}<span class="dot bad" aria-hidden="true"></span>{/if}</button
        >
      </div>
      <div class="scroll body" id="panel"><Home {st} /></div>
    {:else}
    <div class="pc head">
      <button type="button" class="gear" data-act="home-back" aria-label="Back" title="Back" onclick={() => void st.act(() => st.openTab("home"))}><ArrowLeft size={18} /></button>
      <div class="who">
        <PcName {st} />
        {#if st.pcEdit === null}<span class="sub">{role} · {L.osName(ov.status.platform)}</span>{/if}
      </div>
      <div class="meters">
        {#if st.pcEdit === null}
          {#each L.health(ov.status.health) as [n, v] (n)}
            <div class="hl" role="img" aria-label="{n} {v}%">
              <span class="l"><span>{n}</span><b>{v}%</b></span><span class="b"><span class:hi={v > 90} style="width:{v}%"></span></span>
            </div>
          {/each}
        {/if}
      </div>
      <div class="at">
        <SiteButton {st} />
        <span class="where {pill[2] ? 'c-bad' : ''}" title={link?.text}><span class="dot {pill[1]}" aria-hidden="true"></span><span class="t">{pill[0]}</span></span>
      </div>
    </div>
    <div role="tablist" aria-label="Launcher" class="tabs">
      {#each tabs as [id, n, b, cls] (id)}
        <button
          type="button"
          role="tab"
          id="tab-{id}"
          class="tab"
          aria-selected={tab === id}
          aria-controls="panel"
          data-act="tab"
          data-v={id}
          tabindex={tab === id ? 0 : -1}
          onclick={() => void st.act(() => st.openTab(id))}
          >{n}{#if b}<span class="badge {cls}">{b}<span class="sr">{" "}need attention</span></span>{/if}</button
        >
      {/each}
    </div>
    <div class="scroll body" id="panel" role="tabpanel" aria-labelledby="tab-{tab}">
      {#if tab === "products"}<ProductsTab {st} />
      {:else if tab === "services"}<ServicesTab {st} />
      {:else if tab === "diag"}<DiagTab {st} />
      {:else if tab === "logs"}<LogsTab {st} />
      {:else}<PcTab {st} />{/if}
    </div>
    {/if}
    {#if st.dialog}<LeaveDialog {st} />{:else if ask}{#key ask.product}<WaitingDialog {st} {ask} />{/key}{/if}
  </div>
{/if}

<style>
  .home {
    padding: 14px 16px 4px;
    border-bottom: 0 !important;
  }
  .home .nm {
    font-size: 19px;
  }
  /* The name, the numbers in the middle, the site on the right. */
  .head {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto minmax(0, 1fr);
    flex-wrap: nowrap;
  }
  .who {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .meters {
    display: flex;
    gap: 16px;
  }
  .at {
    justify-self: end;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 5px;
    min-width: 0;
    max-width: 100%;
    font-size: 12px;
  }
  .at .where {
    max-width: 100%;
  }
  .at .t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .where {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--label);
  }
  .gear {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--panel);
    color: var(--text-2);
    cursor: pointer;
  }
  .gear:hover {
    background: var(--overlay);
  }
  .gear .dot {
    position: absolute;
    top: -2px;
    right: -2px;
  }
</style>
