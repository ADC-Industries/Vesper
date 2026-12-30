<script lang="ts">
  // Programs (behind the gear): one table. The version here, the newest one (a click updates to
  // it, after a question), Open (Start and Stop for what runs in the background), and Install or
  // Uninstall. What is wrong with a program stands under its row.
  import ArrowUp from "lucide-svelte/icons/circle-arrow-up";
  import AppIcon from "../AppIcon.svelte";
  import { INSTALL_ASK, programs, type ProgramRow } from "../home";
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let rows = $derived(programs(ov, st.machine, { inTray: st.inTray, openApps: st.openApps, busy: st.cardUi }, { add: st.add.list }, st.now));
  let ready = $derived(rows.filter((r) => r.update && !r.busy).length);
  let local = $derived(L.localUpdates(ov));
  let source = $derived(L.updateSource(ov, st.now));
  const set = (r: ProgramRow, v: { asking?: boolean; dismissed?: boolean }) => (st.cardUi[r.product] = { ...st.cardUi[r.product], ...v });
  const run = (fn: () => Promise<unknown> | unknown) => void st.act(fn);
  function change(r: ProgramRow) {
    if (r.change === "installNow") run(() => st.installNow(r.product));
    else if (r.change === "install") run(() => st.installHere(r.key));
    else st.manage(r.key, false);
  }
  function open(r: ProgramRow) {
    if (r.open!.act === "open") st.openApp(r.product);
    else run(() => st.startStop(r.product, r.open!.act as "start" | "stop"));
  }
</script>

