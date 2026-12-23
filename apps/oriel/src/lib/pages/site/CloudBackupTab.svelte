<script lang="ts">
  // Site ▸ Cloud backup (the site's server only; admins only): IDN's Site Manager copies the
  // site's backups, the media library and recordings each night, inside the hours set and at
  // the speed cap, to Google Drive (a two-step sign-in: Google's page, then the address the
  // browser ended on pasted back), S3 storage, a folder or any rclone remote. Each machine
  // copies what it holds into a folder of its own; the status lists them with their last and
  // next copy, warnings and the "nothing to copy" note; copies failing now (red) or late (amber)
  // on their job, their machine and in one banner at the top. "Test my backup" reads every copy
  // back without restoring it and reports what is missing, different or unreadable. Sign-ins
  // are write-only. When the backup program (rclone, shipped with the server) is missing, the
  // page says so first.
  import { Button, Segmented, Select, StatusDot, Switch, ICON_SIZE, ICON_STROKE } from "@vesper/ui";
  import CircleAlert from "lucide-svelte/icons/circle-alert";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { onDestroy } from "svelte";
  import { useSite } from "../../site/host";
  import {
    HOLD_BACK_DEFAULT,
    OVERDUE_DAYS_MAX,
    S3_PROVIDERS,
    alertBanner,
    bodyOf,
    changed,
    draftOf,
    freshDraft,
    hourText,
    hoursLine,
    jobLine,
    jobName,
    machineLine,
    nextLine,
    overall,
    pastFailure,
    pastedLooksRight,
    problems,
    remoteLine,
    removedMachines,
    rotateAdvice,
    signInBanner,
    verifyCopy,
    verifyHeadline,
    verifyRunningText,
    verifyTarget,
    warnings,
    WHERE,
    type CloudDraft,
  } from "./cloudBackup";

  const { page: sitePage } = useSite();

  let cb = $derived(sitePage.cloudBackup);
  let you = $derived(sitePage.status?.you);
  let isAdmin = $derived(you?.role === "admin");
  let canUnlock = $derived(!!you && !isAdmin && (you.access === "operatorPcs" || you.access === "users"));

  // The draft, made again when the settings change (saved here, or by another admin).
  let draft = $state<CloudDraft | null>(null);
  let draftOfJson = "";
  $effect(() => {
    const s = cb?.settings;
    if (!s) return;
    const j = JSON.stringify(s);
    if (j !== draftOfJson || !draft) {
      draft = s.remote.kind === "none" ? { ...freshDraft(), on: s.on } : draftOf(s);
      draftOfJson = j;
    }
  });

  // The status moves on its own (copies running, machines answering): read again every 5 s.
  const poll = setInterval(() => {
    if (sitePage.cloudBackup) void sitePage.loadCloudBackup();
  }, 5000);
  onDestroy(() => clearInterval(poll));
  let now = $state(Date.now());
  $effect(() => {
    if (sitePage.cloudBackup) now = Date.now();
  });

  let mode = $derived(overall(cb));
  let probs = $derived(draft && cb ? problems(draft, cb.settings) : {});
  let dirty = $derived(!!draft && !!cb && changed(draft, cb.settings));
  let warns = $derived(warnings(cb));
  let removed = $derived(cb && cb.settings.remote.kind !== "none" ? removedMachines(sitePage.events) : []);
  let banner = $derived(alertBanner(cb));
  let signIn = $derived(signInBanner(cb));
  let saving = $state(false);
  let starting = $state(false);

  // "Test my backup": the check running (from the server's state) and the last report.
  let testing = $state(false);
  let verifyRun = $derived(cb?.verify.running ?? null);
  let report = $derived(cb?.verify.last ?? null);
  let canTest = $derived(!!cb && cb.program.installed && cb.settings.remote.kind !== "none");
  let head = $derived(report ? verifyHeadline(report, now) : null);
  let reportCopies = $derived(report ? report.results.map((r) => ({ key: r.folder, ...verifyCopy(r) })) : []);

  // Google Drive's sign-in: step 1 opens Google's page, step 2 takes the address back.
  let driveUrl = $state<string | null>(null);
  let pasted = $state("");
  let driveBusy = $state(false);
  let pastedOk = $derived(pastedLooksRight(pasted));

  const HOURS = Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: hourText(h) }));

  async function save() {
    if (!draft || !cb || Object.keys(probs).length || !dirty) return;
    saving = true;
    try {
      await sitePage.saveCloudBackup(bodyOf(draft, cb.settings));
    } finally {
      saving = false;
    }
  }
  function revert() {
    if (cb) draft = cb.settings.remote.kind === "none" ? freshDraft() : draftOf(cb.settings);
  }
  async function backUpNow() {
    starting = true;
    try {
      await sitePage.cloudBackupNow();
    } finally {
      starting = false;
    }
  }
  async function testBackup(machine?: string) {
    testing = true;
    try {
      await sitePage.cloudBackupVerify(machine);
    } finally {
      testing = false;
    }
  }
  async function openGoogle() {
    driveBusy = true;
    try {
      const url = await sitePage.cloudDriveStart();
      if (url) {
        driveUrl = url;
        pasted = "";
        window.open(url, "_blank", "noopener,noreferrer");
      }
    } finally {
      driveBusy = false;
    }
  }
  async function finishGoogle() {
    if (!pastedOk) return;
    driveBusy = true;
    try {
      if (await sitePage.cloudDriveFinish(pasted)) {
        driveUrl = null;
        pasted = "";
      }
    } finally {
      driveBusy = false;
    }
  }
  async function unlock() {
    if (await sitePage.unlockFor()) void sitePage.loadCloudBackup();
  }
