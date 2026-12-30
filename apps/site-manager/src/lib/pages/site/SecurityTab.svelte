<script lang="ts">
  // Security (README "Site access and pairing"): the site's name (what other PCs'
  // Launchers list it by), who may do the site's admin actions (the access setups: Open,
  // Operator PCs + admin password, Full users), the admin password, this window's unlock or
  // sign-in, the API keys that belong to no PC (Stream Deck, Companion) with
  // Revoke, this server's membership of another site (join, leave) and the audit list. The PCs
  // and their keys are under Devices, the site's users under Users.
  import type { AccessSetup, SiteApiKey } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { SITE_NAME_MAX, ago, formatWhen, inOtherSite, membershipText, siteNameProblem, spacedCode } from "./logic";
  import AccessSetupCard from "./AccessSetupCard.svelte";
  import AdminPasswordCard from "./AdminPasswordCard.svelte";
  import WindowAccessCard from "./WindowAccessCard.svelte";

  const { page: sitePage, reset } = useSite();
  void reset.look();

  let you = $derived(sitePage.status?.you);
  let joinAddr = $state("");
  let joinCode = $state("");
  let m = $derived(sitePage.membership);

  const refresh = () => Promise.all([sitePage.loadStatus(), sitePage.loadSettings(), sitePage.loadSecurity()]);

  // The site's name: a draft while editing (null: showing the server's).
  let nameDraft = $state<string | null>(null);
  let siteName = $derived(sitePage.status?.name ?? "");
  let nameValue = $derived(nameDraft ?? siteName);
  let nameProblem = $derived(nameDraft === null ? null : siteNameProblem(nameDraft));
  let isAdmin = $derived(you?.role === "admin");
  async function saveName() {
    const n = nameDraft?.trim();
    if (!n || nameProblem || n === siteName) return;
    if (await sitePage.act("Naming the site", (s) => s.setName(n), sitePage.loadStatus)) nameDraft = null;
  }

  // (Operator PCs needs the admin password set; Full users an admin user: the card says so
  // before the server would.) A change ends every unlock and sign-in, this window's too.
  async function setAccess(a: AccessSetup) {
    if (!sitePage.status || a === you?.access) return;
    const rev = sitePage.status.revision;
    await sitePage.act("Changing who can do admin actions", (s) => s.saveSettings({ access: a }, rev), refresh);
  }
  // After damaged site settings the access reads "users" (the radio can't be chosen again):
  // keeping it sets it again, which ends the lockdown.
  async function keepAccess() {
    const st = sitePage.status;
    if (!st?.settingsDamaged) return;
    await sitePage.act("Setting the access again", (s) => s.saveSettings({ access: st.you.access }, st.revision), refresh);
  }
  async function revoke(k: SiteApiKey) {
    if (!(await sitePage.confirm("Revoke this key?", `“${k.name}” stops working on every server of the site at once.`, "Revoke"))) return;
    await sitePage.act(`Revoking ${k.name}`, (s) => s.revokeKey(k.id), sitePage.loadSecurity);
  }
  async function join() {
    const server = joinAddr.trim();
    const code = joinCode.replace(/\s+/g, "");
    if (!server && !code) return;
    await sitePage.act("Joining the site", (s) => s.join({ ...(server ? { server } : {}), ...(code ? { code } : {}) }), sitePage.loadStatus);
    joinCode = "";
  }
  async function leave() {
    if (!(await sitePage.confirm("Leave that site?", "This server runs its own site again; computers paired through that site pair again here.", "Leave"))) return;
    await sitePage.act("Leaving the site", (s) => s.leave(), sitePage.loadStatus);
  }
  // The PCs' own keys are under Devices (Remove revokes them all).
  let keys = $derived(sitePage.apiKeys.filter((k) => !k.pc).sort((a, b) => Number(a.revoked) - Number(b.revoked)));
</script>

<div class="st-head"><h1>Security</h1></div>

