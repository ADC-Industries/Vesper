<script lang="ts">
  // Done: what runs on this PC and how to open it; after a new site, the code for the next PC
  // (and, asked for, a site join code for a next PC that is another server).
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import InstallNow from "../InstallNow.svelte";
  import Tick from "../Tick.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let role = $derived(st.roleNow());
  let t = $derived(st.ticks().ticked);
  let linux = $derived(L.osName(st.machine?.platform) === "Linux");
  let site = $derived(L.siteName(st.ov) || st.joinTarget()?.name || wz.siteName || st.machine?.site?.name || "");
  let newSite = $derived(!wz.manage && L.isServerRole(role) && st.siteMode() === "new");
  let title = $derived(
    wz.manage
      ? "The changes are made"
      : L.isServerRole(role) && st.siteMode() === "restore"
        ? (wz.backupInfo?.serverName || site || "Your server") + " is back"
      : L.isServerRole(role) && st.siteMode() === "new"
        ? (site || "Your site") + " is ready"
        : wz.joinedBy === "tv"
          ? "This box is ready to go behind the TV"
          : site
            ? "This PC has joined " + site
            : "This PC is set up",
  );
  // The apps the server goes without for now: each with "Install now".
  let missing = $derived(st.ov?.run?.missing ?? []);
  let later = $derived(new Set(missing.map((m) => m.key)));
  let admin = $derived(L.isServerRole(role) ? st.machine?.adminUrl : undefined);
  type Row = [string, string, [string, () => void] | null, string];
  let rows = $derived.by<Row[]>(() => {
    const out: Row[] = Object.entries(t)
      .filter(([k, on]) => on && !later.has(k))
      .map(([k]) => {
        const p = st.machine?.products?.find((x) => x.key === k);
        return [p?.name ?? k, L.howToOpen(k, { linux, role, site, library: st.library() }), k === "oriel" ? ["Open Oriel", () => void st.act(() => st.openOriel())] : null, "ok"];
      });
    // No Site Manager app here (a server without a desktop, or not yet): its pages in a browser.
    if (admin && (!t["site-manager"] || later.has("site-manager")))
      out.push(["Vesper Site Manager in a web browser", `Open ${admin} on any computer in the site to look after its PCs, backups and updates.`, null, "info"]);
    if (role === "display")
      out.push([
        "No keyboard or mouse needed from here",
        wz.joinedBy === "tv"
          ? "Unplug them, put the box behind the TV and switch it on. The TV shows a join code; someone approves it in Vesper Site Manager if the codes match."
          : "Unplug them and put the box behind the TV. If it ever loses the site, the TV shows a join code to approve in Vesper Site Manager.",
        null,
        "info",
      ]);
    out.push([
      "Vesper Launcher",
      "The small icon next to the clock. Green means all is well. Click it to update, add or remove products, or see problems.",
      ["Open the Launcher", () => void st.act(() => st.finish(false))],
      "ok",
    ]);
    return out;
  });
  // The code for the next PC: asked for once the setup is done, again once it ran out.
  $effect(() => {
    if (!newSite) return;
    const n = st.nextPc;
    if ((!n || (n.until && n.until <= st.now)) && !n?.loading) void st.loadNextPc();
  });
  let next = $derived(st.nextPc);
  let mins = $derived(next?.until ? Math.max(1, Math.ceil((next.until - st.now) / 60000)) : 0);
  let code = $derived(next?.code ? L.spaced(next.code) : "");
  let ns = $derived(st.nextServer);
  let nsLeft = $derived(ns.until ? Math.ceil((ns.until - st.now) / 60000) : 0);
  let nsCode = $derived(ns.code && nsLeft > 0 ? L.spaced(ns.code) : "");
</script>

<div class="row" style="gap:12px;flex-wrap:nowrap">
  <span class="big-ok" aria-hidden="true"><Tick /></span>
  <div class="col" style="gap:2px">
    <h1 class="h">{title}</h1>
    <p class="p">{wz.manage ? "" : L.doneLine(st.answers().conn) + " "}Here is what runs on it and how to open it.</p>
  </div>