</script>

<div class="st-head">
  <h1>Cloud backup</h1>
  <span class="sub">The site's backups, media library and recordings copied off site each night</span>
</div>

{#if !isAdmin && (sitePage.problems.cloudBackup || !cb)}
  <div class="st-row readonly" data-testid="cloud-admin-only">
    <span class="st-note">Only an admin can see and change cloud backup: it holds the sign-in to your storage.</span>
    {#if canUnlock}<Button size="sm" onclick={unlock}>{you?.access === "users" ? "Sign in…" : "Unlock admin…"}</Button>{/if}
  </div>
{:else if sitePage.problems.cloudBackup}
  <p class="st-problem" data-testid="cloud-problem">{sitePage.problems.cloudBackup}</p>
{:else if !cb || !draft}
  <p class="st-empty">Reading…</p>
{:else}
  {#if banner}
    <div class="alert-box {banner.status}" role="alert" data-testid="cloud-alert">
      {#if banner.status === "error"}<CircleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />{:else}<TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />{/if}
      <span class="st-two">
        <span class="st-strong">{banner.title}</span>
        <span class="st-meta">{banner.detail}</span>
      </span>
    </div>
  {/if}

  {#if signIn}
    <div class="alert-box error" role="alert" data-testid="cloud-sign-in-error">
      <CircleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
      <span class="st-two">
        <span class="st-strong">{signIn.title}</span>
        <span class="st-meta">{signIn.detail}</span>
      </span>
    </div>
  {/if}

  {#if mode === "missing"}
    <div class="warn-box" role="status" data-testid="cloud-missing">
      <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
      <span class="st-two">
        <span class="st-strong">The backup program isn't installed on this server.</span>
        <span class="st-meta">Cloud backup runs rclone, which comes with Vesper's server package. Install or repair the server package (the same version), then come back. {cb.program.problem ? `(${cb.program.problem})` : ""}</span>
      </span>
    </div>
  {/if}

  {#if removed.length}
    <div class="warn-box" role="status" data-testid="cloud-rotate">
      <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
      <span class="st-two">
        <span class="st-strong">{removed.join(", ")} {removed.length === 1 ? "was" : "were"} removed from the site.</span>
        <span class="st-meta">Every machine that backs up holds the storage's sign-in. {rotateAdvice(cb.settings.remote)}</span>
      </span>
    </div>
  {/if}

  <section class="st-card" aria-labelledby="cb-status-h" data-testid="cloud-status">
    <div class="st-row">
      <h2 id="cb-status-h">Status</h2>
      <span class="st-grow"></span>
      <Button size="sm" variant="primary" onclick={backUpNow} disabled={starting || mode !== "on" || dirty} title={dirty ? "Save the changes first" : undefined}>{starting ? "Starting…" : "Back up now"}</Button>
    </div>
    <div class="f"><span>Backup</span>
      <span data-testid="cloud-state">
        {#if mode === "missing"}<StatusDot status="error" label="Backup program missing" />
        {:else if mode === "unset"}<StatusDot status="off" label="Not set up: choose where copies go below" />
        {:else if mode === "off"}<StatusDot status="off" label="Off" />
        {:else if cb.program.running}<StatusDot status="ok" pulse label="Copying now" />
        {:else}<StatusDot status="ok" label="On" />{/if}
      </span>
    </div>
    {#if cb.settings.remote.kind !== "none"}
      <div class="f"><span>Where</span><span data-testid="cloud-where">{remoteLine(cb.settings.remote)}{cb.settings.folder ? ` · in “${cb.settings.folder}”` : ""}</span></div>
      <div class="f"><span>When</span><span>{hoursLine(cb.settings.fromHour, cb.settings.toHour)}{cb.nowAt ? ` · last “Back up now” ${new Date(cb.nowAt * 1000).toLocaleString()}` : ""}</span></div>
    {/if}
    {#each warns as w (w.machine + w.job)}
      <div class="warn-box" role="status" data-testid="cloud-warning">
        <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
        <span class="st-two"><span class="st-strong">{w.machine} · {w.job}</span><span class="st-meta">{w.text}</span></span>
      </div>
    {/each}
    <div class="st-table-wrap">
      <table class="st" data-testid="cloud-machines">
        <thead><tr><th>Machine</th><th>What</th><th>Last copy</th><th>Next</th></tr></thead>
        <tbody>
          {#each cb.machines as m (m.fingerprint || "here")}
            {@const ml = machineLine(m)}
            {@const target = verifyTarget(m)}
            <tr class="machine" data-testid="cloud-machine">
              <td><span class="st-strong">{m.name}</span>{#if m.folder}<span class="st-meta"> · folder “{m.folder}”</span>{/if}</td>
              <td colspan="2"><span class="state {ml.status}"><StatusDot status={ml.status} label={ml.text} /></span></td>
              <td>
                {#if target && canTest && m.jobs.some((j) => j.lastOk)}
                  <Button size="sm" variant="ghost" onclick={() => testBackup(target)} disabled={testing || !!verifyRun} title="Read this machine's copies back, as “Test my backup” does">Test this copy</Button>
                {/if}
              </td>
            </tr>
            {#each m.jobs as j (j.name)}
              {@const jl = jobLine(j, now)}
              {@const past = pastFailure(j)}
              <tr data-testid="cloud-job">
                <td class="job">{jobName(j.name)}</td>
                <td>{j.folder ? j.folder : ""}</td>
                <td>
                  <span class="st-two">
                    <span class="state {jl.status}"><StatusDot status={jl.status} label={jl.text} /></span>
                    {#if past}<span class="past" data-testid="cloud-past-failure">{past}</span>{/if}
                  </span>
                </td>
                <td>{nextLine(j, cb.settings, now)}</td>
              </tr>
            {/each}
          {/each}
        </tbody>
      </table>
    </div>
    <span class="st-meta">Copies are plain files, readable without Vesper: <span class="st-mono">folder/job/machine/current</span>. Files deleted or replaced here are kept in <span class="st-mono">…/removed/date</span> for {cb.settings.keepDays} days.</span>
  </section>

  <section class="st-card" aria-labelledby="cb-test-h" data-testid="cloud-test">
    <div class="st-row">
      <h2 id="cb-test-h">Test my backup</h2>
      <span class="st-grow"></span>
      <Button size="sm" onclick={() => testBackup()} disabled={!canTest || testing || !!verifyRun} title={canTest ? undefined : "Set where copies go first"}>{verifyRun ? "Checking…" : testing ? "Starting…" : "Test my backup"}</Button>
    </div>
    <span class="st-meta">Reads every copy back from the storage, without restoring anything, to show it could be restored; every byte is read at the speed cap, so it can take as long as downloading it all.</span>
    {#if verifyRun}
      <div class="f"><span>Now</span>
        <span class="st-two" data-testid="cloud-test-running">
          <StatusDot status="ok" pulse label={verifyRunningText(verifyRun)} />
          <span class="st-meta">{verifyRun.copy ? `Reading “${verifyRun.copy}” · ` : ""}started {new Date(verifyRun.started * 1000).toLocaleString()}</span>
        </span>
      </div>
    {/if}
    {#if report && head}
      <div class="report" data-testid="cloud-test-report">
        <div class="headline {head.status}">
          <StatusDot status={head.status} />
          <span class="st-two"><span class="st-strong">{head.text}</span>{#if head.detail}<span class="st-meta">{head.detail}</span>{/if}</span>
        </div>
        {#if reportCopies.length}
          <ul class="copies">
            {#each reportCopies as c (c.key)}
              <li data-testid="cloud-test-copy">
                <span class="copy-line"><StatusDot status={c.status} /><span class="st-strong">{c.title}</span><span class="state {c.status}">{c.text}</span></span>
                {#each c.lists as l (l.label)}
                  <details open={c.status !== "ok"}>
                    <summary>{l.label}: {l.count} {l.count === 1 ? "file" : "files"}</summary>
                    <ul class="paths st-mono" data-testid="cloud-test-paths">
                      {#each l.paths as p, i (i)}<li>{p}</li>{/each}
                      {#if l.more}<li class="more">and {l.more} more</li>{/if}
                    </ul>
                  </details>
                {/each}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {:else if !verifyRun}
      <span class="st-meta" data-testid="cloud-test-never">Not tested yet.</span>
    {/if}
  </section>

  <section class="st-card" aria-labelledby="cb-where-h" data-testid="cloud-where-card">
    <div class="st-row">
      <h2 id="cb-where-h">Where copies go</h2>
      <span class="st-grow"></span>
      <Segmented label="Where copies go" size="sm" options={WHERE} value={draft.where} onchange={(v) => draft && (draft.where = v)} />
    </div>
    {#if draft.where === "drive"}
      {#if cb.settings.remote.kind === "drive" && !driveUrl}
        <div class="f"><span>Google Drive</span><span class="st-two"><StatusDot status="ok" label="Signed in" /><span class="st-meta">Vesper sees only the files it made in the Drive.</span></span></div>
        <div class="st-row"><Button size="sm" onclick={openGoogle} disabled={driveBusy}>Sign in again…</Button></div>
      {:else}
        <ol class="steps" data-testid="cloud-drive-steps">
          <li class:done={!!driveUrl}>
            <span class="st-strong">Open Google's page</span>
            <span class="st-meta">Sign in with the church's Google account and allow access. Vesper sees only the files it makes in the Drive.</span>
            <div class="st-row">
              <Button size="sm" variant={driveUrl ? "secondary" : "primary"} onclick={openGoogle} disabled={driveBusy}>{driveBusy && !driveUrl ? "Opening…" : driveUrl ? "Open it again" : "Open Google's page"}</Button>
              {#if driveUrl}<a class="st-meta" href={driveUrl} target="_blank" rel="noreferrer" data-testid="cloud-drive-link">Didn't open? Use this link.</a>{/if}
            </div>
          </li>
          <li class:off={!driveUrl}>
            <span class="st-strong">Paste the address your browser ended on</span>
            <span class="st-meta">After you allow access, the browser goes to a page that doesn't load (it starts with http://127.0.0.1:53682/). Copy that whole address from the address bar and paste it here.</span>
            <div class="st-row">
              <input type="text" class="wide st-mono" aria-label="The address your browser ended on" placeholder="http://127.0.0.1:53682/?state=…&code=…" disabled={!driveUrl} bind:value={pasted} />
              <Button size="sm" variant="primary" onclick={finishGoogle} disabled={!driveUrl || !pastedOk || driveBusy}>{driveBusy && driveUrl ? "Signing in…" : "Finish sign-in"}</Button>
            </div>
            {#if pasted && !pastedOk}<span class="err">That isn't the address Google sends the browser to: it starts with http://127.0.0.1:53682/ and has code= in it.</span>{/if}
          </li>
        </ol>
        {#if probs.where}<span class="err">{probs.where}</span>{/if}
      {/if}
    {:else if draft.where === "s3"}
      <div class="f">
        <label for="cb-provider">Provider</label>
        <Select id="cb-provider" options={S3_PROVIDERS} value={draft.s3.provider} onchange={(v) => draft && (draft.s3.provider = v)} />
      </div>
      <div class="f">
        <label for="cb-endpoint">Address</label>
        <div class="st-two">
          <input id="cb-endpoint" type="text" class="wide st-mono" placeholder="Empty: the provider's own" bind:value={draft.s3.endpoint} />
          <span class="st-meta">For Backblaze, Wasabi, R2 or your own MinIO: the S3 address they give.</span>
        </div>
      </div>
      <div class="f"><label for="cb-region">Region</label><input id="cb-region" type="text" class="narrow st-mono" placeholder="us-east-1" bind:value={draft.s3.region} /></div>
      <div class="f">
        <label for="cb-bucket">Bucket</label>
        <div class="st-two"><input id="cb-bucket" type="text" class="wide st-mono" bind:value={draft.s3.bucket} />{#if probs.bucket}<span class="err">{probs.bucket}</span>{/if}</div>
      </div>
      <div class="f">
        <label for="cb-key">Access key</label>
        <div class="st-two">
          <input id="cb-key" type="text" autocomplete="off" class="wide st-mono" placeholder={cb.settings.remote.kind === "s3" && cb.settings.remote.accessKey ? `set: ${cb.settings.remote.accessKey} (type to replace)` : ""} bind:value={draft.s3.accessKey} />
          {#if probs.accessKey}<span class="err">{probs.accessKey}</span>{/if}
        </div>
      </div>
      <div class="f">
        <label for="cb-secret">Secret key</label>
        <div class="st-two">
          <input id="cb-secret" type="password" autocomplete="off" class="wide" placeholder={cb.settings.remote.kind === "s3" ? "set (type to replace)" : ""} bind:value={draft.s3.secretKey} />
          <span class="st-meta">Never shown again once saved. Give the key access to this bucket only.</span>
          {#if probs.secretKey}<span class="err">{probs.secretKey}</span>{/if}
        </div>
      </div>
    {:else if draft.where === "folder"}
      <div class="f">
        <label for="cb-path">Folder</label>
        <div class="st-two">
          <input id="cb-path" type="text" class="wide st-mono" placeholder="/mnt/backup or \\nas\backup" bind:value={draft.path} />
          <span class="st-meta">A folder on this server or a share mounted on it (another building on the same network). Machines copy their own files there too, so it must be reachable from each. Make the folder first: a folder that isn't there is taken for a disk that was unplugged, and nothing is copied.</span>
          {#if probs.path}<span class="err">{probs.path}</span>{/if}
        </div>
      </div>
    {:else}
      <div class="f">
        <label for="cb-conn">Connection</label>
        <div class="st-two">
          <input id="cb-conn" type="password" autocomplete="off" class="wide st-mono" placeholder={cb.settings.remote.kind === "rclone" ? "set (type to replace)" : ":sftp,host=backup.example.org,user=church:backups"} bind:value={draft.connection} />
          <span class="st-meta">An rclone connection string, for storage the other choices don't cover. It may hold a password: never shown again once saved.</span>
          {#if probs.connection}<span class="err">{probs.connection}</span>{/if}
        </div>
      </div>
    {/if}
    <div class="f">
      <label for="cb-folder">Folder in it</label>
      <div class="st-two">
        <input id="cb-folder" type="text" class="wide" placeholder="Empty: its top" bind:value={draft.folder} />
        <span class="st-meta">Everything goes under this folder.</span>
      </div>
    </div>
  </section>

  <section class="st-card" aria-labelledby="cb-what-h" data-testid="cloud-what">
    <h2 id="cb-what-h">What and when</h2>
    <div class="f mid"><span>Back up</span>
      <span class="st-two">
        <Switch label="Site backups (the site's settings and machines)" showLabel checked={draft.site} onchange={(v) => draft && (draft.site = v)} />
        <Switch label="Media library" showLabel checked={draft.library} onchange={(v) => draft && (draft.library = v)} />
        <Switch label="Recordings" showLabel checked={draft.recordings} onchange={(v) => draft && (draft.recordings = v)} />
        <Switch label="Program settings (Cantor | Live, Transept, displays)" showLabel checked={draft.programSettings} onchange={(v) => draft && (draft.programSettings = v)} />
        {#if draft.programSettings}<span class="st-meta" data-testid="cloud-settings-warning">These daily copies can hold stream keys and other sign-ins. Choose storage only trusted people can open.</span>{/if}
        {#if probs.what}<span class="err">{probs.what}</span>{/if}
      </span>
    </div>
    <div class="f mid">
      <span>Hours</span>
      <span class="st-row">
        From <Select label="From" options={HOURS} value={String(draft.fromHour)} onchange={(v) => draft && (draft.fromHour = Number(v))} />
        to <Select label="To" options={HOURS} value={String(draft.toHour)} onchange={(v) => draft && (draft.toHour = Number(v))} />
        <span class="st-meta">{draft.fromHour === draft.toHour ? "the same hour: any time of day" : "the server's time; a copy not done by then goes on the next night"}</span>
      </span>
    </div>
    <div class="f">
      <label for="cb-speed">Speed cap</label>
      <div class="st-two">
        <span class="st-row"><input id="cb-speed" type="text" inputmode="decimal" class="num" placeholder="none" bind:value={draft.speed} /> Mbit/s</span>
        <span class="st-meta">Leave room on the church's upload for streaming. Empty: no cap.</span>
        {#if probs.speed}<span class="err">{probs.speed}</span>{/if}
      </div>
    </div>
    <div class="f">
      <label for="cb-keep">Keep removed files</label>
      <div class="st-two">
        <span class="st-row"><input id="cb-keep" type="number" class="num" min="0" max="3650" bind:value={draft.keepDays} /> days</span>
        {#if probs.keepDays}<span class="err">{probs.keepDays}</span>{/if}
      </div>
    </div>
    <div class="f">
      <label for="cb-overdue">Late copies</label>
      <div class="st-two">
        <span class="st-row">Warn me when a copy hasn't finished for <input id="cb-overdue" type="number" class="num" min="0" max={OVERDUE_DAYS_MAX} bind:value={draft.overdueDays} /> days</span>
        <span class="st-meta">0: don't warn. A late or failing copy shows here and on the Site page's Cloud backup tab.</span>
        {#if probs.overdueDays}<span class="err">{probs.overdueDays}</span>{/if}
      </div>
    </div>
    <div class="f">
      <label for="cb-hold">Missing files</label>
      <div class="st-two">
        <span class="st-row">Hold a copy back when more than <input id="cb-hold" type="number" class="num" min="0" max="100" bind:value={draft.holdBackPercent} /> % of its files are gone at once</span>
        <span class="st-meta">A disk that isn't plugged in looks like everything was deleted: the copy is held back so the cloud keeps your files. After deleting a lot on purpose, raise this for one night, then set it back to {HOLD_BACK_DEFAULT} %.</span>
        {#if probs.holdBackPercent}<span class="err">{probs.holdBackPercent}</span>{/if}
      </div>
    </div>
    <div class="f mid"><span>Backup</span><Switch label="Back up each night" showLabel checked={draft.on} onchange={(v) => draft && (draft.on = v)} /></div>
  </section>

  <div class="apply" data-testid="cloud-apply">
    <span class="st-meta grow">{draft.where === "drive" && cb.settings.remote.kind !== "drive" ? "Sign in to Google above first; the rest is saved with it." : "Saved at once; machines get the new plan within a minute."}</span>
    {#if Object.keys(probs).length && dirty}<span class="err">Fix what's marked first.</span>{/if}
    <Button size="sm" onclick={revert} disabled={!dirty || saving}>Revert</Button>
    <Button size="sm" variant="primary" onclick={save} disabled={!dirty || saving || Object.keys(probs).length > 0}>{saving ? "Saving…" : "Save"}</Button>
  </div>
{/if}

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
  .alert-box {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 12px;
    border-radius: var(--r-card);
    color: var(--text-strong);
    line-height: 1.4;
  }
  .alert-box.error {
    border: 1px solid var(--danger);
    background: var(--danger-soft);
  }
  .alert-box.warn {
    border: 1px solid var(--live);
    background: var(--live-soft);
  }
  .alert-box :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .alert-box.error :global(svg) {
    color: var(--danger);
  }
  .alert-box.warn :global(svg) {
    color: var(--live);
  }
  .state.error {
    color: var(--danger-text);
  }
  .state.warn {
    color: var(--live);
  }
  /* A failure's reason can be long: it wraps instead of squeezing the other columns. */
  .state.error :global(.label),
  .state.warn :global(.label) {
    white-space: normal;
  }
  .past {
    color: var(--text-label);
    font-size: var(--fs-xs);
  }
  .report {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .headline {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .headline.error .st-strong {
    color: var(--danger-text);
  }
  .copies {
    list-style: none;
    margin: 0;
    padding: 0 0 0 16px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .copy-line {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  details {
    margin: 4px 0 0 16px;
    font-size: var(--fs-sm);
  }
  summary {
    cursor: pointer;
    color: var(--text-label);
  }
  .paths {
    margin: 4px 0 0;
    padding: 6px 10px;
    list-style: none;
    max-height: 140px;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    font-size: var(--fs-xs);
  }
  .paths .more {
    color: var(--text-label);
    font-style: italic;
  }
  .readonly {
    padding: 8px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
  }
  tr.machine td {
    padding-top: 10px;
  }
  td.job {
    padding-left: 22px;
    color: var(--text-label);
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
</style>
