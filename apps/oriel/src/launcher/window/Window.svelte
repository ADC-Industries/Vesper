<script lang="ts">
  // The Launcher's main window: this PC (name, role, system, site, health), the tabs
  // (Products, Diagnostics, Logs, This PC) and the leave dialog.
  import * as L from "../logic";
  import type { LauncherState, Tab } from "../state.svelte";
  import SiteButton from "./SiteButton.svelte";
  import ProductsTab from "./ProductsTab.svelte";
  import DiagTab from "./DiagTab.svelte";
  import LogsTab from "./LogsTab.svelte";
  import PcTab from "./PcTab.svelte";
  import LeaveDialog from "./LeaveDialog.svelte";
  import WaitingDialog from "./WaitingDialog.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov);
  let j = $derived(ov?.setup.join);
  let pill = $derived<[string, string, string]>(
    j?.state === "joined"
      ? ov?.channel.problem
        ? ["Can't reach the server", "bad", "bad"]
        : ["Joined " + L.siteName(ov), "ok", ""]
      : j?.state === "waiting"
        ? ["Waiting for approval", "work", ""]
        : ["Not in a site", "off", ""],
  );
  let role = $derived(st.machine?.role ? st.roleName(st.machine.role) : "Not set up yet");
  let ask = $derived(L.waitingAsk(ov));
  let crashed = $derived((ov?.status.products ?? []).filter((p) => p.state === "failed").length);
  let updates = $derived(Object.keys(ov?.available ?? {}).length);
  let tabs = $derived<[Tab, string, number, string][]>([
    ["products", "Products", crashed + updates, crashed || (j?.state === "joined" && ov?.channel.problem) ? "bad" : ""],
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
    <div class="pc">
      <div class="col" style="gap:2px"><span class="nm">{ov.status.machineName}</span><span class="sub">{role} · {L.osName(ov.status.platform)}</span></div>
      <span class="pill {pill[2]}"><span class="dot {pill[1]}" aria-hidden="true"></span>{pill[0]}</span><SiteButton {st} where="head" /><span class="grow"></span>
      {#each L.health(ov.status.health) as [n, v] (n)}
        <div class="hl" role="img" aria-label="{n} {v}%">
          <span class="l"><span>{n}</span><b>{v}%</b></span><span class="b"><span class:hi={v > 90} style="width:{v}%"></span></span>
        </div>
      {/each}
    </div>
    <div role="tablist" aria-label="Launcher" class="tabs">
      {#each tabs as [id, n, b, cls] (id)}
        <button
          type="button"
          role="tab"
          id="tab-{id}"
          class="tab"
          aria-selected={st.tab === id}
          aria-controls="panel"
          data-act="tab"
          data-v={id}
          tabindex={st.tab === id ? 0 : -1}
          onclick={() => void st.act(() => st.openTab(id))}
          >{n}{#if b}<span class="badge {cls}">{b}<span class="sr"> need attention</span></span>{/if}</button
        >
      {/each}
    </div>
    <div class="scroll body" id="panel" role="tabpanel" aria-labelledby="tab-{st.tab}">
      {#if st.tab === "products"}<ProductsTab {st} />
      {:else if st.tab === "diag"}<DiagTab {st} />
      {:else if st.tab === "logs"}<LogsTab {st} />
      {:else}<PcTab {st} />{/if}
    </div>
    {#if st.dialog}<LeaveDialog {st} />{:else if ask}{#key ask.product}<WaitingDialog {st} {ask} />{/key}{/if}
  </div>
{/if}