<section class="st-card" aria-labelledby="name-h" data-testid="site-name">
  <h2 id="name-h">Site name</h2>
  <span class="st-meta">Other computers list this site by its name when they join it (the church's name, for example).{#if sitePage.status && !sitePage.status.nameSet}{" "}Not set yet: this server's name is used.{/if}</span>
  <div class="st-row">
    <input
      type="text"
      class="name"
      aria-label="Site name"
      maxlength={SITE_NAME_MAX}
      value={nameValue}
      disabled={!sitePage.status || !isAdmin}
      oninput={(e) => (nameDraft = e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === "Enter") void saveName();
        if (e.key === "Escape") nameDraft = null;
      }}
    />
    {#if nameDraft !== null && nameDraft.trim() !== siteName}
      <Button size="sm" onclick={() => (nameDraft = null)}>Cancel</Button>
      <Button size="sm" variant="primary" disabled={!!nameProblem} onclick={saveName}>Save name</Button>
    {/if}
  </div>
  {#if nameProblem}<span class="st-problem" role="alert">{nameProblem}</span>{/if}
  {#if sitePage.status && !isAdmin}<span class="st-meta">Only a site admin can change the name.</span>{/if}
  {#if sitePage.status && !sitePage.status.enabled}<span class="st-meta">This server is in another server's site: that server's site name is the one other computers see.</span>{/if}
</section>

<AccessSetupCard
  you={you ?? null}
  adminPasswordSet={sitePage.settings ? sitePage.settings.adminPasswordSet : null}
  users={sitePage.users}
  damaged={!!sitePage.status?.settingsDamaged}
  onchoose={setAccess}
  onkeep={keepAccess}
/>

<WindowAccessCard you={you ?? null} onunlock={() => void sitePage.unlockFor()} onlock={() => void sitePage.lock()} />

<AdminPasswordCard
  isSet={sitePage.settings ? sitePage.settings.adminPasswordSet : null}
  canAdmin={isAdmin}
  onreset={reset.here ? () => (reset.open = true) : undefined}
  onsave={(current, password) => sitePage.setAdminPassword(current, password)}
/>

<h2 class="st-section">Other API keys</h2>
{#if sitePage.problems.apiKeys}<p class="st-problem">{sitePage.problems.apiKeys}</p>{/if}
<div class="st-table-wrap">
  <table class="st" data-testid="api-keys">
    <thead><tr><th>Key</th><th>Made</th><th>Last used</th><th>Expires</th><th aria-label="Actions"></th></tr></thead>
    <tbody>
      {#each keys as k (k.id)}
        <tr class:revoked={k.revoked}>
          <td><span class="st-two"><span class="st-strong">{k.name}</span><span class="st-meta">{k.engine} · {k.scope} · by {k.by}</span></span></td>
          <td>{formatWhen(k.createdAt)}</td>
          <td>{k.lastUsed ? `${ago(k.lastUsed)}${k.lastMachine ? ` on ${k.lastMachine}` : ""}` : "Never"}</td>
          <td>{k.revoked ? `Revoked ${formatWhen(k.revokedAt)}` : formatWhen(k.expiresAt)}</td>
          <td class="actions">{#if !k.revoked && isAdmin}<Button size="sm" onclick={() => revoke(k)}>Revoke</Button>{/if}</td>
        </tr>
      {:else}
        <tr><td colspan="5" class="st-empty">No other keys. The PCs' own keys are under Devices.</td></tr>
      {/each}
    </tbody>
  </table>
</div>

<h2 class="st-section">This server</h2>
<div class="st-card" data-testid="membership">
  {#if m}
    <span>{membershipText(m)}{#if m.state === "waitingForApproval" && m.code}{" "}<b class="code">{spacedCode(m.code)}</b>{/if}</span>
    {#if inOtherSite(m)}
      <div class="st-row">
        {#if m.state === "codeNeeded" || m.state === "wrongCode" || m.state === "codeExpired"}
          <input type="text" inputmode="numeric" placeholder="Join code" aria-label="Join code" bind:value={joinCode} />
          <Button size="sm" variant="primary" onclick={join}>Send code</Button>
        {/if}
        <Button size="sm" onclick={leave}>{m.state === "enrolled" ? "Leave that site" : "Stop joining"}</Button>
      </div>
    {:else}
      <span class="st-meta">To make this server part of another Vesper server's site, give that server's address and, if it asks for one, its site code. Its other machines must leave or be removed first.</span>
      <div class="st-row">
        <input type="text" placeholder="Site server address" aria-label="Site server address" bind:value={joinAddr} />
        <input type="text" inputmode="numeric" placeholder="Site code (optional)" aria-label="Site code" bind:value={joinCode} />
        <Button size="sm" onclick={join} disabled={!joinAddr.trim()}>Join that site</Button>
      </div>
    {/if}
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
</div>

<h2 class="st-section">Audit</h2>
{#if sitePage.problems.audit}<p class="st-problem">{sitePage.problems.audit}</p>{/if}
<div class="st-table-wrap">
  <table class="st" data-testid="audit">
    <thead><tr><th>When</th><th>Who</th><th>From</th><th>Action</th><th>Result</th></tr></thead>
    <tbody>
      {#each sitePage.audit.slice(0, 50) as a, i (i)}
        <tr>
          <td>{formatWhen(a.at)}</td>
          <td><span class="st-two"><span>{a.user}</span><span class="st-meta">{a.client}</span></span></td>
          <td class="st-meta">{a.peer}</td>
          <td class="st-mono">{a.action}</td>
          <td class:fail={!a.ok}>{a.ok ? "Done" : `Refused${a.error ? `: ${a.error}` : ""}`}</td>
        </tr>
      {:else}
        <tr><td colspan="5" class="st-empty">Nothing yet.</td></tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .name {
    flex: 1;
    max-width: 420px;
  }
  tr.revoked td {
    color: var(--text-meta);
  }
  .fail {
    color: var(--danger-text);
  }
  .code {
    letter-spacing: 0.1em;
  }
</style>
