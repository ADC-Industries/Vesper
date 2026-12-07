<script lang="ts">
  // Oriel menu ▸ Export ▸ Back Up Codex…, File / Export ▸ Package Playlist… and Import ▸ Codex
  // Export File…: a collection or a playlist with its media in one file, made on the Codex box
  // and downloaded; or such a file checked (every file's SHA-256), previewed and imported into a
  // new collection or an existing one (state/packages, server/packages).
  import Download from "lucide-svelte/icons/download";
  import FileUp from "lucide-svelte/icons/file-up";
  import Info from "lucide-svelte/icons/info";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog, Field, Select } from "@vesper/ui";
  import { bytesText, classCounts, classCountsText, importedSummary, PACKAGE_ENDINGS, packageRuleText, previewGroups, previewSummary } from "../server/packages";
  import CollisionPanel from "./CollisionPanel.svelte";
  import { NEW_COLLECTION, packages as p } from "../state/packages.svelte";

  let input = $state<HTMLInputElement | null>(null);
  let dragging = $state(false);
  const accept = PACKAGE_ENDINGS.map((e) => `.${e}`).join(",");

  let mode = $derived(p.mode);
  let title = $derived(mode?.kind === "import" ? "Import Codex Export File" : mode?.kind === "playlist" ? "Package Playlist" : "Back Up Codex");
  let targets = $derived([
    { value: NEW_COLLECTION, label: "A new collection" },
    ...p.collections.map((c) => ({ value: c.collection.id, label: c.collection.name ?? "" })),
  ]);
  let counts = $derived(p.preview ? classCounts(p.preview.items) : null);
  /** Why this user may not do what the dialog is for (the Codex's package settings), or null. */
  let refused = $derived(mode?.kind === "import" ? p.refusal("import") : mode?.kind === "collection" ? p.refusal("backup") : null);

  function picked(files: FileList | null | undefined) {
    void p.choose(files?.[0] ?? null);
  }

  function drop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    picked(e.dataTransfer?.files);
  }

  const LABEL = { new: "new", identical: "already there", conflict: "different here", sameName: "name used here", updated: "changed there", editedHere: "edited here", deletedHere: "deleted here" } as const;
</script>

