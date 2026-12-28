<script lang="ts">
  // Settings ▸ Backup & import: who may back up the Codex (make a whole collection's package,
  // Export ▸ Back Up Codex… / Codex Export File…) and who may import Codex export files: operators
  // and admins (the default) or admins only (`GET`, `PUT /codex/package-settings`; changed by the
  // site's admin, who is asked to unlock or sign in). A site viewer may do neither; a playlist's
  // package stays anyone's. On a show box they're kept on the Codex box.
  import { onMount } from "svelte";
  import type { PackageSettings, SiteRole } from "$protocol";
  import { Select } from "@vesper/ui";
  import { ApiRequestError } from "@vesper/client";
  import { PACKAGE_ROLE_CHOICES, PackagesClient } from "../../server/packages";
  import { boxName } from "@vesper/client/site";
  import { session } from "../../state/session.svelte";
  import { packages } from "../../state/packages.svelte";
  import { sitePage, siteState } from "../../state/site.svelte";

  let settings = $state.raw<PackageSettings | null>(null);
  let error = $state("");
  let elsewhere = $state<string | null>(null);
  let busy = $state(false);
  /** Bumped when a change didn't happen, so the choices show the stored ones again. */
  let rev = $state(0);
  let role = $derived(sitePage.status?.you.role);
  /** Signed in (or unlocked) as someone who isn't the site's admin: the choices are shown, not changed. */
  let notAdmin = $derived(!!role && role !== "admin");

  async function load() {
    const rest = session.conn?.rest;
    if (!rest) return;
    void sitePage.loadStatus();
    try {
      settings = await new PackagesClient(rest).packageSettings();
      packages.rulesSaved(settings);
      error = "";
      elsewhere = null;
    } catch (e) {
      if (e instanceof ApiRequestError && e.code === "codexElsewhere") elsewhere = boxName(e.codex, siteState.codex?.sync?.name);
      else error = e instanceof Error ? e.message : String(e);
    }
  }

  async function save(what: "backup" | "import", value: string) {
    const rest = session.conn?.rest;
    if (!rest || !settings || settings[what] === value) return;
    busy = true;
    try {
      const r = await sitePage.admin("Changing who may back up and import", () => new PackagesClient(rest).savePackageSettings({ [what]: value as SiteRole }));
      if (r) {
        settings = r;
        packages.rulesSaved(r);
      } else rev += 1;
    } finally {
      busy = false;
    }
  }

  onMount(() => void load());
</script>

<section class="card" data-testid="package-rules">
  <h2>Who may back up and import</h2>
  {#if elsewhere}
    <span class="meta">These are kept on {elsewhere}, where the Codex is. Change them in Oriel connected to it.</span>
  {:else if error}
    <p class="err">Could not read who may back up and import: {error}</p>
  {:else if !settings}
    <span class="meta">Loading…</span>
  {:else}
    <p class="meta">A Codex export file holds a whole collection with its media (Export ▸ Back Up Codex…). Importing one adds to a collection or makes a new one (Import ▸ Codex Export File…).</p>
    {#key rev}
    <div class="row">
      <label class="lbl" for="pkg-backup">Back up the Codex</label>
      <Select id="pkg-backup" options={PACKAGE_ROLE_CHOICES} value={settings.backup} disabled={notAdmin || busy} onchange={(v) => void save("backup", v)} />
    </div>
    <div class="row">
      <label class="lbl" for="pkg-import">Import Codex export files</label>
      <Select id="pkg-import" options={PACKAGE_ROLE_CHOICES} value={settings.import} disabled={notAdmin || busy} onchange={(v) => void save("import", v)} />
    </div>
    {/key}
    <p class="meta">Site viewers may do neither. Anyone may package a playlist (File ▸ Package Playlist…). The encrypted Codex export (Vesper Site Manager ▸ Codex) stays with the site's admins.</p>
    {#if notAdmin}
      <p class="meta" data-testid="package-rules-admin">Only the site's admins change these: you're signed in as {role === "viewer" ? "a viewer" : "an operator"}.</p>
    {/if}
  {/if}
</section>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .row > .lbl {
    min-width: 180px;
    color: var(--text-label);
  }
  .meta {
    color: var(--text-meta);
  }
  p {
    margin: 0;
  }
  .err {
    color: var(--danger-text);
  }
</style>
