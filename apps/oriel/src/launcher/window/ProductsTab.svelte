<script lang="ts">
  // Products: setting up this PC, the run under way, the site's server out of reach, waiting
  // for approval, not in a site; "Update everything"; where updates come from (and "Up to date
  // as of …"); the apps the server here goes without ("Install now"); each product's card; Add or remove products and More apps….
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import InstallNow from "../InstallNow.svelte";
  import ProductCard from "./ProductCard.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let j = $derived(ov.setup.join);
  let site = $derived(L.siteName(ov));
  let role = $derived(st.machine?.role);
  let run = $derived(ov.run);
  let runShown = $derived(!!run && ["applying", "failed", "cancelled"].includes(run.state));
  let runTitle = $derived(run?.state === "applying" ? "Setting up this PC…" : run?.state === "cancelled" ? "Setting up this PC was stopped" : "Setting up this PC didn't finish");
  let runFailed = $derived((run?.products ?? []).find((p) => p.phase === "failed") ?? (run?.steps ?? []).find((s) => s.state === "failed"));
  let moved = $derived(!L.isServerRole(role));
  let upd = $derived(Object.keys(ov.available ?? {}).length);
  let local = $derived(L.localUpdates(ov));
  let source = $derived(L.updateSource(ov, st.now));
  let serverInstalled = $derived(!!st.machine?.products.find((x) => x.key === "server")?.installed);
  const run_ = (fn: () => Promise<unknown> | unknown) => void st.act(fn);
</script>