<Dialog {title} onclose={() => p.close()} width={640}>
  {#if mode?.kind === "import"}
    {#if p.result}
      <div class="col" data-testid="package-result">
        <p class="summary"><strong>Imported.</strong> {importedSummary(p.result)}</p>
        {#if (p.result.mergedLibraries ?? []).length}
          <p class="note">Presentations went into the libraries this collection had already: {(p.result.mergedLibraries ?? []).join(", ")}.</p>
        {/if}
        {#if p.result.skipped.length}
          <p class="warn"><TriangleAlert size={14} /> <span>Left out:</span></p>
          <ul class="skipped">
            {#each p.result.skipped as s (s.id)}<li><strong>{s.name || s.id}</strong>: {s.reason}</li>{/each}
          </ul>
        {/if}
        {#if (p.result.tidied ?? []).length}
          <p class="note">Imported with some actions changed:</p>
          <ul class="skipped">
            {#each p.result.tidied ?? [] as s (s.id)}<li><strong>{s.name || s.id}</strong>: {s.reason}</li>{/each}
          </ul>
        {/if}
      </div>
    {:else if !p.preview}
      <div class="col">
        <button
          type="button"
          class="drop"
          class:dragging
          disabled={p.busy || !!refused}
          onclick={() => input?.click()}
          ondragover={(e) => {
            e.preventDefault();
            dragging = true;
          }}
          ondragleave={() => (dragging = false)}
          ondrop={drop}
        >
          <FileUp size={28} strokeWidth={1.5} />
          {#if p.busy && p.file}
            <span class="fname">{p.file.name}</span>
            <span class="meta">Sending and checking… ({bytesText(p.file.size)})</span>
          {:else}
            <span class="fname">Choose a Codex export file…</span>
            <span class="meta">.vespercollection or .vesperplaylist, or drop it here</span>
          {/if}
        </button>
        <input bind:this={input} type="file" {accept} hidden onchange={(e) => picked(e.currentTarget.files)} />
        <p class="hint">
          <Info size={14} />
          <span>Every file in it is checked before anything is imported. Nothing changes until you choose Import. {packageRuleText(p.rules)}</span>
        </p>
        {#if refused}<p class="warn" data-testid="package-refused"><TriangleAlert size={14} /> <span>{refused}.</span></p>{/if}
      </div>
    {:else}
      {@const pv = p.preview}
      <div class="col" data-testid="package-preview">
        <p class="summary">{previewSummary(pv)}</p>
        {#if (pv.manifest.missing ?? []).length}
          <p class="warn">
            <TriangleAlert size={14} />
            <span>{(pv.manifest.missing ?? []).length} media file{(pv.manifest.missing ?? []).length === 1 ? " wasn't" : "s weren't"} on the box it came from: they show as missing until relinked.</span>
          </p>
        {/if}
        <div class="fields">
          <Field label="Import into" for="pkg-target">
            <Select id="pkg-target" options={targets} bind:value={p.target} onchange={() => void p.compare()} />
          </Field>
          {#if p.target === NEW_COLLECTION}
            <Field label="Collection name" for="pkg-name"><input id="pkg-name" bind:value={p.name} /></Field>
          {/if}
        </div>
        {#if p.target !== NEW_COLLECTION && counts}
          <p class="note" data-testid="package-counts">
            {classCountsText(counts)}.
            {#if pv.sameCollection === p.target}This is the collection the file came from.{/if}
          </p>
          {#if p.collisions}
            <CollisionPanel state={p.collisions} mode="import" onchange={(s) => (p.collisions = s)} />
          {/if}
        {/if}
        <div class="groups">
          {#each previewGroups(pv.items) as g (g.kind)}
            <section>
              <h4>{g.label} <span class="n">{g.items.length}</span></h4>
              <ul>
                {#each g.items.slice(0, 40) as it (it.id)}
                  <li>
                    <span class="name">{it.name || "Untitled"}</span>
                    {#if p.target !== NEW_COLLECTION}<span class="cmp {it.class}">{LABEL[it.class]}</span>{/if}
                  </li>
                {/each}
                {#if g.items.length > 40}<li class="more">and {g.items.length - 40} more</li>{/if}
              </ul>
            </section>
          {/each}
        </div>
      </div>
    {/if}
  {:else if mode}
    <div class="col">
      {#if p.info}
        <p class="summary" data-testid="package-made">
          <strong>{p.info.fileName}</strong> · {bytesText(p.info.size)} · {p.info.manifest.documents.length} items, {p.info.manifest.media.length} media files
        </p>
        {#if (p.info.manifest.missing ?? []).length}
          <p class="warn">
            <TriangleAlert size={14} />
            <span>{(p.info.manifest.missing ?? []).length} media file{(p.info.manifest.missing ?? []).length === 1 ? " isn't" : "s aren't"} on the Codex box and {(p.info.manifest.missing ?? []).length === 1 ? "isn't" : "aren't"} in it.</span>
          </p>
        {/if}
        <p class="note">The file waits on the server for an hour.</p>
      {:else if mode.kind === "playlist"}
        <p class="summary">
          {#if mode.name}The playlist <strong>“{mode.name}”</strong>{:else}The open playlist{/if}
          with its presentations, their libraries and themes, and the media they use, in one file (.vesperplaylist) to take to another Vesper.
        </p>
      {:else}
        <p class="summary">
          The whole collection this Vesper shows, its presentations, playlists, themes and media, in one file (.vespercollection): a backup to keep,
          or to move to another Vesper. Large media libraries make large files.
        </p>
        <p class="hint" data-testid="package-rule"><Info size={14} /> <span>Import it with Import ▸ Codex Export File… {packageRuleText(p.rules)}</span></p>
        {#if refused}<p class="warn" data-testid="package-refused"><TriangleAlert size={14} /> <span>{refused}.</span></p>{/if}
      {/if}
    </div>
  {/if}
  {#if p.problem}<p class="problem" role="alert"><TriangleAlert size={14} /> <span>{p.problem}</span></p>{/if}

  {#snippet footer()}
    {#if mode?.kind === "import"}
      {#if p.result}
        <Button variant="primary" onclick={() => p.close()}>Done</Button>
      {:else}
        <Button onclick={() => p.close()}>Cancel</Button>
        <Button variant="primary" disabled={!p.preview || p.busy || !p.ready} title={p.ready ? undefined : "Answer each conflict first"} onclick={() => void p.apply()}
          >{p.busy && p.preview ? "Importing…" : "Import"}</Button
        >
      {/if}
    {:else if p.info && p.url}
      <Button onclick={() => p.close()}>Close</Button>
      <a class="dl" href={p.url} download={p.info.fileName} data-testid="package-download"><Download size={15} /> Download</a>
    {:else}
      <Button onclick={() => p.close()}>Cancel</Button>
      <Button variant="primary" disabled={p.busy || !!refused || (mode?.kind === "playlist" && !mode.playlist)} title={refused ?? undefined} onclick={() => void p.make()}>
        {p.busy ? "Making the file…" : "Make File"}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .drop {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 22px 16px;
    border: 1.5px dashed var(--line-strong);
    border-radius: 10px;
    background: var(--surface-sunk);
    color: var(--text-2);
    cursor: pointer;
  }
  .drop:hover,
  .drop.dragging {
    border-color: var(--accent-ring);
  }
  .fname {
    font-weight: 600;
    color: var(--text);
  }
  .meta,
  .note {
    font-size: 12px;
    color: var(--text-meta);
    margin: 0;
  }
  .summary {
    margin: 0;
    color: var(--text);
  }
  .hint,
  .warn,
  .problem {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .warn {
    color: var(--warn);
  }
  .problem {
    color: var(--danger-text);
    margin-top: 10px;
  }
  .fields {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .groups {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 16px;
    max-height: 300px;
    overflow: auto;
  }
  .groups h4 {
    margin: 0 0 4px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-meta);
  }
  .groups .n {
    font-weight: 400;
  }
  .groups ul,
  .skipped {
    list-style: none;
    margin: 0;
    padding: 0;
    font-size: 13px;
  }
  .groups li {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 2px 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cmp {
    font-size: 11px;
    color: var(--text-meta);
    white-space: nowrap;
  }
  .cmp.new {
    color: var(--ok-text);
  }
  .cmp.conflict,
  .cmp.sameName {
    color: var(--warn);
  }
  .more {
    color: var(--text-meta);
  }
  .dl {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 14px;
    border-radius: 8px;
    background: var(--accent);
    color: var(--text-strong);
    text-decoration: none;
    font-weight: 600;
    font-size: 13px;
  }
</style>
