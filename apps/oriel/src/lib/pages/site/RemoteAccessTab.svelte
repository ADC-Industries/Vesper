<script lang="ts">
  // Site ▸ Remote access (README "Remote access"; docs/REMOTE-ACCESS-PLAN.md), on the site's
  // server only: the status (each service's reach from outside in plain words, public IP, the
  // CGNAT warning, the port, the machines linked), the public addresses machines are given (DDNS
  // names and the tunnel's marked), the router (ask it to forward the port, or forwarded by
  // hand), hole punching and its STUN servers, DDNS, the Cloudflare tunnel and site media. The
  // Site Manager owns all of it but the public addresses and the router's address (Vesper's).
  // Every PC reads it; admins change it, with one Apply (at once; a change of the public
  // addresses or the router's address restarts the link). Tokens are write-only: "set". The
  // door's forwarded addresses are an ordered list (machines try them in order, `*:port`: the
  // site's own public address as STUN learns it).
  import type { TokenDraft } from "./remoteAccess";
  import { Button, Chip, ICON_SIZE, ICON_STROKE, Segmented, Select, StatusDot, Switch } from "@vesper/ui";
  import ArrowDown from "lucide-svelte/icons/arrow-down";
  import ArrowUp from "lucide-svelte/icons/arrow-up";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { onDestroy } from "svelte";
  import { useSite } from "../../site/host";
  import {
    DDNS_PROVIDERS,
    LINK_HTTP_PORT,
    MAX_FORWARDED,
    MAX_URLS,
    QUIC_PORT,
    reachLine,
    restarts,
    offSite,
    siteMediaLine,
    TUNNEL_MODES,
    bodyOf,
    cgnatWarning,
    changed,
    ddnsLine,
    draftOf,
    lines,
    machineLine,
    moveItem,
    outsideCount,
    portLine,
    problems,
    shownAddresses,
    suggestedAddresses,
    tokenState,
    tunnelLine,
    viaWord,
    type RemoteDraft,
  } from "./remoteAccess";

  const { page: sitePage } = useSite();

  let ra = $derived(sitePage.remoteAccess);
  let you = $derived(sitePage.status?.you);
  let canEdit = $derived(you?.role === "admin");
  let canUnlock = $derived(!!you && !canEdit && (you.access === "operatorPcs" || you.access === "users"));

  // The draft of the server's settings, made again when their revision changes (applied here,
  // or by another admin).
  let draft = $state<RemoteDraft | null>(null);
  let draftRev = $state<string | null | undefined>(undefined);
  $effect(() => {
    const s = ra?.settings;
    if (!s) return;
    const rev = s.revision ?? null;
    if (rev !== draftRev || !draft) {
      draft = draftOf(s, ra?.stunDefault ?? []);
      draftRev = rev;
    }
  });

  // The status changes without a `siteChanged` (STUN, the router, machines linking): read
  // again every 5 s while the page is open (the link runs with remote access off too).
  const poll = setInterval(() => {
    if (sitePage.remoteAccess) void sitePage.loadRemoteAccess();
  }, 5000);
  onDestroy(() => clearInterval(poll));
  // "Updated … ago" counts from now: a fresh status, and every 30 s.
  let now = $state(Date.now());
  const tick = setInterval(() => (now = Date.now()), 30_000);
  onDestroy(() => clearInterval(tick));
  $effect(() => {
    if (sitePage.remoteAccess) now = Date.now();
  });

  let st = $derived(ra?.status ?? null);
  let stunDefault = $derived(ra?.stunDefault ?? []);
  let media = $derived(st ? siteMediaLine(st.siteMedia) : null);
  // Each service's reach from outside, in plain words.
  let reaches = $derived(
    st
      ? [
          { name: "Machines and apps", line: reachLine(st.services.machineLink) },
          { name: "Voice", line: reachLine(st.services.voice) },
          { name: "Site media", line: reachLine(st.services.siteMedia) },
        ]
      : [],
  );
  let probs = $derived(draft && ra ? problems(draft, ra.settings) : {});
  let dirty = $derived(!!draft && !!ra && changed(draft, ra.settings, stunDefault));
  let restarting = $derived(!!draft && !!ra && restarts(draft, ra.settings));
  let hosts = $derived(draft ? lines(draft.ddnsHosts) : []);
  let shown = $derived(draft ? shownAddresses(draft.publicUrls, st, draft.ddnsProvider === "off" ? [] : hosts) : []);
  let suggestions = $derived(draft && draft.ddnsProvider !== "off" ? suggestedAddresses(draft.publicUrls, hosts) : []);
  let maxUrls = $derived(MAX_URLS - (draft && draft.tunnelMode !== "off" ? 1 : 0));
  let cgnat = $derived(cgnatWarning(st));
  let applying = $state(false);

  async function apply() {
    if (!draft || Object.keys(probs).length || !dirty) return;
    applying = true;
    try {
      await sitePage.saveRemoteAccess(bodyOf(draft, stunDefault));
    } finally {
      applying = false;
    }
  }
  function revert() {
    if (ra) draft = draftOf(ra.settings, stunDefault);
  }
  function addUrl(u = "") {
    if (draft && draft.publicUrls.length < maxUrls) draft.publicUrls.push(u);
  }
  function removeUrl(i: number) {
    draft?.publicUrls.splice(i, 1);
  }
