<script lang="ts">
  // One product on this PC: its tile, version and state, the "stopped by itself" panel, the
  // update's question and a failed update's outcome, and Open / Start / Stop / Update / Go back /
  // Logs. Its actions go through the shared machine state (`st.products`). Update and Go back
  // only while the site leaves updates to this PC (`L.localUpdates`); Launch (an app with a
  // window, in the tray app's window) asks the tray app to start it, and Open (one the tray app
  // says is open in this session: its state reads "Open") to bring its window to the front.
  import type { LauncherProduct } from "$protocol";
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, p }: { st: LauncherState; p: LauncherProduct } = $props();
  let ov = $derived(st.ov!);
  let ui = $derived(st.cardUi[p.product] ?? {});
  let isOpen = $derived(L.isOpen(st.openApps, p.product));
  let label = $derived(L.appState(p, isOpen)[0]);
  let cls = $derived(L.appState(p, isOpen)[1]);
  let tile = $derived(L.tile(p.product, p.name));
  let avail = $derived(ov.available[p.product]);
  let open = $derived(L.openApp(ov, p, st.inTray, !!ui.busy, isOpen));
  let c = $derived(L.card(ov, p, open.show));
  let running = $derived(p.state === "running");
  let busy = $derived(!!ui.busy || ["starting", "updating", "rollingBack"].includes(p.state));
  let what = $derived(st.machine?.products?.find((x) => x.product === p.product)?.what ?? (p.product === "vesper-launcher" ? "Installs, updates and watches Vesper on this PC" : ""));
  let lu = $derived(p.lastUpdate);
  let undone = $derived(!!lu && lu.result !== "installed" && !ui.dismissed);
  // (An update waiting for the app to close is the one available: "Waiting to update" says it.)
  let fresh = $derived(!!avail && !busy && !c.crashed && !p.waiting);
  let state = $derived(fresh ? label + " · update available" : (ui.busy ?? label));
  let local = $derived(L.localUpdates(ov));
  const set = (v: { asking?: boolean; dismissed?: boolean }) => (st.cardUi[p.product] = { ...st.cardUi[p.product], ...v });
  const run = (fn: () => Promise<unknown>) => void st.act(fn);
</script>

<section class="card prod" class:crashed={c.crashed} aria-label={p.name} data-product={p.product}>
  <div class="top">
    <span class="tile" style="background:{tile[1]}" aria-hidden="true">{tile[0]}</span>
    <div class="col grow" style="gap:2px">
      <span class="row" style="gap:8px"><span class="nm">{p.name}</span><span class="ver">{p.version ? "v" + p.version : ""}</span></span><span class="what">{what}</span>
    </div>
    <span class="state {fresh ? 'c-upd' : 'c-' + (ui.busy ? 'work' : cls)}"><span class="dot {ui.busy ? 'work' : cls}" aria-hidden="true"></span>{state}</span>
  </div>
  {#if busy}<div class="pbar" role="progressbar" aria-label={state}><div></div></div>{/if}
  {#if c.crashed}
    <div role="alert" class="panel bad">
      <span class="t">{p.name} stopped by itself</span><span class="b"
        >{p.restarts
          ? `It closed without warning and again each time it was restarted (${p.restarts} time${p.restarts === 1 ? "" : "s"}), so the Launcher stopped trying.`
          : "It closed without warning."} Your slides and songs are safe on the server.</span
      >
      <div class="row">
        <button type="button" class="btn pri sm" data-act="start" onclick={() => run(() => st.startStop(p.product, "start"))}>Start it again</button><button
          type="button"
          class="btn sm"
          data-act="logs"
          onclick={() => void st.showLogs(p.product)}>See what happened</button
        >
      </div>
    </div>
  {/if}
  {#if ui.asking && avail && local}
    <div class="panel ask">
      <span class="t">Update {p.name} to {avail}?</span><span class="b"
        >{running ? p.name + " will close for about a minute and open again by itself. " : ""}Don't update during a service. If anything goes wrong, the Launcher puts version {p.version ?? ""} back.</span
      >
      <div class="row">
        <button type="button" class="btn pri sm" data-act="update-now" onclick={() => run(() => st.updateOrRollback(p.product, "update-now"))}>Update now</button><button
          type="button"
          class="btn sm"
          data-act="update-no"
          onclick={() => set({ asking: false })}>Not now</button
        >
      </div>
    </div>
  {/if}
  {#if undone && lu}
    <div role="alert" class="panel warn">
      <span class="t">{lu.result === "rolledBack" ? "The update didn't work, so nothing changed" : "The update didn't work"}</span><span class="b">{lu.message}</span>
      <div class="row">
        {#if avail && local}<button type="button" class="btn sm" data-act="update-now" onclick={() => run(() => st.updateOrRollback(p.product, "update-now"))}>Try again</button>{/if}
        {#if c.logs}<button type="button" class="btn sm" data-act="logs" onclick={() => void st.showLogs(p.product)}>See what happened</button>{/if}
        <button type="button" class="btn sm" data-act="dismiss" onclick={() => set({ dismissed: true })}>OK</button>
      </div>
    </div>
  {/if}
  <div class="acts">
    {#if open.show && open.disabled}<span class="note" id="open-why-{p.product}" data-testid="open-why">{open.disabled}</span
      >{:else if open.problem}<span class="note c-bad" role="alert" data-testid="open-problem">{open.problem}</span
      >{:else}<span class="note">{c.note}</span>{/if}
    {#if open.show}<button
        type="button"
        class="btn pri sm"
        data-act="open-app"
        disabled={!!open.disabled}
        title={open.disabled || (open.label === "Open" ? `Bring ${p.name}'s window to the front` : `Launch ${p.name}`)}
        aria-describedby={open.disabled ? `open-why-${p.product}` : undefined}
        onclick={() => st.openApp(p.product)}>{open.label}</button
      >{/if}
    {#if c.start}<button type="button" class="btn pri sm" data-act="start" disabled={busy} onclick={() => run(() => st.startStop(p.product, "start"))}>Start</button>{/if}
    {#if c.stop}<button type="button" class="btn sm" data-act="stop" disabled={busy} onclick={() => run(() => st.startStop(p.product, "stop"))}>Stop</button>{/if}
    {#if avail && local && !ui.asking && !c.crashed && !p.waiting?.closing}<button type="button" class="btn sm" data-act="update-ask" disabled={busy} onclick={() => set({ asking: true })}>Update to {avail}</button>{/if}
    {#if lu?.result === "installed" && p.previous && !busy && local}<button type="button" class="btn sm" data-act="rollback" onclick={() => run(() => st.updateOrRollback(p.product, "rollback"))}
        >Go back to {p.previous}</button
      >{/if}
    {#if c.logs}<button type="button" class="btn sm" data-act="logs" onclick={() => void st.showLogs(p.product)}>Logs</button>{/if}
  </div>
</section>
