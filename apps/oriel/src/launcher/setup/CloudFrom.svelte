<script lang="ts">
  // Restoring from the cloud copies: the recovery file (it holds the sign-in), or the storage's
  // own sign-in typed in, or Google Drive (signed in to while installing), and the backups' passphrase. The copies are read once the server is
  // installed; a recovery file is opened now.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import type { CloudForm } from "../types";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let c = $derived(wz.cloud);
  let info = $derived(wz.cloudInfo);
  const ways: [CloudForm["by"], string][] = [
    ["recovery", "I have the recovery file"],
    ["drive", "Google Drive"],
    ["s3", "S3 storage sign-in"],
    ["smb", "Network share (NAS)"],
  ];
  const set = (k: keyof CloudForm) => (e: Event & { currentTarget: HTMLInputElement }) => st.setCloud({ [k]: e.currentTarget.value });
  // What was found is below the form: brought into view on a small screen.
  const show = (el: HTMLElement) => el.scrollIntoView({ block: "end" });
</script>

{#snippet field(k: Exclude<keyof CloudForm, "file" | "by">, label: string, hint = "", type = "text", placeholder = "")}
  <label class="lab"
    >{label}{#if hint}<span class="hint">{hint}</span>{/if}<input class="field" id="cloud-{k}" {type} {placeholder} autocomplete="off" value={c[k]} oninput={set(k)} /></label
  >
{/snippet}

<div class="row" role="radiogroup" aria-label="How to reach the storage" style="gap:14px">
  {#each ways as [id, n] (id)}
    <label class="row" style="gap:6px;font-size:13px"><input type="radio" name="cloud-by" value={id} checked={c.by === id} onchange={() => st.setCloud({ by: id })} />{n}</label>
  {/each}
</div>
<form
  class="col"
  style="gap:10px"
  onsubmit={(e) => {
    e.preventDefault();
    void st.checkCloud();
  }}
>
  {#if c.by === "recovery"}
    <div class="grid2" style="align-items:start">
      <label class="lab"
        >Recovery file <span class="hint">Saved in Vesper Site Manager › Cloud backup. It holds the storage's sign-in, for Google Drive too.</span><input
          id="recoveryFile"
          type="file"
          onchange={(e) => st.setCloud({ file: e.currentTarget.files?.[0] ?? null, location: "" })}
        /></label
      >
      {@render field("filePass", "Its passphrase", "The one typed when the file was saved.", "password")}
    </div>
    <div class="grid2" style="align-items:start">
      {@render field("pass", "The nightly backups' passphrase", "Only if it is another one: the one typed in Vesper Site Manager when nightly backups were turned on.", "password", "Same as the recovery file's")}
      {@render field("sitePass", "The site backups' passphrase", "Only if it is another one: the one typed in Vesper Site Manager when site backups were turned on.", "password", "Same as one of the others")}
    </div>
  {:else}
    <div class="grid2" style="align-items:start">
      {#if c.by === "s3"}
        {@render field("endpoint", "Address", "Leave empty for Amazon S3.", "text", "https://s3.example.com")}
        {@render field("region", "Region", "If your provider asks for one.")}
        {@render field("bucket", "Bucket")}
        {@render field("path", "Folder in it", "Only if the storage was set up with one.")}
        {@render field("accessKey", "Access key")}
        {@render field("secretKey", "Secret key", "", "password")}
      {:else if c.by === "smb"}
        {@render field("host", "The NAS's name or address")}
        {@render field("share", "Share")}
        {@render field("user", "User")}
        {@render field("password", "Password", "", "password")}
        {@render field("path", "Folder in it", "Only if the storage was set up with one.")}
      {/if}
      {@render field("pass", "The nightly backups' passphrase", "The one typed in Vesper Site Manager when nightly backups were turned on.", "password")}
      {@render field("sitePass", "The site backups' passphrase", "Only if it is another one: the one typed in Vesper Site Manager when site backups were turned on.", "password", "Same as the nightly backups'")}
    </div>
    {#if c.by === "drive"}<p class="hint">You sign in to Google during the install: this page asks for it once the server is on this PC. Have the church's Google account ready.</p>{/if}
  {/if}
  <div class="row">
    <button type="submit" class="btn" data-act="check-cloud" disabled={!L.cloudReady(c) || wz.backupBusy}>{wz.backupBusy ? "Checking…" : c.by === "recovery" ? "Open the recovery file" : "Use this storage"}</button>
  </div>
</form>
{#if wz.backupError}<div role="alert" class="alert bad"><span class="b">{wz.backupError}</span></div>{/if}
{#if info}
  <div class="card col" role="status" style="padding:10px 12px;gap:6px" {@attach show}>
    {#if info.locations.length > 1}
      <span style="font-weight:700">Which storage has the backups?</span>
      <div class="row" role="radiogroup" aria-label="Which storage has the backups" style="gap:14px">
        {#each info.locations as l (l)}
          <label class="row" style="gap:6px"
            ><input
              type="radio"
              name="cloud-location"
              checked={c.location === l}
              onchange={() => {
                st.setCloud({ location: l });
                void st.checkCloud();
              }}
            />{l}</label
          >
        {/each}
      </div>
    {:else}
      <span style="font-weight:700">{info.locations[0] ? `Backups from “${info.locations[0]}”` : "Ready"}</span>
    {/if}
    <span class="hint" style="line-height:1.45">{c.by === "drive" ? "During the install you sign in to Google. Then the server" : "After the install, the server signs in there and"} brings back the newest backup of your site's server.</span>
  </div>
{/if}