<div class="wrap">
  <table>
    <thead>
      <tr><th>Program</th><th>Current version</th><th>Newest version</th><th><span class="sr">Open</span></th><th><span class="sr">Install or uninstall</span></th></tr>
    </thead>
    <tbody>
      {#each rows as r (r.key)}
        {@const asks = !!st.cardUi[r.product]?.asking && !r.busy}
        {@const asking = asks && r.update}
        {@const askNow = asks && r.change === "installNow"}
        <tr class="prod" class:bad={r.bad} class:more={asking || askNow || !!r.note} data-product={r.product}>
          <th scope="row"><span class="n"><span class:no={!r.installed}><AppIcon product={r.product} size={28} /></span>{r.name}</span></th>
          <td class="v"
            >{#if r.current}{r.current}{:else}<span class="none">{r.installed ? "—" : "Not installed"}</span>{/if}
            {#if r.back && !r.busy}<button type="button" class="link back" data-act="rollback" onclick={() => run(() => st.updateOrRollback(r.product, "rollback"))}>Go back to {r.back}</button>{/if}</td
          >
          <td class="v">
            {#if r.busy}<span class="c-work">{r.busy}</span>
            {:else if r.update}<button type="button" class="new" data-act="update-ask" aria-expanded={asking} title="Update {r.name} to {r.newest}" onclick={() => set(r, { asking: !asking })}
                ><ArrowUp size={15} /><span class="sr">Update to{" "}</span>{r.newest}</button
              >
            {:else if r.newest}<span class:c-upd={r.installed && r.newest !== r.current} class:none={r.newest === r.current}>{r.newest}</span>
            {:else}<span class="none">—</span>{/if}
          </td>
          <td class="b">
            {#if r.open}<button type="button" class="btn sm {r.open.act === 'open' ? (r.open.on ? 'on' : 'pri') : ''}" data-act={r.open.act === "open" ? "open-app" : r.open.act} disabled={!!r.busy} onclick={() => open(r)}
                >{r.open.label}<span class="sr">{" "}{r.name}</span></button
              >{/if}
          </td>
          <td class="b">
            {#if r.change}<button type="button" class="btn sm" data-act="manage" data-key={r.key} disabled={!!r.busy} onclick={() => change(r)}
                >{r.change === "uninstall" ? "Uninstall" : "Install"}<span class="sr">{" "}{r.name}</span></button
              >{/if}
          </td>
        </tr>
        {#if asking}
          <tr class="under ask"
            ><td colspan="5"
              ><div class="line">
                <span class="grow">Update {r.name} to {r.newest}? It closes for about a minute. Don't update during a service.</span>
                <button type="button" class="btn sm" data-act="update-no" onclick={() => set(r, { asking: false })}>Not now</button>
                <button type="button" class="btn pri sm" data-act="update-now" onclick={() => run(() => st.updateOrRollback(r.product, "update-now"))}>Update now</button>
              </div></td
            ></tr
          >
        {:else if askNow}
          <tr class="under ask"
            ><td colspan="5"
              ><div class="line" role="group" aria-label="Install {r.name} now?">
                <span class="grow">Install {r.name} now? {INSTALL_ASK}</span>
                <button type="button" class="btn sm" data-act="install-now-no" onclick={() => (st.cardUi[r.product] = {})}>Not now</button>
                <button type="button" class="btn pri sm" data-act="install-now-yes" onclick={() => run(() => st.installNow(r.product, true))}>Install now</button>
              </div></td
            ></tr
          >
        {:else if r.note}
          <tr class="under" class:bad={r.bad}
            ><td colspan="5"
              ><div class="line" role={r.bad ? "alert" : undefined}>
                <span class="grow">{r.note}</span>
                {#if r.log}<button type="button" class="link" data-act="logs" onclick={() => void st.showLogs(r.product)}>See what happened</button>{/if}
                {#if r.note.startsWith("The update")}<button type="button" class="link" data-act="dismiss" onclick={() => set(r, { dismissed: true })}>OK</button>{/if}
              </div></td
            ></tr
          >
        {/if}
      {/each}
    </tbody>
  </table>
</div>
<div class="foot">
  <span class="grow" role="status" data-testid={local ? "update-source" : "updates-managed"}
    >{!local ? "The site updates this PC: an admin starts it in Vesper Site Manager ▸ Devices." : ready ? (ready === 1 ? "1 update is ready." : `${ready} updates are ready.`) : (source?.upToDate ?? "")}</span
  >
  {#if ready > 1}<button type="button" class="btn pri sm" data-act="update-all" onclick={() => run(() => st.updateAll())}>Update everything</button>{/if}
</div>

<style>
  .wrap {
    flex: none;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--panel);
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th,
  td {
    padding: 9px 8px;
    text-align: left;
    white-space: nowrap;
  }
  th:first-child {
    padding-left: 14px;
  }
  td:last-child {
    padding-right: 14px;
  }
  thead th {
    font-size: 12px;
    font-weight: 600;
    color: var(--label);
  }
  tbody tr:not(.under) {
    border-top: 1px solid var(--line);
  }
  .n {
    display: flex;
    align-items: center;
    gap: 10px;
    font-weight: 650;
  }
  .no {
    display: flex;
    filter: grayscale(1);
    opacity: 0.5;
  }
  .v {
    font-variant-numeric: tabular-nums;
  }
  .none {
    color: var(--label);
  }
  .back {
    display: block;
    font-size: 11.5px;
  }
  .new {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 11px 0 8px;
    border-radius: 14px;
    border: 1px solid var(--accent);
    background: var(--sel);
    color: var(--text);
    font-weight: 650;
    cursor: pointer;
  }
  .new:hover {
    background: var(--accent);
    color: #fff;
  }
  .b {
    width: 1px;
  }
  .b .btn {
    width: 86px;
    justify-content: center;
  }
  .b .on {
    background: var(--ok-bg);
    border-color: var(--ok-line);
    color: var(--ok-text);
  }
  .under td {
    padding: 0 14px 10px;
    white-space: normal;
  }
  .under .line {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-left: 38px;
    font-size: 12.5px;
    color: var(--label);
  }
  .under.bad .line {
    color: var(--bad-text);
  }
  .under.ask .line {
    color: var(--text);
  }
  tr.bad {
    background: var(--bad-bg);
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    padding: 0 2px;
    font-size: 12.5px;
    color: var(--label);
  }
  /* A narrow window: the name and the buttons on one line, the versions under them. */
  @media (max-width: 600px) {
    table,
    tbody {
      display: block;
    }
    thead {
      display: none;
    }
    tbody tr:not(.under) {
      display: grid;
      grid-template-columns: auto minmax(0, 1fr) auto auto;
      align-items: center;
      gap: 4px 6px;
      padding: 9px 12px;
    }
    tbody tr:first-child {
      border-top: 0;
    }
    tr.prod > * {
      padding: 0;
    }
    tr.prod > th {
      grid-area: 1 / 1 / 2 / 3;
    }
    tr.prod > td:nth-child(4) {
      grid-area: 1 / 3;
    }
    tr.prod > td:nth-child(5) {
      grid-area: 1 / 4;
    }
    tr.prod > td:nth-child(2) {
      grid-area: 2 / 1;
      padding-left: 38px;
    }
    tr.prod > td:nth-child(3) {
      grid-area: 2 / 2 / 3 / 5;
      justify-self: end;
    }
    tr.prod > td:nth-child(3)::before {
      content: "Newest ";
      color: var(--label);
    }
    .b {
      width: auto;
    }
    .b .btn {
      width: 78px;
    }
    .under,
    .under td {
      display: block;
    }
    .under .line {
      flex-wrap: wrap;
    }
    .under .line .grow {
      flex-basis: 100%;
    }
  }
</style>
