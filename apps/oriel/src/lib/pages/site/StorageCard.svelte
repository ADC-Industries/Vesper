<script lang="ts">
  // Site ▸ Cloud backup's "Storage" card (admins only): the places outside the server where files
  // are kept, each set up once under a name: Google Drive (a two-step sign-in: Google's page, then
  // the address the browser ended on pasted back), S3 storage, a network share, a folder or any
  // rclone remote. Add, change, test and remove them; pause their transfers during a service; save
  // the recovery file (every sign-in, encrypted) a new server needs. Sign-ins are write-only.
  import { Button, Segmented, Select, StatusDot, Switch } from "@vesper/ui";
  import type { StorageLocation } from "$protocol";
  import { useSite } from "../../site/host";
  import { passphraseProblem } from "./logic";
  import {
    KINDS,
    S3_PROVIDERS,
    addBody,
    changeBody,
    draftOfLocation,
    holdLine,
    limitOfMbit,
    locationChanged,
    locationProblems,
    newDraft,
    pastedLooksRight,
    placeChanged,
    remoteLine,
    signInNeeded,
    stateLine,
    type LocationDraft,
  } from "./storage";

  interface Props {
    /** A new location was added (the page may choose it for the backup). */
    onadded?: (id: string) => void;
  }
  let { onadded }: Props = $props();

  const { page: sitePage } = useSite();
  let storage = $derived(sitePage.locations);
  let now = $state(Date.now());
  $effect(() => {
    if (storage) now = Date.now();
  });

  let draft = $state<LocationDraft | null>(null);
  let of = $derived<StorageLocation | null>(storage?.locations.find((l) => l.id === draft?.id) ?? null);
  let probs = $derived(draft && storage ? locationProblems(draft, of, storage.locations) : {});
  let typed = $derived(!!draft && signInNeeded(draft, of));
  let moving = $derived(!!draft && !!of && of.usedBy.length > 0 && placeChanged(draft, of));
  let ready = $derived(!!draft && !Object.keys(probs).length && (!of || locationChanged(draft, of)) && (!moving || draft.moved));
  let tried = $state(false);
  let busy = $state(false);
  let testing = $state<string | null>(null);

  // Google Drive's sign-in: step 1 opens Google's page, step 2 takes the address back.
  let driveUrl = $state<string | null>(null);
  let pasted = $state("");
  let pastedOk = $derived(pastedLooksRight(pasted));
  let driveSigning = $derived(!!draft && draft.remote.kind === "drive");

  let hold = $derived(storage ? holdLine(storage.hold, now) : null);
  let recovering = $state(false);
  let pass = $state("");
  let again = $state("");
  let passProblem = $derived(pass || again ? passphraseProblem(pass, again) : null);

  const PAUSES = [
    { value: "7200", label: "2 hours" },
    { value: "14400", label: "4 hours" },
    { value: "21600", label: "6 hours" },
    { value: "43200", label: "12 hours" },
  ];
  let pauseFor = $state("14400");

  function edit(l: StorageLocation | null) {
    draft = l ? draftOfLocation(l) : newDraft();
    tried = false;
    driveUrl = null;
    pasted = "";
  }
  function close() {
    draft = null;
    driveUrl = null;
    pasted = "";
  }
  async function run<T>(f: () => Promise<T>): Promise<T> {
    busy = true;
    try {
      return await f();
    } finally {
      busy = false;
    }
  }
  async function save() {
    tried = true;
    const d = draft;
    if (!d || !ready) return;
    if (of) {
      const l = of;
      if (await run(() => sitePage.changeLocation(l.id, changeBody(d, l)))) close();
      return;
    }
    const id = await run(() => sitePage.addLocation(addBody(d)));
    if (id) added(id);
  }
  function added(id: string) {
    close();
    onadded?.(id);
    void test(id);
  }
  async function test(id: string) {
    testing = id;
    try {
      await sitePage.testLocation(id);
    } finally {
      testing = null;
    }
  }
  async function remove(l: StorageLocation) {
    if (!(await sitePage.confirm("Remove this storage?", `Vesper forgets “${l.name}” and its sign-in. The files in it stay where they are.`, "Remove"))) return;
    if ((await sitePage.removeLocation(l.id)) && draft?.id === l.id) close();
  }
  async function openGoogle() {
    tried = true;
    if (Object.keys(probs).length) return;
    const url = await run(() => sitePage.driveStart());
    if (!url) return;
    driveUrl = url;
    pasted = "";
    window.open(url, "_blank", "noopener,noreferrer");
  }
  async function finishGoogle() {
    const d = draft;
    if (!pastedOk || !d) return;
    const url = pasted.trim();
    const id = await run(() => sitePage.driveFinish(d.id ? { url, id: d.id } : { url, name: d.name.trim(), limit: limitOfMbit(d.speed) ?? "" }));
    if (!id) return;
    if (d.id) close();
    else added(id);
  }
  async function saveRecovery() {
    if (passphraseProblem(pass, again)) return;
    const f = await run(() => sitePage.storageRecovery(pass));
    if (!f) return;
    const url = URL.createObjectURL(new Blob([Uint8Array.from(atob(f.data), (c) => c.charCodeAt(0))]));
    const a = document.createElement("a");
    a.href = url;
    a.download = f.name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
    pass = again = "";
    recovering = false;
    sitePage.notice("info", `Saved ${f.name}. Keep it and its passphrase away from this server.`, "site:recovery");
  }
  const err = (k: string) => (tried ? probs[k] : undefined);
