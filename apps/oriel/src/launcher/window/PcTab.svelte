<script lang="ts">
  // This PC: what it does, its site, its name, the Launcher's settings, the sites its IDN Node
  // remembers, the admin password's reset (the server machine), details, leaving the site.
  import * as L from "../logic";
  import { SOURCE_WORDS, type LauncherState } from "../state.svelte";
  import SiteButton from "./SiteButton.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let j = $derived(ov.setup.join);
  let site = $derived(L.siteName(ov));
  let role = $derived(st.machine?.role);
  let ss = $derived(L.siteSettings(ov, st.inTray));
  let siteWords = $derived(
    !ss
      ? "This PC isn't in a site yet. Set it up or join a site first."
      : (ss.oriel ? "Opens Oriel on its Site page" : "Opens the server's web control in the browser, on its Site page") + (ss.here ? ", at the server on this PC." : `, at the site's server (${ss.server}).`),
  );
  let name = $derived(st.pcEdit ?? ov.setup.machineName);
  let nameBad = $derived(st.pcEdit !== null ? L.pcNameProblem(st.pcEdit) : "");
  let same = $derived(name.trim() === ov.setup.machineName);
  let typed = $derived(ov.setup.machineName !== ov.setup.defaultMachineName);
  let s = $derived(ov.settings ?? { autoRestart: true, updates: "ask", trayAtLogin: true });
  let rc = $derived(ov.releaseChannel ?? { channel: "stable", from: "config" });
  let local = $derived(L.localUpdates(ov));
  let linux = $derived(L.osName(ov.status.platform) === "Linux");
  let checked = $derived(st.checking?.text ?? (ov.lastCheck ? L.checkedAt(ov.lastCheck.at).replace(/^c/, "C") : ""));
  let idn = $derived(L.idnSites(st.machine?.idnSites));
  let serverHere = $derived(L.serverHere(ov, st.machine));
  let leave = $derived(L.leaveCard(ov));
  let linkLine = $derived(L.linkLine(ov));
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

<section class="card col" style="padding:12px;gap:10px">
  <h2 class="cap">What this PC does</h2>
  <div class="row">
    <span class="grow" style="font-size:14px;font-weight:700">{role ? st.roleName(role) : "Not set up yet"}</span>
    {#if role}<button type="button" class="btn sm" data-act="manage-show" onclick={() => run(() => st.showManage())}>Add or remove products</button>
    {:else}<button type="button" class="btn pri sm" data-act="setup" onclick={() => st.openSetup()}>Set up this PC</button>{/if}
  </div>
  {#if role}<span class="hint">Set up by the first setup. Products are added and removed one by one on the Products tab.</span>{/if}
</section>

<section class="card col" style="padding:12px;gap:10px" aria-label="Site">
  <h2 class="cap">Site</h2>
  <div class="row" style="flex-wrap:nowrap;gap:12px">
    <span class="col grow" style="gap:2px"
      ><span style="font-weight:700">{site || (ss?.here ? "The site on this PC" : "No site yet")}</span><span style="font-size:12px;color:var(--label);line-height:1.45"
        >{siteWords}{ss ? " Its servers, PCs, join requests and updates are managed there." : ""}</span
      ></span
    >
    {#if ss}<SiteButton {st} where="card" />{:else}<button type="button" class="btn sm" disabled>Site settings</button>{/if}
  </div>
  {#if linkLine}
    <span class="hint" data-testid="pc-link" data-kind={linkLine.kind} role={linkLine.kind === "again" ? "alert" : undefined} style="line-height:1.45{linkLine.kind === 'again' ? ';color:var(--bad-text);font-weight:600' : ''}"
      >{linkLine.text}</span
    >
  {/if}
</section>

<section class="card col" style="padding:12px;gap:8px">
  <h2 class="cap"><label for="pcNameEdit">Name for this PC</label></h2>
  <div class="row" style="flex-wrap:nowrap">
    <input
      class="field grow"
      id="pcNameEdit"
      type="text"
      value={name}
      maxlength="60"
      autocomplete="off"
      aria-describedby="pcNameEdit-help"
      oninput={(e) => (st.pcEdit = e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === "Enter" && !nameBad && !same) run(() => st.savePcNameEdit());
      }}
    /><button type="button" class="btn sm" data-act="pc-name-save" disabled={!!nameBad || same} onclick={() => run(() => st.savePcNameEdit())}>Save</button>
  </div>
  <span class="hint" id="pcNameEdit-help"
    >{nameBad || "Oriel and the site see this PC by this name."}{#if typed && st.pcEdit === null}{" "}<button type="button" class="link" data-act="pc-name-default" onclick={() => run(() => st.defaultPcName())}>Use the computer's name ({ov.setup.defaultMachineName})</button>{/if}</span
  >
</section>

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

{#if serverHere}
  <section class="card col" style="padding:12px;gap:8px" aria-label="Admin password" data-testid="admin-password">
    <h2 class="cap">Site admin password</h2>
    <span class="hint" style="line-height:1.45"
      >Forgot the site's admin password? This PC runs the site's server, so it can set a new one without the old. PCs unlocked with the old password are locked again.</span
    >
    <div class="grid2">
      <label class="lab"
        >New admin password<input
          class="field"
          id="resetPw"
          type="password"
          autocomplete="new-password"
          value={st.reset.password}
          oninput={(e) => {
            st.reset.password = e.currentTarget.value;
            st.reset.error = "";
            st.reset.done = false;
          }}
        /></label
      >
      <label class="lab"
        >The same again<input
          class="field"
          id="resetPw2"
          type="password"
          autocomplete="new-password"
          value={st.reset.again}
          oninput={(e) => {
            st.reset.again = e.currentTarget.value;
            st.reset.error = "";
          }}
          onkeydown={(e) => {
            if (e.key === "Enter") void st.resetAdminPassword();
          }}
        /></label
      >
    </div>
    <div class="row">
      <button
        type="button"
        class="btn sm"
        data-act="reset-admin-password"
        disabled={st.reset.busy || !st.reset.password || !st.reset.again}
        onclick={() => void st.resetAdminPassword()}>{st.reset.busy ? "Resetting…" : "Reset the admin password"}</button
      >
      {#if st.reset.error}<span role="alert" class="c-bad" style="font-size:12px">{st.reset.error}</span>
      {:else if st.reset.done}<span role="status" class="c-ok" style="font-size:12px">The admin password was reset. Unlock admin in Oriel with the new one.</span>
      {:else}<span class="hint">At least {L.ADMIN_PASSWORD_MIN} characters.</span>{/if}
    </div>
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
      >{#if leave.kind === "here"}<button type="button" class="btn sm" data-act="leave-manage" onclick={() => run(() => st.showManage())}>Add or remove products</button
        >{:else}<button type="button" class="btn sm danger" data-act="leave-ask" onclick={() => (st.dialog = { kind: "leave" })}>Leave the site…</button>{/if}
    </div>
  </section>
{/if}