</script>

{#snippet tokenField(id: string, label: string, t: TokenDraft, set: boolean, error: string | undefined)}
  <div class="f">
    <label for={id}>{label}</label>
    <div class="st-two">
      <div class="st-row">
        <input
          {id}
          type="password"
          autocomplete="off"
          class="wide"
          value={t.input}
          readonly={!canEdit}
          placeholder={set ? "set (type to replace)" : "not set"}
          oninput={(e) => (t.input = e.currentTarget.value)}
        />
        {#if canEdit && t.input}<Button size="sm" onclick={() => (t.input = "")}>Keep the one {set ? "set" : "as is"}</Button>{/if}
      </div>
      <span class="st-meta" data-testid="{id}-state">Token: {tokenState(t, set)} · never shown again once applied</span>
      {#if error}<span class="err">{error}</span>{/if}
    </div>
  </div>
{/snippet}

<div class="st-head">
  <h1>Remote access</h1>
  <span class="sub">Machines and apps reaching this site from outside its network</span>
</div>

{#if sitePage.problems.remoteAccess && !sitePage.linkRestart}
  <p class="st-problem">{sitePage.problems.remoteAccess}</p>
{:else if !ra || !draft || !st}
  <p class="st-empty">Reading…</p>
{:else}
  {#if !canEdit}
    <div class="st-row readonly" data-testid="remote-readonly">
      <span class="st-note">Only an admin can change remote access.</span>
      {#if canUnlock}<Button size="sm" onclick={() => sitePage.unlockFor()}>{you?.access === "users" ? "Sign in…" : "Unlock admin…"}</Button>{/if}
    </div>
  {/if}

  <section class="st-card" class:restarting={!!sitePage.linkRestart} aria-labelledby="ra-status-h" data-testid="remote-status">
    <h2 id="ra-status-h">Status</h2>
    <!-- The site's link always runs: every PC's apps and the site's machines reach this server through it, on this network too. -->
    <div class="f link-row"><span>Site link</span>
      <span class="st-two" data-testid="remote-link">
        {#if sitePage.linkRestart}<StatusDot status="warn" label="Restarting the site's link…" />{:else if st.running}<StatusDot status="ok" label="Running" />{:else}<StatusDot status="error" label={st.error ? `Not running: ${st.error}` : "Not running"} />{/if}
        {#if sitePage.linkRestart}
          <span class="st-meta" data-testid="remote-restart-note">Every PC, app and machine linked to the site reconnects within seconds. What follows is from before the restart until the link is back.</span>
        {:else}
          <span class="st-meta">The site's PCs (their apps, through the Vesper Launcher) and machines reach this server through it, on this network too.</span>
        {/if}
      </span>
    </div>
    <div class="f"><span>Link port</span><span><span class="st-mono">{st.httpPort ?? LINK_HTTP_PORT}</span> (TCP, the WebSocket link; what a tunnel or a TLS proxy points at) · QUIC on UDP <span class="st-mono">{QUIC_PORT}</span></span></div>
    {#if !offSite(ra.settings)}
      <div class="f"><span>Remote access</span><span class="st-note" data-testid="remote-off">Nothing set: the link is reachable on this site's network only; nothing is offered to the internet.</span></div>
    {:else}
      {#if cgnat}
        <div class="warn-box" role="status" data-testid="remote-cgnat">
          <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span class="st-two">
            <span class="st-strong">{cgnat}</span>
            {#if st.cgnatReason}<span class="st-meta">Why: {st.cgnatReason}</span>{/if}
          </span>
        </div>
      {/if}
      <div class="f"><span>Public IP</span>
        <span>
          {#if st.publicIp || st.publicIpV6}<span class="st-mono">{[st.publicIp, st.publicIpV6].filter(Boolean).join(" · ")}</span>{:else}Not known yet{/if}
          {#if st.stunError}<span class="err"> · {st.stunError}</span>{/if}
        </span>
      </div>
      {@const port = portLine(st, ra.settings)}
      <div class="f"><span>Port</span><StatusDot status={port.status} label={port.text} /></div>
      <div class="f"><span>From outside</span>
        <span class="st-two" data-testid="remote-reach">
          {#each reaches as x (x.name)}
            <span class="reach"><span class="reach-name">{x.name}</span><StatusDot status={x.line.status} label={x.line.text} /></span>
          {/each}
        </span>
      </div>
      <div class="f"><span>Linked</span><span data-testid="remote-outside">{outsideCount(st.machines)} machine{outsideCount(st.machines) === 1 ? "" : "s"} linked from outside · {st.machines.length} linked in all</span></div>
    {/if}
    {#if st.machines.length}
        <div class="st-table-wrap">
          <table class="st">
            <thead><tr><th>Machine</th><th>How</th><th>Address</th></tr></thead>
            <tbody>
              {#each st.machines as m (m.fingerprint)}
                <tr>
                  <td>{m.name}</td>
                  <td>{machineLine(m)}{#if m.quicError}<span class="st-meta"> · QUIC: {m.quicError}</span>{/if}</td>
                  <td class="st-mono">{m.address}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
    {:else}
      <p class="st-note">No PC or machine is linked now.</p>
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-urls-h" data-testid="remote-urls">
    <div class="st-row">
      <h2 id="ra-urls-h">Public addresses</h2>
      <span class="st-meta">{shown.length} of {MAX_URLS}</span>
    </div>
    <span class="st-meta">What machines and apps outside are given to reach the site: <span class="st-mono">idn://name:{QUIC_PORT}</span> or <span class="st-mono">wss://name/idn/link</span>. Use a name rather than an IP address (DDNS keeps one current). Changing them restarts the site's link.</span>
    {#if !shown.length}<p class="st-empty">No public addresses yet.</p>{/if}
    {#each shown as a, i (a.from + a.url + i)}
      <div class="st-row addr">
        {#if a.from === "typed"}
          <input type="text" class="url st-mono" aria-label="Public address {i + 1}" value={a.url} readonly={!canEdit} oninput={(e) => draft && (draft.publicUrls[i] = e.currentTarget.value)} />
          {#if a.ddns}<Chip title="DDNS keeps this name on the site's public address">DDNS</Chip>{/if}
          {#if canEdit}<Button size="sm" onclick={() => removeUrl(i)}>Remove</Button>{/if}
        {:else}
          <span class="url st-mono filled">{a.url}</span>
          <Chip title="Filled in by the Cloudflare tunnel while it runs">From the tunnel</Chip>
        {/if}
      </div>
    {/each}
    {#if probs.publicUrls}<span class="err">{probs.publicUrls}</span>{/if}
    {#if canEdit}
      <div class="st-row">
        <Button size="sm" onclick={() => addUrl()} disabled={draft.publicUrls.length >= maxUrls}>Add address</Button>
        {#each suggestions as s (s)}
          <Button size="sm" onclick={() => addUrl(s)} disabled={draft.publicUrls.length >= maxUrls}>Add {s}</Button>
        {/each}
      </div>
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-router-h" data-testid="remote-router">
    <h2 id="ra-router-h">Router</h2>
    <span class="st-meta">Machines outside reach the site best through its one door, UDP {QUIC_PORT}, forwarded to this server.</span>
    <div class="st-row">
      <Switch label="Ask the router to forward the port" showLabel checked={draft.portmap} disabled={!canEdit} onchange={(v) => draft && (draft.portmap = v)} />
    </div>
    {#if draft.portmap}
      <div class="f sub">
        <label for="ra-gw">Router address</label>
        <div class="st-two">
          <input id="ra-gw" type="text" class="wide st-mono" placeholder="Found by itself" readonly={!canEdit} bind:value={draft.portmapGateway} />
          <span class="st-meta">Optional: the router's IPv4 address, when it isn't this machine's default gateway (PCP, NAT-PMP, UPnP). Changing it restarts the site's link.</span>
          {#if probs.portmapGateway}<span class="err">{probs.portmapGateway}</span>{/if}
          {#if ra.settings.portmap && st.mapped}<span class="ok">The router forwards {st.mapped}{st.mappedVia ? ` (${viaWord(st.mappedVia)})` : ""}{st.mappedUntilMs ? ` until ${new Date(st.mappedUntilMs).toLocaleTimeString()}` : ""}</span>
          {:else if ra.settings.portmap && st.portmapError}<span class="err">The router didn't open it: {st.portmapError}</span>{/if}
        </div>
      </div>
    {/if}
    <div class="st-row">
      <Switch label="I forwarded it myself" showLabel checked={draft.forwarded} disabled={!canEdit} onchange={(v) => draft && ((draft.forwarded = v), v && !draft.quicPublic.length && draft.quicPublic.push(""))} />
    </div>
    {#if draft.forwarded}
      <div class="f sub">
        <label for="ra-fwd-0">Forwarded to</label>
        <div class="st-two" data-testid="remote-forwarded">
          {#each draft.quicPublic as a, i (i)}
            <div class="st-row fwd">
              <span class="fwd-n">{i + 1}</span>
              <input id="ra-fwd-{i}" type="text" class="url st-mono" aria-label="Forwarded address {i + 1}" placeholder="public-name-or-ip:{QUIC_PORT}" readonly={!canEdit} value={a} oninput={(e) => draft && (draft.quicPublic[i] = e.currentTarget.value)} />
              {#if canEdit}
                <Button size="sm" variant="ghost" iconOnly icon={ArrowUp} aria-label="Move {a || `address ${i + 1}`} up" title="Move up" disabled={i === 0} onclick={() => draft && moveItem(draft.quicPublic, i, -1)} />
                <Button size="sm" variant="ghost" iconOnly icon={ArrowDown} aria-label="Move {a || `address ${i + 1}`} down" title="Move down" disabled={i === draft.quicPublic.length - 1} onclick={() => draft && moveItem(draft.quicPublic, i, 1)} />
                <Button size="sm" onclick={() => draft?.quicPublic.splice(i, 1)}>Remove</Button>
              {/if}
            </div>
          {/each}
          {#if canEdit}
            <div class="st-row">
              <Button size="sm" onclick={() => draft?.quicPublic.push("")} disabled={draft.quicPublic.length >= MAX_FORWARDED}>Add forwarded address</Button>
              <span class="st-meta">{draft.quicPublic.length} of {MAX_FORWARDED}</span>
            </div>
          {/if}
          <span class="st-meta">The public addresses and ports the router forwards to UDP {QUIC_PORT} here. Machines try them in this order, 5 seconds each: put the one most of them reach first. <span class="st-mono">*:port</span> is this site's own public address as it is learned (hole punching's STUN), with that port: for a forwarded port on a connection whose address changes.</span>
          {#if probs.quicPublic}<span class="err">{probs.quicPublic}</span>{/if}
        </div>
      </div>
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-stun-h" data-testid="remote-stun">
    <div class="st-row">
      <h2 id="ra-stun-h">Hole punching</h2>
      <span class="st-grow"></span>
      <Switch label="Hole punching" checked={draft.stun} disabled={!canEdit} onchange={(v) => draft && (draft.stun = v)} />
    </div>
    <span class="st-meta">Without a forwarded port, machines and the site meet through a STUN server and connect straight to each other where the routers allow it.</span>
    {#if draft.stun}
      <div class="f">
        <label for="ra-stun">STUN servers</label>
        <div class="st-two">
          <textarea id="ra-stun" rows="2" class="st-mono" placeholder="The default servers (leave empty)" readonly={!canEdit} bind:value={draft.stunServers}></textarea>
          <span class="st-meta">host:port, one per line.{#if stunDefault.length} Empty: {stunDefault.join(", ")}.{/if}</span>
          {#if probs.stunServers}<span class="err">{probs.stunServers}</span>{/if}
        </div>
      </div>
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-ddns-h" data-testid="remote-ddns">
    <div class="st-row">
      <h2 id="ra-ddns-h">Dynamic DNS</h2>
      <span class="st-grow"></span>
      <Select label="DDNS provider" options={DDNS_PROVIDERS} value={draft.ddnsProvider} disabled={!canEdit} onchange={(v) => draft && (draft.ddnsProvider = v)} />
    </div>
    <span class="st-meta">Keeps names on the site's public address as it changes, so the public addresses above keep working.</span>
    {#if draft.ddnsProvider !== "off"}
      <div class="f">
        <label for="ra-hosts">Names</label>
        <div class="st-two">
          <textarea id="ra-hosts" rows="2" class="st-mono" placeholder={draft.ddnsProvider === "duckdns" ? "your-church.duckdns.org" : "church.example.org"} readonly={!canEdit} bind:value={draft.ddnsHosts}></textarea>
          <span class="st-meta">One per line.</span>
          {#if probs.ddnsHosts}<span class="err">{probs.ddnsHosts}</span>{/if}
        </div>
      </div>
      {#if draft.ddnsProvider === "dyndns2"}
        <div class="f">
          <label for="ra-server">Server</label>
          <div class="st-two">
            <input id="ra-server" type="text" class="wide st-mono" placeholder="members.dyndns.org" readonly={!canEdit} bind:value={draft.ddnsServer} />
            {#if probs.ddnsServer}<span class="err">{probs.ddnsServer}</span>{/if}
          </div>
        </div>
        <div class="f">
          <label for="ra-user">User</label>
          <div class="st-two">
            <input id="ra-user" type="text" class="wide" autocomplete="off" readonly={!canEdit} bind:value={draft.ddnsUser} />
            {#if probs.ddnsUser}<span class="err">{probs.ddnsUser}</span>{/if}
          </div>
        </div>
      {/if}
      {@render tokenField("ra-ddns-token", draft.ddnsProvider === "dyndns2" ? "Password" : "Token", draft.ddnsToken, ra.settings.ddns.tokenSet, probs.ddnsToken)}
      <div class="f mid">
        <span>IPv6</span>
        <Switch label="Keep the names' IPv6 address too" showLabel checked={draft.ddnsIpv6} disabled={!canEdit} onchange={(v) => draft && (draft.ddnsIpv6 = v)} />
      </div>
      <div class="f">
        <label for="ra-every">Check every</label>
        <div class="st-two">
          <span class="st-row"><input id="ra-every" type="number" class="num" min="1" max="1440" readonly={!canEdit} bind:value={draft.ddnsMinutes} /> minutes</span>
          {#if probs.ddnsMinutes}<span class="err">{probs.ddnsMinutes}</span>{/if}
        </div>
      </div>
      {#if ra.settings.ddns.provider !== "off"}
        {@const line = ddnsLine(st.ddns, now)}
        <div class="f">
          <span>Last update</span>
          <span class="st-two" data-testid="remote-ddns-state">
            {#if line}<span>{line}</span>{/if}
            {#if st.ddns?.error}<span class="err">{st.ddns.error}</span>{/if}
            {#if !st.ddns}<span class="st-meta">Not running</span>{/if}
          </span>
        </div>
      {/if}
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-tunnel-h" data-testid="remote-tunnel">
    <div class="st-row">
      <h2 id="ra-tunnel-h">Cloudflare tunnel</h2>
      <span class="st-grow"></span>
      {#if canEdit}
        <Segmented label="Cloudflare tunnel" size="sm" options={TUNNEL_MODES} value={draft.tunnelMode} onchange={(v) => draft && (draft.tunnelMode = v)} />
      {:else}
        <span>{TUNNEL_MODES.find((m) => m.value === draft?.tunnelMode)?.label}</span>
      {/if}
    </div>
    <span class="st-meta">For a site nothing from outside reaches (a shared internet address): the tunnel carries the link through Cloudflare to port {st.httpPort ?? LINK_HTTP_PORT} here. It runs cloudflared, which the Vesper Launcher on this server installs and keeps updated.</span>
    {#if draft.tunnelMode === "quick"}
      <p class="st-note">A throwaway trycloudflare.com name, for trying it: it changes every time the tunnel starts, so machines outside lose it. Use a token tunnel for real use.</p>
    {:else if draft.tunnelMode === "token"}
      <div class="f">
        <label for="ra-thost">Public name</label>
        <div class="st-two">
          <input id="ra-thost" type="text" class="wide st-mono" placeholder="live.church.example.org" readonly={!canEdit} bind:value={draft.tunnelHost} />
          <span class="st-meta">As set for the tunnel in Cloudflare's dashboard, pointed at http://localhost:{st.httpPort ?? LINK_HTTP_PORT}.</span>
          {#if probs.tunnelHost}<span class="err">{probs.tunnelHost}</span>{/if}
        </div>
      </div>
      {@render tokenField("ra-tunnel-token", "Token", draft.tunnelToken, ra.settings.tunnel.tokenSet, probs.tunnelToken)}
    {/if}
    {#if ra.settings.tunnel.mode !== "off"}
      {@const t = tunnelLine(st.tunnel, st.cloudflaredInstalled, ra.settings.tunnel.mode)}
      {#if t}
        <div class="f">
          <span>Tunnel</span>
          <span class="st-two" data-testid="remote-tunnel-state">
            <StatusDot status={t.status} label={t.text} />
            {#if st.tunnel && st.tunnel.restarts > 0}<span class="st-meta">Started again {st.tunnel.restarts} time{st.tunnel.restarts === 1 ? "" : "s"}</span>{/if}
          </span>
        </div>
      {/if}
    {/if}
  </section>

  <section class="st-card" aria-labelledby="ra-media-h" data-testid="remote-media">
    <div class="st-row">
      <h2 id="ra-media-h">Site media</h2>
      <span class="st-grow"></span>
      <Switch label="Site media" checked={draft.siteMedia.on} disabled={!canEdit} onchange={(v) => draft && (draft.siteMedia.on = v)} />
    </div>
    <span class="st-meta">Video and sound from other sites and from machines off site, through this site's door.</span>
    {#if media}<div class="f"><span>State</span><span data-testid="remote-media-state"><StatusDot status={media.status} label={media.text} /></span></div>{/if}
  </section>

  {#if canEdit}
    <div class="apply" data-testid="remote-apply">
      <span class="st-meta grow">{restarting ? "Applying restarts the site's link (the public addresses or the router's address changed): every PC, app and machine linked to the site (on this network too) reconnects within seconds." : "Applies at once; linked PCs, apps and machines stay linked."}</span>
      {#if Object.keys(probs).length && dirty}<span class="err">Fix what's marked first.</span>{/if}
      <Button size="sm" onclick={revert} disabled={!dirty || applying}>Revert</Button>
      <Button size="sm" variant="primary" onclick={apply} disabled={!dirty || applying || Object.keys(probs).length > 0}>{applying ? "Applying…" : "Apply"}</Button>
    </div>
  {/if}
{/if}

<style>
  /* The link restarting: the rest of the status is from before it (dimmed until a read). */
  .restarting > :not(h2):not(.link-row) {
    opacity: 0.5;
  }
  .f {
    display: grid;
    grid-template-columns: 120px 1fr;
    align-items: baseline;
    gap: 8px;
    color: var(--text-2);
  }
  .f > :first-child {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .f.mid {
    align-items: center;
  }
  .f.sub {
    padding-left: 46px;
    grid-template-columns: 120px 1fr;
  }
  .wide,
  textarea {
    width: min(420px, 100%);
  }
  textarea {
    resize: vertical;
  }
  .num {
    width: 80px;
  }
  .url {
    flex: 1;
    min-width: 0;
    max-width: 520px;
  }
  .fwd {
    gap: 6px;
    max-width: 620px;
  }
  .fwd-n {
    width: 14px;
    color: var(--text-label);
    font-size: var(--fs-sm);
    text-align: right;
  }
  .filled {
    padding: 5px 8px;
    color: var(--text-2);
  }
  .err {
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .ok {
    color: var(--ok-text);
    font-size: var(--fs-sm);
  }
  .warn-box {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 12px;
    border: 1px solid var(--live);
    border-radius: var(--r-card);
    background: var(--live-soft);
    color: var(--text-strong);
    line-height: 1.4;
  }
  .warn-box :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--live);
  }
  .readonly {
    padding: 8px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
  }
  .apply {
    position: sticky;
    bottom: -28px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 10px 14px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-panel);
  }
  .grow {
    flex: 1;
  }
  .reach {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .reach-name {
    min-width: 130px;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
</style>
