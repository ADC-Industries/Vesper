<script lang="ts">
  // Settings ▸ Campuses: sharing media between campuses. Campus sync is a switch, off by default
  // (owner, 2026-12-17): while it is off only what this box keeps is shown. The shared place (none, or a folder both
  // campuses' Codex boxes reach), this campus's name, which files the Codex box keeps, and per
  // collection how its media are shared and whether they're kept ready on the boxes; the shared
  // collections' state; collections other campuses share, to take as a new collection or into an
  // existing one. Anyone sees it; saving and taking are the admins' (the server asks). On a show
  // box: where it is set.
  import { onMount } from "svelte";
  import type { LibrarySharingSettings, SharingMode } from "$protocol";
  import { Button, Select, Switch } from "@vesper/ui";
  import { campuses } from "../../state/campuses.svelte";
  import { libraryPage } from "../../state/library.svelte";
  import { KEEP_CHOICES, MODE_CHOICES, SYNC_MAX_MB_MOST, entryOf, limitText, offeredBy, parseLimit, playlistsMode, sameSharing, sharedLine, statusOf, withEntry } from "./campuses";

  onMount(() => campuses.watch());

  let st = $derived(campuses.sharing);
  let edit = $state<LibrarySharingSettings | null>(null);
  $effect(() => {
    if (st && !edit) edit = structuredClone($state.snapshot(st.settings)) as LibrarySharingSettings;
  });
  let dirty = $derived(!!edit && !!st && !sameSharing(edit, st.settings));
  let placeKind = $derived(edit?.place.kind ?? "none");
  let path = $state("");
  $effect(() => {
    if (edit?.place.kind === "folder" && !path) path = edit.place.path;
  });
  const PLACES = [
    { value: "none", label: "Nothing is shared" },
    { value: "folder", label: "A shared folder" },
  ];
  function setPlace(kind: string) {
    if (!edit) return;
    edit.place = kind === "folder" ? { kind: "folder", path } : { kind: "none" };
  }
  function setPath(v: string) {
    path = v;
    if (edit && edit.place.kind === "folder") edit.place = { kind: "folder", path: v };
  }
  function setLimit(v: string) {
    const mb = parseLimit(v);
    if (edit && mb !== null) edit.syncMaxMb = mb;
  }
  let collections = $derived(libraryPage.collections);
  let shared = $derived(st?.shared ?? []);
  function setMode(collection: string, mode: SharingMode) {
    if (edit) edit = withEntry(edit, { ...entryOf(edit, collection), mode });
  }
  function setPlaylists(collection: string, playlists: SharingMode) {
    if (edit) edit = withEntry(edit, { ...entryOf(edit, collection), playlists });
  }
  function setReady(collection: string, keepReady: boolean) {
    if (edit) edit = withEntry(edit, { ...entryOf(edit, collection), keepReady });
  }
  /** Existing collections an offered one can be taken into (not shared yet). */
  let free = $derived(collections.filter((c) => (st ? entryOf(st.settings, c.collection.id).mode === "notShared" : false)));
  /** Campus sync as the page shows it (the switch, before it is saved too). */
  let on = $derived(!!edit?.enabled);
  let into = $state<Record<string, string>>({});
  async function save() {
    if (edit && (await campuses.save(edit))) edit = null;
  }
  async function take(set: string, collection: string | null) {
    if (await campuses.attach(collection ? { set, collection, mode: "take" } : { set, mode: "take" })) edit = null;
  }
</script>

