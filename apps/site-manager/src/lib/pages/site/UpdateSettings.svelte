<script lang="ts">
  // Update settings, under the list of Devices: whether a person at a PC may start updates from
  // its Launcher too ("Local control of updates", on by default; updates started here run either
  // way), the server's own look for new signed releases on GitHub, and the update channel
  // (signed packages: upload with their signature, delete). Closed until asked for.
  import type { ReleaseChannel } from "$protocol";
  import { Button, Select, StatusDot, Switch } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { formatWhen } from "./logic";
  import { broughtIn, byProduct, bytes, githubLine, packageSource, platformLabel, productName } from "@vesper/client/site";

  const { updates: updatesPage } = useSite();

  let groups = $derived(byProduct(updatesPage.packages));
  let pkgFile = $state<File | null>(null);
  let sigFile = $state<File | null>(null);
  let pkgInput = $state<HTMLInputElement | null>(null);
  let sigInput = $state<HTMLInputElement | null>(null);
  let deleteAsk = $state<string | null>(null);

  async function upload() {
    if (!pkgFile || !sigFile) return;
    const p = await updatesPage.upload(pkgFile, sigFile);
    if (p) {
      pkgFile = null;
      sigFile = null;
      if (pkgInput) pkgInput.value = "";
      if (sigInput) sigInput.value = "";
    }
  }
  const pick = (ev: Event) => (ev.currentTarget as HTMLInputElement).files?.[0] ?? null;

  let gh = $derived(updatesPage.github);
  let repo = $state("");
  let repoFor: string | null = null;
  $effect(() => {
    // The repository field follows the server's until it is edited.
    const r = gh?.settings.repository ?? null;
    if (r !== null && r !== repoFor) {
      repo = r;
      repoFor = r;
    }
  });
  const CHANNELS = [
    { value: "stable", label: "Stable" },
    { value: "beta", label: "Beta (pre-releases)" },
  ];
  const INTERVALS = [
    { value: "1", label: "Every hour" },
    { value: "6", label: "Every 6 hours" },
    { value: "24", label: "Once a day" },
  ];
  let intervals = $derived.by(() => {
    const h = String(gh?.settings.intervalHours ?? 6);
    return INTERVALS.some((o) => o.value === h) ? INTERVALS : [...INTERVALS, { value: h, label: `Every ${h} hours` }];
  });
  function setGithub(change: Partial<{ enabled: boolean; channel: ReleaseChannel; intervalHours: number; repository: string }>) {
    if (!gh) return;
    void updatesPage.setGithub({ ...gh.settings, ...change });
  }
</script>

