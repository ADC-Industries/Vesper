<script lang="ts">
  // This PC: the Launcher's settings, the sites its IDN Node
  // remembers, details, leaving the site.
  import * as L from "../logic";
  import { SOURCE_WORDS, type LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let j = $derived(ov.setup.join);
  let site = $derived(L.siteName(ov));
  let s = $derived(ov.settings ?? { autoRestart: true, updates: "ask", trayAtLogin: true });
  let rc = $derived(ov.releaseChannel ?? { channel: "stable", from: "config" });
  let local = $derived(L.localUpdates(ov));
  let linux = $derived(L.osName(ov.status.platform) === "Linux");
  let checked = $derived(st.checking?.text ?? (ov.lastCheck ? L.checkedAt(ov.lastCheck.at).replace(/^c/, "C") : ""));
  let idn = $derived(L.idnSites(st.machine?.idnSites));
  let leave = $derived(L.leaveCard(ov));
  let details = $derived<[string, string][]>([
    ["Machine ID", ov.setup.machineId],
    ["Host name", ov.setup.defaultMachineName],
    ["Platform", ov.status.platform],
    ["Launcher version", ov.status.launcherVersion],
    ["Site's server", j.state === "joined" ? (j.server ?? "") : "—"],
    ["Updates from", SOURCE_WORDS[st.machine?.source ?? "auto"] ?? ""],
  ]);
  const run = (fn: () => Promise<unknown> | unknown) => void st.act(fn);
</script>

<section class="card col" style="padding:12px;gap:9px">
  <h2 class="cap">Settings</h2>
  <label class="chk"
    ><input type="checkbox" data-act="setting" data-k="trayAtLogin" checked={s.trayAtLogin} onchange={(e) => run(() => st.setSetting("trayAtLogin", e.currentTarget.checked))} />Show the Launcher's icon
    when someone signs in{linux ? "" : " to Windows"}</label
  >
  <label class="chk"
    ><input
      type="checkbox"
      data-act="setting"
      data-k="autoRestart"
      checked={s.autoRestart}
      aria-describedby="auto-restart-hint"
      onchange={(e) => run(() => st.setSetting("autoRestart", e.currentTarget.checked))}
    />Start a product again if it stops by itself</label
  >
  <span class="hint" id="auto-restart-hint" style="margin:-5px 0 0 24px"
    >Only products the Launcher runs itself. A product installed as a service of this computer (a Linux package, a Windows task) is started again the way that service is set up.</span
  >
  <label class="chk"
    >Install updates<select
      class="field"
      data-act="setting"
      data-k="updates"
      value={s.updates}
      disabled={!local}
      aria-describedby={local ? undefined : "updates-managed-hint"}
      onchange={(e) => run(() => st.setSetting("updates", e.currentTarget.value))}>{#each L.UPDATE_CHOICES as [id, n] (id)}<option value={id}>{n}</option>{/each}</select
    ></label
  >
  {#if !local}<span class="hint" id="updates-managed-hint" data-testid="updates-managed" style="margin-top:-5px;line-height:1.45">{L.MANAGED_WORDS}</span>{/if}
  <label class="chk"
    >Release channel<select
      class="field"
      data-act="setting"
      data-k="releaseChannel"
      aria-describedby="release-channel-hint"
      value={rc.channel}
      onchange={(e) => run(() => st.setSetting("releaseChannel", e.currentTarget.value))}>{#each L.RELEASE_CHOICES as [id, n] (id)}<option value={id}>{n}</option>{/each}</select
    ></label
  >
  <span class="hint" id="release-channel-hint" style="margin-top:-5px;line-height:1.45">{L.releaseChannelHint(rc, j.state === "joined" ? site : null)}</span>
  <div class="row">
    <button type="button" class="btn sm" data-act="check-now" disabled={!!st.checking?.busy} onclick={() => run(() => st.checkNow())}>{st.checking?.busy ? "Checking…" : "Check for updates"}</button><span
      role="status"
      style="color:var(--meta);font-size:12px">{checked}</span
    >
  </div>
  <span class="hint">The Launcher itself always runs in the background, whoever is signed in.</span>
</section>

{#if idn}
  <section class="card col" style="padding:12px;gap:8px" aria-label="Sites this PC remembers">
    <h2 class="cap">Sites this PC remembers</h2>
    <div class="kv">
      <span>Active</span><span class="v">{idn.active ?? "None"}</span>
      {#each idn.others as o, i (i)}<span>{o.name}</span><span class="v" class:c-bad={o.bad}>{o.how}</span>{/each}
    </div>
    {#if idn.notice}<span class="hint" class:c-bad={idn.notice.bad} role="status">{idn.notice.text}</span>{/if}
    <span class="hint">Kept by the IDN Node in {idn.program}. This PC can go back to a site it remembers without asking again.</span>
  </section>
{/if}

<section class="card col" style="padding:12px;gap:8px">
  <h2 class="cap">Details</h2>
  <div class="kv">{#each details as [k, v] (k)}<span>{k}</span><span class="v">{v}</span>{/each}</div>
</section>
{#if leave}
  <section class="card col" style="padding:12px;gap:10px" aria-label="Leaving" data-testid="leave-card" data-kind={leave.kind}>
    <h2 class="cap">Leaving</h2>
    <div class="leave">
      <span class="col grow" style="gap:2px"
        ><span style="font-weight:700">{leave.title}</span><span style="font-size:12px;color:var(--label);line-height:1.45">{leave.text}</span></span
      >{#if leave.kind === "here"}<button type="button" class="btn sm" data-act="leave-manage" onclick={() => run(() => st.showManage())}>Programs</button
        >{:else}<button type="button" class="btn sm danger" data-act="leave-ask" onclick={() => (st.dialog = { kind: "leave" })}>Leave the site…</button>{/if}
    </div>
  </section>
{/if}
