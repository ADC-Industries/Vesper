<script lang="ts">
  // A server's site (start a new one, with its name, or join one found or typed, with an
  // optional pairing code) and its library.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import CloudFrom from "./CloudFrom.svelte";
  import PcNameField from "./PcNameField.svelte";
  import SitePick from "./SitePick.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let mode = $derived(st.siteMode());
  let found = $derived(st.foundSites);
  let modes = $derived<[string, string, string, boolean][]>([
    ["new", "Start a new site", found.length ? "For a separate site. Most churches only need one." : "This is the first Vesper PC here, so it starts the site. Others join it later.", !found.length],
    [
      "join",
      found.length === 1 ? "Join " + found[0]!.name : "Join an existing site",
      found.length ? "We found it on this network. This PC becomes another server in it." : "None found on this network yet. You can type its server's name.",
      found.length > 0,
    ],
    ["restore", "Restore from a backup", "This PC takes the place of a server that broke or was replaced.", false],
  ]);
  let info = $derived(wz.backupInfo);
  let cloud = $derived(wz.backupFrom === "cloud");
</script>

<div class="col" style="gap:3px">
  <h1 class="h">Set up the site and its library</h1>
  <p class="p">This PC will run the server, so two more questions.</p>
</div>
<span class="cap" id="site-l">The site</span>
<div role="radiogroup" aria-labelledby="site-l" class="grid2">
  {#each modes as [id, n, d, rec] (id)}
    <button type="button" role="radio" class="choice" aria-checked={mode === id} data-act="sitemode" data-v={id} onclick={() => st.pickSiteMode(id)}
      ><span class="n">{n}{#if rec}<span class="tag rec">Recommended</span>{/if}</span><span class="d">{d}</span></button
    >
  {/each}
</div>
{#if mode === "new"}
  <div class="grid2" style="align-items:start">
    <label class="lab"
      >Site name<input
        class="field"
        id="siteName"
        type="text"
        value={wz.siteName}
        placeholder="Your church's name"
        autocomplete="off"
        oninput={(e) => (wz.siteName = e.currentTarget.value)}
      /></label
    >
    <PcNameField {st} placeholder="Booth Server" />
  </div>
{:else if mode === "restore"}
  <div role="radiogroup" aria-label="Where the backup is" class="grid2">
    <button type="button" role="radio" class="choice" aria-checked={wz.backupFrom === "cloud"} data-act="backup-from" data-v="cloud" onclick={() => st.pickBackupFrom("cloud")}
      ><span class="n">From cloud storage or a NAS</span><span class="d">Everything comes back, media too, from where Cloud backup kept it.</span></button
    >
    <button type="button" role="radio" class="choice" aria-checked={wz.backupFrom === "file"} data-act="backup-from" data-v="file" onclick={() => st.pickBackupFrom("file")}
      ><span class="n">From a backup file</span><span class="d">Songs and settings from a .vcodex file, on a USB stick for example. No media.</span></button
    >
  </div>
  {#if wz.backupFrom === "cloud"}
    <CloudFrom {st} />
  {:else}
    <form
      class="col"
      style="gap:10px"
      onsubmit={(e) => {
        e.preventDefault();
        void st.checkBackup();
      }}
    >
      <div class="grid2" style="align-items:start">
        <label class="lab"
          >Backup file <span class="hint">The newest .vcodex file, from a USB stick or the folder your server saved backups to.</span><input
            id="backupFile"
            type="file"
            accept=".vcodex"
            onchange={(e) => st.setBackup({ backup: e.currentTarget.files?.[0] ?? null })}
          /></label
        >
        <label class="lab"
          >Its passphrase <span class="hint">The one typed in Vesper Site Manager when backups were turned on.</span><input
            class="field"
            id="backupPass"
            type="password"
            autocomplete="off"
            value={wz.backupPass}
            oninput={(e) => st.setBackup({ backupPass: e.currentTarget.value })}
          /></label
        >
      </div>
      <div class="row">
        <button type="submit" class="btn" data-act="check-backup" disabled={!wz.backup || !wz.backupPass || wz.backupBusy}>{wz.backupBusy ? "Checking…" : "Check the backup"}</button>
      </div>
    </form>
    {#if wz.backupError}<div role="alert" class="alert bad"><span class="b">{wz.backupError}</span></div>{/if}
    {#if info}
      <div class="card col" role="status" style="padding:10px 12px;gap:3px">
        <span style="font-weight:700">{info.serverName}, backed up {L.backupWhen(info.createdAt)}</span>
        <span class="hint" style="line-height:1.45">{L.collectionsLine(info.collections)} Changes made after that aren't in it.</span>
      </div>
    {/if}
  {/if}
{:else}
  <SitePick {st} list={found.length > 1 && !wz.typeOpen} />
  <PcNameField {st} placeholder="Booth Server" />
  <label class="lab"
    >Pairing code from Vesper Site Manager <span class="hint">Optional. Without one, someone approves this server in Vesper Site Manager.</span><input
      class="field code"
      id="siteCode"
      type="text"
      inputmode="numeric"
      value={wz.siteCode}
      placeholder="000 000"
      autocomplete="off"
      oninput={(e) => (wz.siteCode = e.currentTarget.value)}
    /></label
  >
{/if}
<span class="cap" style="margin-top:4px">The library (Codex)</span>
<div class="card col" style="padding:10px 12px;gap:3px">
  <span style="font-weight:700">{mode === "restore" ? (cloud ? "Comes back to this PC, with its media" : "Comes back to this PC, without its media") : mode === "new" ? "Kept on this PC" : "Uses the site's library"}</span>
  <span class="hint" style="line-height:1.45"
    >{mode === "restore" && cloud
      ? "Songs, playlists, themes, screens and the site's settings come first, in a few minutes. Pictures, videos and sounds follow while you work; the playlist you open comes before the rest."
      : mode === "restore"
      ? "Songs, playlists, themes, screens and the site's settings come back. Pictures, videos and sounds aren't in this file: copy them back from your media backup afterwards."
      : mode === "new"
      ? "The library holds your songs, media, themes and settings. A new site keeps it on its first server: this one."
      : "The library holds your songs, media, themes and settings. Nothing is stored on this PC: it reads the library from the server that already has it."}</span
  >
</div>