</script>

<section class="st-card" aria-labelledby="cb-storage-h" data-testid="storage-card">
  <div class="st-row">
    <h2 id="cb-storage-h">Storage</h2>
    <span class="st-grow"></span>
    {#if storage?.locations.length}
      {#if hold}
        <Button size="sm" onclick={() => run(() => sitePage.holdStorage({ mode: "normal" }))} disabled={busy}>Resume now</Button>
      {:else}
        <Select label="Pause for" options={PAUSES} value={pauseFor} onchange={(v) => (pauseFor = v)} />
        <Button size="sm" onclick={() => run(() => sitePage.holdStorage({ mode: "paused", liftAfterS: Number(pauseFor) }))} disabled={busy} title="Keep the church's internet free during a service">Pause transfers</Button>
      {/if}
    {/if}
    <Button size="sm" variant={storage?.locations.length ? "secondary" : "primary"} onclick={() => edit(null)} disabled={!storage || (!!draft && !draft.id)}>Add storage…</Button>
  </div>
  <span class="st-meta">The places outside this server where files are kept. Each is set up once, here.</span>
  {#if storage?.locations.length}
    <span class="st-two" data-testid="storage-auto-pause">
      <Switch label="Pause uploads and downloads during a service" showLabel checked={storage.autoPause} onchange={(v) => void run(() => sitePage.autoPauseStorage(v))} />
      <span class="st-meta">Keeps the church's internet free while this server streams, records or puts slides up. They go on by themselves afterwards.</span>
    </span>
  {/if}
  {#if hold}<span class="held" data-testid="storage-hold"><StatusDot status="warn" label={hold} /></span>{/if}

  {#if sitePage.problems.locations}
    <p class="st-problem">{sitePage.problems.locations}</p>
  {:else if !storage}
    <p class="st-empty">Reading…</p>
  {:else if !storage.locations.length && !draft}
    <p class="st-empty" data-testid="storage-empty">No storage yet. Add the church's Google Drive, S3 storage, a NAS or a folder.</p>
  {:else if storage.locations.length}
    <ul class="locations">
      {#each storage.locations as l (l.id)}
        {@const st = testing === l.id ? { status: "ok" as const, text: "Testing…" } : stateLine(l, now)}
        <li data-testid="storage-location">
          <span class="st-two st-grow">
            <span class="st-strong">{l.name}</span>
            <span class="st-meta">{remoteLine(l.remote)}</span>
            <span class="state {st.status}"><StatusDot status={st.status} label={st.text} pulse={testing === l.id} /></span>
          </span>
          <Button size="sm" variant="ghost" onclick={() => test(l.id)} disabled={!!testing}>Test</Button>
          <Button size="sm" variant="ghost" onclick={() => edit(l)}>Change…</Button>
          <Button size="sm" variant="ghost" onclick={() => remove(l)} disabled={busy || l.usedBy.length > 0} title={l.usedBy.length ? `In use: ${l.usedBy.join(", ")}` : undefined}>Remove</Button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if draft}
    <div class="form" data-testid="storage-form">
      <h3>{of ? `Change “${of.name}”` : "New storage"}</h3>
      {#if !of}
        <div class="st-row"><Segmented label="Kind of storage" size="sm" options={KINDS} value={draft.remote.kind} onchange={(v) => draft && (draft.remote.kind = v)} /></div>
      {/if}
      <div class="f">
        <label for="sl-name">Name</label>
        <div class="st-two"><input id="sl-name" type="text" class="wide" placeholder="Church Google Drive" bind:value={draft.name} />{#if err("name")}<span class="err">{err("name")}</span>{/if}</div>
      </div>
      {#if draft.remote.kind === "s3"}
        <div class="f"><label for="sl-provider">Provider</label><span class="st-row"><Select id="sl-provider" options={S3_PROVIDERS} value={draft.remote.provider} onchange={(v) => draft && (draft.remote.provider = v)} /></span></div>
        <div class="f">
          <label for="sl-endpoint">Address</label>
          <div class="st-two">
            <input id="sl-endpoint" type="text" class="wide st-mono" placeholder="Empty: the provider's own" bind:value={draft.remote.endpoint} />
            <span class="st-meta">For Backblaze, Wasabi, R2 or your own MinIO: the S3 address they give.</span>
          </div>
        </div>
        <div class="f"><label for="sl-region">Region</label><input id="sl-region" type="text" class="narrow st-mono" placeholder="us-east-1" bind:value={draft.remote.region} /></div>
        <div class="f">
          <label for="sl-bucket">Bucket</label>
          <div class="st-two"><input id="sl-bucket" type="text" class="wide st-mono" bind:value={draft.remote.bucket} />{#if err("bucket")}<span class="err">{err("bucket")}</span>{/if}</div>
        </div>
        <div class="f">
          <label for="sl-key">Access key</label>
          <div class="st-two">
            <input id="sl-key" type="text" autocomplete="off" class="wide st-mono" placeholder={typed ? "" : `set: ${of?.remote.accessKey ?? ""} (type to replace)`} bind:value={draft.remote.accessKey} />
            {#if err("accessKey")}<span class="err">{err("accessKey")}</span>{/if}
          </div>
        </div>
        <div class="f">
          <label for="sl-secret">Secret key</label>
          <div class="st-two">
            <input id="sl-secret" type="password" autocomplete="off" class="wide" placeholder={typed ? "" : "set (type to replace)"} bind:value={draft.remote.secretKey} />
            <span class="st-meta">Never shown again once saved. Give the key access to this bucket only.</span>
            {#if err("secretKey")}<span class="err">{err("secretKey")}</span>{/if}
          </div>
        </div>
      {:else if draft.remote.kind === "smb"}
        <div class="f">
          <label for="sl-host">Server</label>
          <div class="st-two"><input id="sl-host" type="text" class="wide st-mono" placeholder="nas.local or 192.0.2.10" bind:value={draft.remote.host} />{#if err("host")}<span class="err">{err("host")}</span>{/if}</div>
        </div>
        <div class="f">
          <label for="sl-share">Share</label>
          <div class="st-two"><input id="sl-share" type="text" class="wide st-mono" placeholder="Backup" bind:value={draft.remote.share} />{#if err("share")}<span class="err">{err("share")}</span>{/if}</div>
        </div>
        <div class="f">
          <label for="sl-user">User</label>
          <div class="st-two"><input id="sl-user" type="text" autocomplete="off" class="wide" placeholder="Empty: as a guest" bind:value={draft.remote.user} /></div>
        </div>
        <div class="f">
          <label for="sl-pass">Password</label>
          <div class="st-two">
            <input id="sl-pass" type="password" autocomplete="off" class="wide" placeholder={typed ? "" : "set (type to replace)"} bind:value={draft.remote.password} />
            <span class="st-meta">Never shown again once saved.</span>
            {#if err("password")}<span class="err">{err("password")}</span>{/if}
          </div>
        </div>
        <div class="f"><label for="sl-domain">Domain</label><input id="sl-domain" type="text" class="narrow" placeholder="Usually empty" bind:value={draft.remote.domain} /></div>
      {:else if draft.remote.kind === "folder"}
        <div class="f">
          <label for="sl-path">Folder</label>
          <div class="st-two">
            <input id="sl-path" type="text" class="wide st-mono" placeholder="/mnt/backup or D:\Backup" bind:value={draft.remote.path} />
            <span class="st-meta">On this server, and used by this server only. For a NAS every machine can reach, choose Network share. Make the folder first: a folder that isn't there is taken for a disk that was unplugged, and nothing is copied.</span>
            {#if err("path")}<span class="err">{err("path")}</span>{/if}
          </div>
        </div>
      {:else if draft.remote.kind === "rclone"}
        <div class="f">
          <label for="sl-conn">Connection</label>
          <div class="st-two">
            <input id="sl-conn" type="password" autocomplete="off" class="wide st-mono" placeholder={typed ? ":sftp,host=backup.example.org,user=church:backups" : "set (type to replace)"} bind:value={draft.remote.connection} />
            <span class="st-meta">An rclone connection string, for storage the other choices don't cover. It may hold a password: never shown again once saved.</span>
            {#if err("connection")}<span class="err">{err("connection")}</span>{/if}
          </div>
        </div>
      {/if}
      <div class="f">
        <label for="sl-speed">Speed cap</label>
        <div class="st-two">
          <span class="st-row"><input id="sl-speed" type="text" inputmode="decimal" class="num" placeholder="none" bind:value={draft.speed} /> Mbit/s</span>
          <span class="st-meta">For each machine. Leave room on the church's internet for streaming. Empty: no cap.</span>
          {#if err("speed")}<span class="err">{err("speed")}</span>{/if}
        </div>
      </div>
      {#if moving}
        <label class="moved"><input type="checkbox" bind:checked={draft.moved} /> This is another place, and “{of?.name}” is in use. I moved the files there, or they may stay behind: copies start over in the new place.</label>
      {/if}
      {#if driveSigning}
        <ol class="steps" data-testid="storage-drive-steps">
          <li class:done={!!driveUrl}>
            <span class="st-strong">{of ? "To sign in again, open Google's page" : "Open Google's page"}</span>
            <span class="st-meta">Sign in with the church's Google account and allow access. Vesper sees only the files it makes in the Drive.</span>
            <div class="st-row">
              <Button size="sm" variant={driveUrl || of ? "secondary" : "primary"} onclick={openGoogle} disabled={busy}>{busy && !driveUrl ? "Opening…" : driveUrl ? "Open it again" : "Open Google's page"}</Button>
              {#if driveUrl}<a class="st-meta" href={driveUrl} target="_blank" rel="noreferrer" data-testid="storage-drive-link">Didn't open? Use this link.</a>{/if}
            </div>
          </li>
          <li class:off={!driveUrl}>
            <span class="st-strong">Paste the address your browser ended on</span>
            <span class="st-meta">After you allow access, the browser goes to a page that doesn't load (it starts with http://127.0.0.1:53682/). Copy that whole address from the address bar and paste it here.</span>
            <div class="st-row">
              <input type="text" class="wide st-mono" aria-label="The address your browser ended on" placeholder="http://127.0.0.1:53682/?state=…&code=…" disabled={!driveUrl} bind:value={pasted} />
              <Button size="sm" variant="primary" onclick={finishGoogle} disabled={!driveUrl || !pastedOk || busy}>{busy && driveUrl ? "Signing in…" : "Finish sign-in"}</Button>
            </div>
            {#if pasted && !pastedOk}<span class="err">That isn't the address Google sends the browser to: it starts with http://127.0.0.1:53682/ and has code= in it.</span>{/if}
          </li>
        </ol>
      {/if}
      <div class="st-row">
        <span class="st-grow"></span>
        <Button size="sm" onclick={close} disabled={busy}>Cancel</Button>
        {#if of || !driveSigning}
          <Button size="sm" variant="primary" onclick={save} disabled={busy || (tried && !ready) || (moving && !draft.moved) || (!!of && !locationChanged(draft, of))}>{busy ? "Saving…" : of ? "Save" : "Add"}</Button>
        {/if}
      </div>
    </div>
  {/if}

  {#if storage?.locations.some((l) => l.remote.signInSet)}
    <div class="recovery" data-testid="storage-recovery">
      <div class="st-row">
        <span class="st-two st-grow">
          <span class="st-strong">Recovery file</span>
          <span class="st-meta">Every sign-in above in one encrypted file. If this server is lost, a new one uses it to reach the backup. Keep it somewhere else, and save it again after changing storage. Use the same passphrase as for the site's backups below, so a restore asks only once.</span>
        </span>
        {#if !recovering}<Button size="sm" onclick={() => (recovering = true)}>Save recovery file…</Button>{/if}
      </div>
      {#if recovering}
        <div class="st-row">
          <input type="password" autocomplete="new-password" aria-label="Passphrase" placeholder="Passphrase" bind:value={pass} />
          <input type="password" autocomplete="new-password" aria-label="Passphrase again" placeholder="Again" bind:value={again} />
          <Button size="sm" variant="primary" onclick={saveRecovery} disabled={busy || !pass || !!passProblem}>Save</Button>
          <Button size="sm" onclick={() => ((recovering = false), (pass = again = ""))}>Cancel</Button>
          {#if passProblem}<span class="err">{passProblem}</span>{/if}
        </div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .locations {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
  }
  .locations li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 9px 12px;
  }
  .locations li + li {
    border-top: 1px solid var(--line);
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-raised);
  }
  h3 {
    margin: 0;
    font-size: var(--fs);
  }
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
  .wide {
    width: min(460px, 100%);
  }
  .narrow {
    width: 160px;
  }
  .num {
    width: 80px;
  }
  .err {
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .moved {
    color: var(--live);
    line-height: 1.4;
  }
  .state.error {
    color: var(--danger-text);
  }
  .state.error :global(.label) {
    white-space: normal;
  }
  .held {
    color: var(--live);
  }
  .recovery {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .steps {
    margin: 0;
    padding-left: 22px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .steps li {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .steps li.off {
    opacity: 0.55;
  }
  .steps li.done > .st-strong::after {
    content: " ✓";
    color: var(--ok-text);
  }
</style>