{#if campuses.elsewhere}
  <section class="card"><span class="meta">Sharing with other campuses is set on {campuses.elsewhere}, where the media library is.</span></section>
{:else if !st || !edit}
  <section class="card"><span class="meta">{campuses.error ?? "Loading…"}</span></section>
{:else}
  <section class="card" data-testid="campuses-sync">
    <div class="head">
      <h2>Campus sync</h2>
      <Switch label="Campus sync" checked={edit.enabled} onchange={(v: boolean) => edit && (edit.enabled = v)} />
      <span class="meta">{edit.enabled ? "On" : "Off"}</span>
    </div>
    <p class="meta">Off: nothing is synced with other campuses by itself; things are sent by hand (Send to, Open from). On: the collections you choose below sync their songs, themes, bins and media files with other campuses through a shared place, and their playlists too where you choose.</p>
    {#if on}
      <div class="head" data-testid="campuses-accept-deletes">
        <Switch label="Accept deletes made everywhere at other campuses" showLabel checked={edit.acceptDeletesEverywhere} onchange={(v: boolean) => edit && (edit.acceptDeletesEverywhere = v)} />
      </div>
      <p class="meta">When another campus deletes something at all synced locations, it goes to this campus's Recently deleted; anything in use here is kept.</p>
    {/if}
  </section>

  <section class="card" data-testid="campuses-place">
    <div class="head">
      <h2>{on ? "Shared place" : "Files on this box"}</h2>
      {#if on}{#if st.connected}<span class="pill ok">Connected</span>{:else if st.settings.place.kind === "folder"}<span class="pill">Not connected</span>{/if}{/if}
    </div>
    {#if on}<p class="meta">Campuses share a collection's songs, themes, bins and media files through a place both reach: a network share both Codex boxes mount, or a folder a sync tool keeps the same at both.</p>{/if}
    <div class="grid">
      {#if on}
      <label for="campus-place">Shared place</label>
      <Select id="campus-place" options={PLACES} value={placeKind} onchange={setPlace} />
      {#if placeKind === "folder"}
        <label for="campus-path">Folder</label>
        <input id="campus-path" type="text" placeholder="/mnt/campus-share" value={path} oninput={(e) => setPath(e.currentTarget.value)} spellcheck="false" />
      {/if}
      <label for="campus-name">This campus</label>
      <input id="campus-name" type="text" placeholder="this server's name" bind:value={edit.campusName} maxlength="100" />
      {/if}
      <label for="campus-keep">Files on this box</label>
      <Select id="campus-keep" options={KEEP_CHOICES} bind:value={edit.keepFiles} />
      {#if on}
      <label for="campus-max">Size limit</label>
      <span class="limit">
        <input id="campus-max" type="number" min="0" max={SYNC_MAX_MB_MOST} step="1" value={edit.syncMaxMb} oninput={(e) => setLimit(e.currentTarget.value)} />
        <span class="meta">MB · {limitText(edit.syncMaxMb)}</span>
      </span>
      {/if}
    </div>
    {#if on}<p class="meta">Files bigger than the limit aren't copied by themselves: other campuses list them as “fetch on request” and copy one when someone fetches or pins it. 1024 MB is 1 GB; 0 means no limit. Recordings and the files in the media library's Exports folder always stay at the campus that made them.</p>{/if}
    <p class="meta">
      {edit.keepFiles === "all"
        ? on
          ? "Every file is kept on the Codex box, other campuses' too."
          : "Every file is kept on the Codex box."
        : "Files not on this box stay listed and are copied when kept ready or fetched. When the disk needs room, files nobody keeps ready are let go of (they stay listed)."}
    </p>
    {#if on && st.problem}<span class="err">{st.problem}</span>{/if}
  </section>

  <section class="card" data-testid="campuses-collections">
    <div class="head"><h2>Collections</h2></div>
    <p class="meta">"Keep ready" copies the media a collection's playlists and bins use to every box ahead of time; nothing is copied while it plays.</p>
    {#if on}<p class="meta">Playlists are shared separately from songs and media: each collection's playlists have a setting of their own, so a campus can share its songs and keep its own service order.</p>{/if}
    <div class="rows">
      {#each collections as c (c.collection.id)}
        {@const e = entryOf(edit, c.collection.id)}
        {@const s = statusOf(shared, c.collection.id)}
        <div class="crow" data-testid="campuses-collection">
          <span class="cname" title={c.collection.name}>{c.collection.name}</span>
          {#if on}
            <Select options={MODE_CHOICES} value={e.mode} onchange={(v) => setMode(c.collection.id, v as SharingMode)} label={`How ${c.collection.name} is shared`} />
          {:else}
            <span></span>
          {/if}
          <Switch label="Keep ready" showLabel checked={e.keepReady} onchange={(v: boolean) => setReady(c.collection.id, v)} />
          {#if on && s.own}
            <span class="meta state">{sharedLine(s.own)}</span>
            {#each s.own.errors as err (err)}<span class="err state">{err}</span>{/each}
          {/if}
          {#if on}
            <span class="cname sub" title={`${c.collection.name} · Playlists`}>{c.collection.name} · Playlists</span>
            <Select options={MODE_CHOICES} value={playlistsMode(e)} onchange={(v) => setPlaylists(c.collection.id, v as SharingMode)} label={`How ${c.collection.name}'s playlists are shared`} />
            <span></span>
            {#if s.playlists}
              <span class="meta state">{sharedLine(s.playlists)}</span>
              {#each s.playlists.errors as err (err)}<span class="err state">{err}</span>{/each}
            {/if}
          {/if}
        </div>
      {/each}
    </div>
    <div class="row">
      <Button size="sm" variant="primary" disabled={!dirty || campuses.busy} onclick={save}>Save</Button>
      {#if dirty}<Button size="sm" onclick={() => (edit = null)}>Cancel</Button>{/if}
    </div>
  </section>

  {#if on}
  <section class="card" data-testid="campuses-available">
    <div class="head"><h2>From other campuses</h2></div>
    {#if !st.settings.enabled}
      <span class="meta">Save to turn campus sync on.</span>
    {:else if !st.connected}
      <span class="meta">Set a shared place to see what other campuses share.</span>
    {:else if !st.available.length}
      <span class="meta">No other campus shares a collection you don't take yet.</span>
    {:else}
      {#each st.available as a (a.set)}
        <div class="arow">
          <span class="cname">{a.name}</span>
          <span class="meta">{offeredBy(a.campuses)}</span>
          <Button size="sm" disabled={campuses.busy} onclick={() => take(a.set, null)}>Take as a new collection</Button>
          {#if free.length}
            <Select options={[{ value: "", label: "Into a collection…" }, ...free.map((c) => ({ value: c.collection.id, label: c.collection.name ?? "" }))]} value={into[a.set] ?? ""} onchange={(v) => (into = { ...into, [a.set]: v })} label={`Take ${a.name} into a collection`} />
            <Button size="sm" disabled={campuses.busy || !into[a.set]} onclick={() => take(a.set, into[a.set] ?? null)}>Take</Button>
          {/if}
        </div>
      {/each}
    {/if}
  </section>
  {/if}
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  .grid {
    display: grid;
    grid-template-columns: 140px minmax(0, 420px);
    gap: 8px 14px;
    align-items: center;
  }
  .grid > label {
    color: var(--text-label);
  }
  .limit {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .limit input {
    width: 110px;
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .crow {
    display: grid;
    grid-template-columns: minmax(120px, 220px) 220px auto;
    gap: 4px 14px;
    align-items: center;
  }
  .crow .state {
    grid-column: 2 / -1;
  }
  .crow + .crow {
    padding-top: 6px;
    border-top: 1px solid var(--line);
  }
  .cname.sub {
    padding-left: 14px;
    font-weight: 400;
    color: var(--text-2);
  }
  .arow {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .cname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .row {
    display: flex;
    gap: 8px;
  }
  .meta {
    color: var(--text-meta);
  }
  p.meta {
    margin: 0;
    line-height: 1.45;
  }
  .err {
    color: var(--live);
  }
  .pill {
    padding: 1px 8px;
    border-radius: var(--r-pill);
    background: var(--live-soft);
    color: var(--live);
    font-size: var(--fs-xs);
    font-weight: 700;
  }
  .pill.ok {
    background: var(--ok-soft, var(--surface-raised));
    color: var(--ok, var(--text));
  }
</style>
