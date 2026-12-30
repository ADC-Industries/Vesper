<script lang="ts">
  // Cloud backup's "Media library in the cloud" card (admins only): for a server with a small
  // disk, the library is kept in one of the storage locations and only what is needed soon stays
  // on the server. The switch, where, how much disk to keep free, recordings; what is where and
  // on its way, problems in words. Turned off, the files come back first; the copies in the cloud
  // are deleted only when asked. After a restore from the backup: "This server replaces the old one".
  import { Button, Select, StatusDot, Switch, ICON_SIZE, ICON_STROKE } from "@vesper/ui";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { formatBytes, plural } from "../../format";
  import { useSite } from "../../site/host";
  import { FREE_MAX, FREE_MIN, draftOfLibrary, filesText, libraryBody, libraryChanged, libraryLine, libraryProblems, movingText, placeFixed, type LibraryDraft } from "./cloudLibrary";

  const { page: sitePage } = useSite();

  let c = $derived(sitePage.cloudLibrary);
  let draft = $state<LibraryDraft | null>(null);
  let busy = $state(false);

  // The draft again when the setting changes (here, or by another admin).
  let ofJson = "";
  $effect(() => {
    if (!c) return;
    const next = draftOfLibrary(c);
    const j = JSON.stringify([next, c.state]);
    if (j === ofJson && draft) return;
    ofJson = j;
    draft = next;
  });

  let line = $derived(c ? libraryLine(c) : null);
  let probs = $derived(draft ? libraryProblems(draft) : {});
  let dirty = $derived(!!c && !!draft && libraryChanged(draft, c));
  let choices = $derived([{ value: "", label: "Choose…" }, ...(sitePage.locations?.locations ?? []).map((l) => ({ value: l.id, label: l.name }))]);
  let place = $derived(sitePage.locations?.locations.find((l) => l.id === c?.location)?.name ?? "the cloud");
  let up = $derived(c ? movingText(c.up) : null);
  let down = $derived(c ? movingText(c.down) : null);

  async function run(what: () => Promise<unknown>) {
    busy = true;
    try {
      await what();
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (!c || !draft || Object.keys(probs).length) return;
    const body = libraryBody(draft);
    if (!draft.on && c.cloud.items) {
      const text = `${plural(c.cloud.items, "file")} (${formatBytes(c.cloud.bytes)}) come back to this server first. It has ${formatBytes(c.free ?? 0)} free. The copies in “${place}” stay until you delete them.`;
      if (!(await sitePage.confirm("Turn this off?", text, "Turn off"))) return;
    }
    await run(() => sitePage.cloudLibraryChange("Changing the media library in the cloud", (s) => s.putCloudLibrary(body)));
  }

  async function deleteCopies() {
    if (!c) return;
    const text = `The copies of ${plural(c.both.items, "file")} in “${place}” are deleted. The files on this server stay.`;
    if (!(await sitePage.confirm("Delete the copies in the cloud?", text, "Delete the copies"))) return;
    await run(() => sitePage.cloudLibraryChange("Deleting the copies", (s) => s.cloudLibraryDeleteCopies()));
  }

  async function takeOver() {
    const text = `Only do this when the old server is gone for good. If it still runs, it loses its files in “${place}”, because this server may delete them from now on. This can't be undone.`;
    if (!(await sitePage.confirm("Does this server replace the old one?", text, "Yes, it replaces the old one"))) return;
    await run(() => sitePage.cloudLibraryChange("Replacing the old server", (s) => s.cloudLibraryTakeOver()));
  }
</script>

<section class="st-card" aria-labelledby="cl-h" data-testid="cloud-library">
  <div class="st-row">
    <h2 id="cl-h">Media library in the cloud</h2>
    <span class="st-grow"></span>
    {#if line}<StatusDot status={line.status} label={line.text} />{/if}
  </div>
  <span class="st-meta">For a server with a small disk: the media library is kept in your storage, and this server keeps only what is needed soon. That is playlists of the next 14 days, playlists marked “Keep downloaded” or used in the last 14 days, and all media bins. Anything else comes back when it is used.</span>
  {#if sitePage.problems.cloudLibrary && !c}
    <span class="st-meta" data-testid="cloud-library-problem">{sitePage.problems.cloudLibrary}</span>
  {:else if !c || !draft}
    <span class="st-meta">Reading…</span>
  {:else}
    {#if c.takeOver}
      <div class="warn-box" role="status" data-testid="cloud-library-take-over">
        <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
        <span class="st-two st-grow">
          <span class="st-strong">This server was restored from another one's backup.</span>
          <span class="st-meta">It uses the old server's files in the cloud, and deletes none of them until you say that it replaces the old one.</span>
        </span>
        <Button size="sm" onclick={takeOver} disabled={busy}>This server replaces the old one…</Button>
      </div>
    {/if}
    {#each c.problems as p (p)}
      <div class="warn-box" role="status" data-testid="cloud-library-warning">
        <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
        <span>{p}</span>
      </div>
    {/each}

    {#if c.state !== "off"}
      <div class="places" data-testid="cloud-library-files">
        <div><span>Only on this server</span><strong>{filesText(c.here)}</strong></div>
        <div><span>On this server and in the cloud</span><strong>{filesText(c.both)}</strong></div>
        <div><span>Only in the cloud</span><strong>{filesText(c.cloud)}</strong></div>
        <div><span>Free on this server</span><strong>{c.free != null ? formatBytes(c.free) : "Not known"}</strong></div>
      </div>
      {#if c.paused}<div class="f"><span>Going up</span><span>Waiting: a service, a recording or a stream is on</span></div>
      {:else if up}<div class="f"><span>Going up</span><span data-testid="cloud-library-up">{up}</span></div>{/if}
      {#if down}<div class="f"><span>Coming back</span><span data-testid="cloud-library-down">{down}</span></div>{/if}
      {#if c.state === "on"}<span class="st-meta">Files on this server are in the nightly backup too, so they are stored twice until they are only in the cloud.</span>{/if}
    {/if}

    {#if c.state === "copiesLeft"}
      <div class="st-row">
        <span class="st-meta st-grow">Every file is on this server again.</span>
        <Button size="sm" onclick={deleteCopies} disabled={busy}>Delete the copies in the cloud…</Button>
      </div>
    {/if}

    <div class="f mid"><span>Media library</span><Switch label="Keep the media library in the cloud" showLabel disabled={c.state === "deleting"} checked={draft.on} onchange={(v) => draft && (draft.on = v)} /></div>
    {#if draft.on}
      <div class="f">
        <span>Where</span>
        <span class="st-two">
          <span class="st-row"><Select label="Where the library goes" options={choices} disabled={placeFixed(c)} value={draft.location} onchange={(v) => draft && (draft.location = v)} /></span>
          {#if placeFixed(c)}<span class="st-meta">To choose another, turn this off and delete the copies first.</span>
          {:else}<span class="st-meta">A folder on this server's own disk saves no space.</span>{/if}
          {#if probs.location}<span class="err">{probs.location}</span>{/if}
        </span>
      </div>
      <div class="f">
        <label for="cl-free">Keep free</label>
        <span class="st-two">
          <span class="st-row"><input id="cl-free" type="number" class="num" min={FREE_MIN} max={FREE_MAX} bind:value={draft.keepFreeGb} /> GB on this server</span>
          <span class="st-meta">Files leave this server only while less than this is free, the longest unused first, and only once their copy has been checked.</span>
          {#if probs.keepFreeGb}<span class="err">{probs.keepFreeGb}</span>{/if}
        </span>
      </div>
      <div class="f mid"><span>Recordings</span><Switch label="Recordings of the sound desk too" showLabel checked={draft.recordings} onchange={(v) => draft && (draft.recordings = v)} /></div>
    {/if}
    <div class="st-row">
      <span class="st-meta st-grow">Nothing is sent during a service, a recording or a stream.</span>
      <Button size="sm" variant="primary" onclick={save} disabled={!dirty || busy || Object.keys(probs).length > 0}>{busy ? "Saving…" : "Save media library"}</Button>
    </div>
  {/if}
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
    width: 90px;
  }
  .err {
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .places {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 8px;
  }
  .places > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
  }
  .places span {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .places strong {
    color: var(--text-strong);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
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
</style>