<details data-testid="update-settings">
  <summary>Update settings</summary>
{#if updatesPage.settings}
  {@const on = updatesPage.settings.localControl}
  <h2 class="st-section">Starting updates</h2>
  <div class="st-card" data-testid="updates-local">
    <div class="st-row">
      <Switch checked={on} label="Local control of updates" showLabel onchange={(v) => void updatesPage.setLocalControl(v)} data-testid="updates-local-control" />
    </div>
    <span class="st-meta" data-testid="updates-local-hint">
      {on
        ? "On: someone at a PC can also update its apps from that PC's Vesper Launcher, and the PC's own automatic updates work. You can always start updates here."
        : "Off: updates are started only here. The PCs' Launchers say that the site manages their updates, and their own automatic updates are paused."}
    </span>
  </div>
{/if}

{#if gh}
  <h2 class="st-section">Releases from GitHub</h2>
  <p class="st-note">
    This server looks for new Vesper releases on GitHub and brings the ones your machines need into the update channel, signature checked. Installing them stays your choice.
  </p>
  <div class="st-card" data-testid="updates-github">
    <div class="st-row">
      <Switch checked={gh.settings.enabled} label="Look for new releases" showLabel onchange={(v) => setGithub({ enabled: v })} data-testid="updates-github-enabled" />
      <span class="grow"></span>
      <Button size="sm" onclick={() => void updatesPage.checkGithub()} disabled={!gh.settings.enabled || gh.checking}>{gh.checking ? "Checking…" : "Check now"}</Button>
    </div>
    <span class="st-meta" data-testid="updates-github-status">{githubLine(gh, (iso) => formatWhen(iso))}</span>
    {#if gh.error}<span class="st-meta bad" data-testid="updates-github-error">{gh.error}</span>{/if}
    <div class="st-row">
      <span class="lbl">Release channel</span>
      <Select label="Release channel" options={CHANNELS} value={gh.settings.channel} onchange={(v) => setGithub({ channel: v as ReleaseChannel })} />
      <Select label="How often" options={intervals} value={String(gh.settings.intervalHours)} onchange={(v) => setGithub({ intervalHours: Number(v) })} />
    </div>
    <span class="st-meta" data-testid="updates-github-channel-hint">
      Beta gets new features earlier and may have more bugs. Going back to Stable doesn't downgrade what's installed. This decides what this server brings into the site's update channel; the site's Launchers take what is in the channel. A PC's own Release channel (its Launcher, This PC ▸ Settings) counts only when it looks on GitHub itself.
    </span>
    <div class="st-row">
      <span class="lbl">Repository</span>
      <input type="text" class="repo" bind:value={repo} aria-label="GitHub repository" onchange={() => repo.trim() && repo.trim() !== gh?.settings.repository && setGithub({ repository: repo.trim() })} />
    </div>
    {#if gh.added.length}
      <span class="st-meta">Brought in lately: {gh.added.slice(0, 5).map(broughtIn).join(" · ")}</span>
    {/if}
  </div>
{/if}

<h2 class="st-section">Update channel</h2>
<p class="st-note">
  Packages signed with the Vesper release key. This server checks the signature when a package is uploaded, and each machine's Launcher checks it again before installing.
</p>
<div class="st-card" data-testid="updates-upload">
  <span class="st-meta">Upload a release: the package (a .deb or a Windows installer) and its signature file (.minisig) from the same release.</span>
  <div class="st-row">
    <label class="ui-file">
      <input bind:this={pkgInput} type="file" data-testid="updates-package-file" onchange={(ev) => (pkgFile = pick(ev))} />
      <span>{pkgFile ? pkgFile.name : "Choose the package…"}</span>
    </label>
    <label class="ui-file">
      <input bind:this={sigInput} type="file" accept=".minisig" data-testid="updates-signature-file" onchange={(ev) => (sigFile = pick(ev))} />
      <span>{sigFile ? sigFile.name : "Choose its signature…"}</span>
    </label>
    <Button size="sm" variant="primary" onclick={upload} disabled={!pkgFile || !sigFile || updatesPage.uploading}>{updatesPage.uploading ? "Uploading…" : "Upload"}</Button>
  </div>
</div>

{#if groups.length === 0}
  <p class="st-empty">No packages yet.</p>
{:else}
  <div class="st-table-wrap">
    <table class="st" data-testid="updates-packages">
      <thead><tr><th>Product</th><th>Version</th><th>Platform</th><th>Size</th><th>Signed by</th><th>Added</th><th aria-label="Actions"></th></tr></thead>
      <tbody>
        {#each groups as [product, pkgs] (product)}
          {#each pkgs as k (k.id)}
            <tr>
              <td>{productName(k.product)}</td>
              <td class="ver">{k.version}</td>
              <td>{platformLabel(k.platform)}</td>
              <td class="ver">{bytes(k.size)}</td>
              <td class="st-mono" title={k.trustedComment}>{k.keyId}</td>
              <td><span class="st-two"><span>{formatWhen(k.uploadedAt)}</span><span class="st-meta">{packageSource(k)}</span></span></td>
              <td class="actions">
                {#if deleteAsk === k.id}
                  <Button size="sm" variant="danger" onclick={() => ((deleteAsk = null), void updatesPage.remove(k.id))}>Delete {k.version}</Button>
                  <Button size="sm" onclick={() => (deleteAsk = null)}>Keep</Button>
                {:else}
                  <Button size="sm" onclick={() => (deleteAsk = k.id)}>Delete…</Button>
                {/if}
              </td>
            </tr>
          {/each}
        {/each}
      </tbody>
    </table>
  </div>
{/if}
</details>

<style>
  summary {
    margin-top: 18px;
    cursor: pointer;
    font-weight: 700;
    color: var(--text-strong);
  }
  details > h2 {
    margin: 16px 0 8px;
  }
  details > p {
    margin: 0 0 8px;
  }
  .ver {
    font-variant-numeric: tabular-nums;
  }
  /* (over the page's `.st-meta` colour) */
  span.st-meta.bad {
    color: var(--warn);
  }
  [data-testid="updates-upload"] {
    margin-bottom: 12px;
  }
  .ui-file {
    position: relative;
    display: inline-flex;
    align-items: center;
    max-width: 320px;
    height: 26px;
    padding: 0 10px;
    border-radius: var(--r);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    cursor: pointer;
    font-size: var(--fs-sm);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .grow {
    flex: 1;
  }
  [data-testid="updates-local"],
  [data-testid="updates-github"] {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 12px;
  }
  .lbl {
    min-width: 84px;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  input.repo {
    width: 260px;
  }
  .ui-file:hover {
    background: var(--surface-overlay);
  }
  .ui-file input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
</style>
