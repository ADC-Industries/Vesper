<script lang="ts">
  // Site ▸ Cloud backup's "Site backups" card (admins only): the site's settings, machines and
  // keys in one encrypted file, made on a schedule on the server; the cloud copy sends them on.
  // A new server needs one, and its passphrase, to take a lost server's place.
  import { Button, Select, StatusDot, Switch } from "@vesper/ui";
  import type { CloudBackup } from "$protocol";
  import { useSite } from "../../site/host";
  import { siteBackupsLine, siteBackupsMissing } from "./cloudBackup";
  import { passphraseProblem } from "./logic";

  let { cb, now }: { cb: CloudBackup; now: number } = $props();
  const { page: sitePage } = useSite();

  let set = $derived(cb.siteBackups);
  let line = $derived(siteBackupsLine(set, now));
  let missing = $derived(siteBackupsMissing(cb));
  let on = $state(false);
  let every = $state("24");
  let keep = $state(14);
  let pass = $state("");
  let again = $state("");
  let replacing = $state(false);
  let saving = $state(false);

  // The draft again when the settings change.
  let ofJson = "";
  $effect(() => {
    const j = JSON.stringify([set.on, set.everyHours, set.keep, set.passphraseSet]);
    if (j === ofJson) return;
    ofJson = j;
    on = set.on;
    every = String(set.everyHours);
    keep = set.keep;
  });

  const HOURS = [6, 12, 24, 168];
  let options = $derived([...new Set([...HOURS, set.everyHours])].sort((a, b) => a - b).map((h) => ({ value: String(h), label: h === 24 ? "Every day" : h === 168 ? "Every week" : `Every ${h} hours` })));
  let typing = $derived(!set.passphraseSet || replacing);
  let passProblem = $derived(typing && (on || pass || again) ? passphraseProblem(pass, again) : null);
  let keepOk = $derived(Number.isInteger(keep) && keep >= 1 && keep <= 365);
  let dirty = $derived(on !== set.on || Number(every) !== set.everyHours || keep !== set.keep || !!pass);

  async function save() {
    if (passProblem || !keepOk) return;
    saving = true;
    try {
      if (await sitePage.saveSiteBackups({ on, everyHours: Number(every), keep, ...(pass ? { passphrase: pass } : {}) })) {
        pass = again = "";
        replacing = false;
      }
    } finally {
      saving = false;
    }
  }
</script>

<section class="st-card" aria-labelledby="sb-h" data-testid="site-backups">
  <div class="st-row">
    <h2 id="sb-h">Site backups</h2>
    <span class="st-grow"></span>
    <StatusDot status={line.status} label={line.text} />
  </div>
  <span class="st-meta">The site's settings, machines and keys in one encrypted file, kept on this server and copied with the rest. A new server needs one, and its passphrase, to take this one's place.</span>
  {#if missing}<span class="warn" role="status" data-testid="site-backups-missing">These are off: with only media in the backup, a lost server can't be brought back.</span>{/if}
  <div class="f mid"><span>Backups</span><Switch label="Make site backups" showLabel checked={on} onchange={(v) => (on = v)} /></div>
  <div class="f mid">
    <span>How often</span>
    <span class="st-row">
      <Select label="How often" {options} value={every} onchange={(v) => (every = v)} />
      keep the newest <input type="number" class="num" aria-label="Backups kept" min="1" max="365" bind:value={keep} />
      {#if !keepOk}<span class="err">1 to 365.</span>{/if}
    </span>
  </div>
  <div class="f">
    <span>Passphrase</span>
    <span class="st-two">
      {#if typing}
        <span class="st-row">
          <input type="password" autocomplete="new-password" aria-label="Backup passphrase" placeholder="Passphrase" bind:value={pass} />
          <input type="password" autocomplete="new-password" aria-label="Backup passphrase again" placeholder="Again" bind:value={again} />
        </span>
        <span class="st-meta">Write it down away from this server. Without it a backup can't be opened, by anyone.</span>
        {#if passProblem && (pass || again)}<span class="err">{passProblem}</span>{/if}
      {:else}
        <span class="st-row">Set <Button size="sm" variant="ghost" onclick={() => (replacing = true)}>Replace…</Button></span>
      {/if}
    </span>
  </div>
  <div class="st-row">
    <span class="st-grow"></span>
    <Button size="sm" variant="primary" onclick={save} disabled={!dirty || saving || !!passProblem || !keepOk}>{saving ? "Saving…" : "Save site backups"}</Button>
  </div>
</section>

<style>
  .f {
    display: grid;
    grid-template-columns: 140px 1fr;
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
  .num {
    width: 70px;
  }
  .err {
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .warn {
    color: var(--live);
  }
</style>