</div>
{#if !wz.manage && L.isServerRole(role) && st.siteMode() === "restore"}
  <div class="card col" style="padding:10px 12px;gap:3px">
    <span style="font-weight:700">{wz.backupFrom === "cloud" ? "Your media is on its way" : "Next: bring back your media"}</span>
    <span class="hint" style="line-height:1.45"
      >{#if wz.backupFrom === "cloud"}Pictures, videos and sounds are being copied back from your storage. Open the playlist you need in Oriel: its items come first, and each shows how far it is. Then check
        your screens: this PC's displays may have other names.{:else}Pictures, videos and sounds weren't in the backup. Copy them back from your media backup, then check your screens in Oriel: this PC's displays may have other names.{/if}</span
    >
  </div>
{/if}
{#if newSite}
  <div class="card col nextpc" style="gap:10px;padding:12px">
    <div class="row" style="gap:14px;flex-wrap:nowrap">
      <span class="col grow" style="gap:2px"
        ><span style="font-weight:700">Setting up another computer?</span>
        <span style="font-size:12.5px;color:var(--label);line-height:1.45"
          >{next?.error
            ? "No code yet: " + next.error + " Get one in Vesper Site Manager."
            : `Install the Launcher on it, choose its job, and type this code when it asks. ${mins ? `The code works for ${mins} more minute${mins === 1 ? "" : "s"}` : "The code works for 10 minutes"}; get a new one any time in Vesper Site Manager.`}</span
        ></span
      >
      {#if code}<span class="midcode" aria-label="Pairing code {L.digitsLabel(code)}">{code}</span>
      {:else if next?.error}<button type="button" class="btn sm" data-act="next-pc" onclick={() => void st.loadNextPc()}>Try again</button>
      {:else}<span class="spin sm" aria-hidden="true"></span>{/if}
    </div>
    <button type="button" class="link" data-act="next-server" aria-expanded={!!ns.open} aria-controls="next-server" onclick={() => st.toggleNextServer()}
      >{ns.open ? "Hide the server's code" : "Is the next PC another server? Get a site join code for it"}</button
    >
    {#if ns.open}
      <div class="row" id="next-server" style="gap:14px;flex-wrap:nowrap;border-top:1px solid var(--info-line);padding-top:10px">
        <span class="col grow" style="gap:2px"
          ><span style="font-weight:700">Site join code for another server</span>
          <span style="font-size:12.5px;color:var(--label);line-height:1.45">
            {#if ns.error}No code: {String(ns.error).replace(/\.$/, "")}. Make one in Vesper Site Manager instead: <strong style="color:var(--text)">New code</strong>, at the top right.
            {:else if ns.loading}Asking the server on this PC…
            {:else if nsCode}On the new server, choose “Join an existing site” and type this code. It works once, for {nsLeft} more minute{nsLeft === 1 ? "" : "s"}; making another takes this one
              back.
            {:else}That code ran out. Make a new one when the next server is ready.{/if}
          </span></span
        >
        {#if nsCode}<span class="midcode" aria-label="Site join code {L.digitsLabel(nsCode)}">{nsCode}</span>
        {:else if ns.loading}<span class="spin sm" aria-hidden="true"></span>
        {:else}<button type="button" class="btn sm" data-act="next-server-new" onclick={() => void st.loadNextServer()}>{ns.error ? "Try again" : "New code"}</button>{/if}
      </div>
    {/if}
  </div>
{/if}
<div class="col">
  {#each rows as [n, how, btn, dot] (n)}
    <div class="card row" style="gap:12px;padding:10px 12px;flex-wrap:nowrap">
      <span class="dot {dot}" aria-hidden="true"></span><span class="col grow" style="gap:2px"
        ><span style="font-weight:700">{n}</span><span style="font-size:12px;color:var(--label);line-height:1.4">{how}</span></span
      >
      {#if btn}<button type="button" class="btn sm" onclick={btn[1]}>{btn[0]}</button>{/if}
    </div>
  {/each}
  {#each missing as m (m.product)}<InstallNow {st} {m} />{/each}
</div>