{#if !role || (ov.setup.firstRun && st.machine?.roleChosen)}
  <section class="alert info">
    <span class="t">Set up this PC</span><span class="b">Choose what this PC is for. The Launcher installs what it needs and joins it to your church's site.</span>
    <div class="row"><button type="button" class="btn pri sm" data-act="setup" onclick={() => st.openSetup()}>Set up this PC</button></div>
  </section>
{/if}
{#if runShown && run}
  <section class="card col" style="padding:12px;gap:8px;{run.state === 'failed' ? 'border-color:var(--bad-line)' : ''}" aria-label={runTitle}>
    <span style="font-weight:800;font-size:14px">{runTitle}</span>
    {#each run.products ?? [] as p (p.key + p.action)}
      {@const g = L.progress(p)}
      <div class="col" style="gap:4px">
        <div class="row"><span class="grow">{p.name}</span><span class={g.failed ? "c-bad" : g.bar === "ok" ? "c-ok" : "c-off"} style="font-size:12px">{g.text}</span></div>
        <div class="bar" role="progressbar" aria-label={p.name} aria-valuemin="0" aria-valuemax="100" aria-valuenow={g.pct}><div class={g.bar} style="width:{g.pct}%"></div></div>
      </div>
    {/each}
    {#if runFailed?.message}<span class="c-bad" style="font-size:12.5px">{runFailed.message}</span>{/if}
    {#if run.state === "failed"}<span class="hint">It tries again by itself every minute.</span>{/if}
    <div class="row">
      {#if run.state === "applying"}<button type="button" class="btn sm" data-act="run-cancel" onclick={() => run_(() => st.cancelRun())}>Cancel</button>
      {:else}<button type="button" class="btn pri sm" data-act="run-retry" onclick={() => run_(() => st.retryRun())}>Carry on</button>{/if}
      <button
        type="button"
        class="btn sm"
        data-act="setup-install"
        onclick={() => {
          st.openSetup("install", !!st.machine?.role && !ov.setup.firstRun);
          st.wz!.putAt = 1;
          st.wz!.prevAt = "-";
        }}>Open the setup</button
      >
    </div>
  </section>
{/if}
{#if run?.state === "done"}
  {#each run.notes ?? [] as n (n)}<p class="p" data-testid="run-note">{n}</p>{/each}
{/if}
{#if j.state === "joined" && ov.channel.problem}
  <section role="alert" class="alert bad">
    <span class="t" style="font-size:14px">Can't reach {site}'s server</span>
    <span class="b" style="font-size:13px">Updates and reports wait until the server answers. The Launcher keeps trying by itself, so you don't need to restart anything.</span>
    <ul style="margin:0;padding-left:18px;color:var(--text-3);line-height:1.6;font-size:12.5px">
      <li>Is the server PC switched on? It's {j.server}.</li>
      <li>Is this PC's network cable in, or its Wi-Fi connected?</li>
      {#if moved}<li>Did the server get replaced or renamed? Leave the site, then join the new server: this PC asks to join again and someone approves it in Vesper Site Manager.</li>{/if}
    </ul>
    <span class="details">{ov.channel.problem}</span>
    <div class="row">
      <button type="button" class="btn pri sm" data-act="refresh" onclick={() => run_(() => st.say("Asked the server again."))}>Try again now</button><button
        type="button"
        class="btn sm"
        data-act="tab"
        data-v="diag"
        onclick={() => run_(() => st.openTab("diag"))}>Check this PC</button
      >
      {#if moved}<span class="grow"></span><button type="button" class="btn sm" data-act="leave-ask" onclick={() => (st.dialog = { kind: "leave" })}>Leave the site…</button>{/if}
    </div>
  </section>
{:else if j.state === "waiting"}
  <section class="alert warn sticky" aria-label="Waiting for approval">
    <span class="t">Waiting for approval</span><span class="b"
      >Ask someone to open Vesper Site Manager › Devices on {j.serverName || j.server} and approve {ov.setup.machineName}{#if j.checkCode}{" "}if they see this request's check code there: <strong class="mono" style="color:var(--text);letter-spacing:.08em">{L.spaced(j.checkCode)}</strong>{/if}.</span
    >
    <div class="row"><button type="button" class="btn sm" data-act="join-cancel" onclick={() => run_(() => st.cancelJoin())}>Cancel</button></div>
  </section>
{:else if j.state === "notJoined" && role && !L.isServerRole(role)}
  <section role={j.problem ? "alert" : "region"} aria-label="Not in a site" class="alert warn">
    <span class="t" style="font-size:14px">This PC isn't in a site</span><span class="b"
      >{j.problem ?? "Vesper is installed, but it gets no updates from your church's server until this PC joins."}</span
    >
    <div class="row">
      <button type="button" class="btn pri sm" data-act="setup-join" onclick={() => st.openSetup("join")}>Ask to join</button><button
        type="button"
        class="btn sm"
        data-act="setup-join-code"
        onclick={() => {
          st.openSetup("join");
          st.wz!.way = "code";
        }}>I have a pairing code</button
      >
    </div>
  </section>
{/if}
{#if upd > 1 && local}
  <div class="alert info row" style="flex-direction:row;align-items:center;padding:8px 12px">
    <span class="grow">{upd} updates are ready.</span><button type="button" class="btn pri sm" data-act="update-all" onclick={() => run_(() => st.updateAll())}>Update everything</button>
  </div>
{/if}
{#if source}
  <div class="source" role="status" data-testid="update-source">
    {#if source.upToDate}<span class="c-ok" style="font-weight:700">{source.upToDate}</span>{/if}
    <span>{source.from}</span>
    {#if !local}<span data-testid="updates-managed" style="font-weight:600">{L.MANAGED_WORDS}</span>{/if}
  </div>
{:else if !local}
  <div class="source" role="status" data-testid="updates-managed">{L.MANAGED_WORDS}</div>
{/if}
{#each run?.missing ?? [] as m (m.product)}
  <InstallNow {st} {m} />
{/each}
{#each ov.status.products as p (p.product)}
  <ProductCard {st} {p} />
{:else}
  {#if !run?.missing?.length}<div class="empty">Nothing is installed by the Launcher on this PC yet.</div>{/if}
{/each}
<div class="manage">
  <button type="button" class="link" data-act="manage-open" aria-expanded={st.manageOpen} style="font-weight:600" onclick={() => run_(() => st.toggleManage())}
    >{st.manageOpen ? "Hide" : "Add or remove products on this PC"}</button
  >
  {#if st.manageOpen}
    <span style="font-size:12px;color:var(--label)"
      >{st.machine?.role ? "Add or remove products one by one. You see what is kept, installed and removed before anything happens." : "Set up this PC first."}</span
    >
    {#each st.machine?.products ?? [] as p (p.key)}
      {@const off = !p.available || (p.key === "codex" && !serverInstalled)}
      <div class="mrow" class:off={!p.available}>
        <span class="col grow"><span style="font-weight:600">{p.name}</span><span style="color:var(--label);font-size:11.5px">{p.what}</span></span>
        <span style="font-size:11.5px;color:var(--meta)">{!p.available ? (p.note ?? "") : p.default ? "Usual for this PC" : p.installed ? "Added" : ""}</span>
        {#if p.key === "codex"}<span style="font-size:11.5px;color:var(--text-2)">{p.installed ? "Kept on this PC" : "Not on this PC"}</span>
        {:else}<button type="button" class="btn sm" data-act="manage" data-key={p.key} data-on={p.installed ? "false" : "true"} disabled={off || !st.machine?.role} onclick={() => st.manage(p.key, !p.installed)}
            >{p.installed ? "Remove" : "Install"}</button
          >{/if}
      </div>
    {/each}
    <div class="row"><span class="grow"></span><button type="button" class="link" data-act="add-open" onclick={() => run_(() => st.toggleAdd())}>More apps…</button></div>
    {#if st.add.open}
      {#if st.add.list === null}
        {#if st.add.error}<span class="c-bad">{st.add.error}</span>{:else}<span class="hint">Looking for apps…</span>{/if}
      {:else if !st.add.list.length}
        <span class="hint">Nothing more to add: this PC has every app it can run.</span>
      {:else}
        {#if st.add.error}<span class="c-bad">{st.add.error}</span>{/if}
        {#each st.add.list as c (c.product)}
          {@const v = L.addVersion(c, ov.releaseChannel?.channel)}
          {#if !v}
            <div class="mrow" data-product={c.product}>
              <span class="col grow"
                ><span style="font-weight:600">{c.name}</span><span style="color:var(--label);font-size:11.5px"
                  >Only a beta ({c.beta ?? ""}) so far: choose Beta under Release channel in This PC › Settings to install it.</span
                ></span
              >
            </div>
          {:else}
            <div class="mrow" data-product={c.product} data-version={v.version}>
              <span class="col grow"><span style="font-weight:600">{c.name}</span><span style="color:var(--label);font-size:11.5px">Version {v.version}{v.beta ? " (beta)" : ""}</span></span>
              <button type="button" class="btn sm" data-act="add-install" disabled={!!st.add.busy} onclick={() => run_(() => st.addInstall(c.product, v.version))}
                >{st.add.busy === c.product ? "Installing…" : "Install"}</button
              >
            </div>
          {/if}
        {/each}
      {/if}
    {/if}
  {/if}
</div>
