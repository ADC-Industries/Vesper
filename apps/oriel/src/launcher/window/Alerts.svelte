<script lang="ts">
  // What waits for someone on this PC, on top of home: setting it up, the run under way, the
  // site's server out of reach, waiting for approval, not in a site.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let j = $derived(ov.setup.join);
  let site = $derived(L.siteName(ov));
  let role = $derived(st.machine?.role);
  let run = $derived(ov.run);
  let runShown = $derived(!!run && ["failed", "cancelled"].includes(run.state));
  let runTitle = $derived(run?.state === "applying" ? "Setting up this PC…" : run?.state === "cancelled" ? "Setting up this PC was stopped" : "Setting up this PC didn't finish");
  let runFailed = $derived((run?.products ?? []).find((p) => p.phase === "failed") ?? (run?.steps ?? []).find((s) => s.state === "failed"));
  let link = $derived(L.linkLine(ov));
  // The link still down after a while: said here with why (normal for some seconds at a start).
  let slow = $state(false);
  let linkDown = $derived(link?.kind === "waiting" && !ov.channel.problem);
  $effect(() => {
    slow = false;
    if (!linkDown) return;
    const t = setTimeout(() => (slow = true), L.LINK_SLOW_MS);
    return () => clearTimeout(t);
  });
  let moved = $derived(!L.isServerRole(role));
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
    <span class="t" style="font-size:14px">{L.unanswered(ov) ?? `Can't reach ${site}'s server`}</span>
    <span class="b" style="font-size:13px">Updates and reports wait until the server answers. This PC keeps looking for it by itself, so you don't need to restart anything.</span>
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
{#if link?.kind === "again"}
  <section class="alert bad" role="alert" data-testid="pair-again">
    <span class="t">Pair this PC again</span><span class="b">{link.text}</span>
    <div class="row"><button type="button" class="btn sm" onclick={() => run_(() => st.openTab("pc"))}>Open This PC</button></div>
  </section>
{/if}
{#if linkDown && slow}
  <section class="alert warn" role="alert" data-testid="link-slow">
    <span class="t" style="font-size:14px">Still connecting to {site}</span>
    <span class="b" style="font-size:13px">Oriel, Transept and Cantor | Live reach the server through this connection. The Launcher keeps trying by itself.</span>
    {#if ov.link?.error}<span class="details">{ov.link.error}</span>{/if}
    <div class="row"><button type="button" class="btn sm" data-act="tab" data-v="diag" onclick={() => run_(() => st.openTab("diag"))}>Check this PC</button></div>
  </section>
{/if}
