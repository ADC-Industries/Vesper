<script lang="ts">
  // Import ▸ ProPresenter Library… (desktop; state/ppImport, server/ppImport): ProPresenter's
  // data folder; the Codex (a card each, this Vesper first) and its collection; the items by
  // section with their ticks, counts and a search; with looks, masks or audio inputs ticked, the
  // Vesper they go to (a card each) and its screens matched to the library's, then their
  // conflicts (and the audio inputs' sound devices found there); the
  // package's progress with Cancel; each conflict asked (CollisionPanel); then the report (the
  // audio inputs that need a sound device first) with Save report….
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import ChevronRight from "lucide-svelte/icons/chevron-right";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import Info from "lucide-svelte/icons/info";
  import Loader from "lucide-svelte/icons/loader-circle";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Search from "lucide-svelte/icons/search";
  import Server from "lucide-svelte/icons/server";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog } from "@vesper/ui";
  import { classCounts, classCountsText } from "../server/packages";
  import {
    audienceScreens,
    countText,
    doubleMatches,
    filterItems,
    importable,
    inputDevicesText,
    libraryItems,
    noDeviceLine,
    pickedCount,
    progressFraction,
    progressText,
    PROGRAM,
    screensFor,
    setItem,
    setSection,
    stageScreens,
    tickState,
  } from "../server/ppImport";
  import { hostOf } from "../server/sendTo";
  import { NEW_COLLECTION, ppImport as s } from "../state/ppImport.svelte";
  import type { PpPickItem, PpPickSection } from "../tauri";
  import CollisionPanel from "./CollisionPanel.svelte";

  let open = $state<Record<string, boolean>>({ libraries: true });
  let counts = $derived(s.preview ? classCounts(s.preview.items) : null);
  let lookCounts = $derived(s.lookPreview ? classCounts(s.lookPreview.items) : null);
  let doubled = $derived(new Set(doubleMatches(s.matched)));
  let devicesText = $derived(s.lookDocs ? inputDevicesText(s.lookDocs.audioInputs?.length ?? 0, s.inputDevices.length, s.lookServer?.name ?? "this Vesper") : null);
  let noDevice = $derived(s.report ? noDeviceLine(s.report.noDevice.length) : null);
  let sections = $derived(s.scanned?.sections ?? []);
  let picked = $derived(s.scanned ? pickedCount(s.picks, s.scanned.sections) : 0);
  let title = $derived(s.scanned && s.step !== "source" && s.step !== "reading" ? `Import “${s.scanned.name}” from ProPresenter` : "Import a ProPresenter library");

  function check(node: HTMLInputElement, state: "all" | "some" | "none") {
    node.indeterminate = state === "some";
    return {
      update(st: "all" | "some" | "none") {
        node.indeterminate = st === "some";
      },
    };
  }

  const toggleItem = (sec: PpPickSection, it: PpPickItem, v: boolean) => (s.picks = setItem(s.picks, sec, it, v));
  const toggleSection = (sec: PpPickSection, v: boolean) => (s.picks = setSection(s.picks, sec, v, filterItems(sec, s.query)));
  const shown = (sec: PpPickSection) => filterItems(sec, s.query);
  const all = (sec: PpPickSection) => tickState(s.picks, shown(sec));
</script>

<Dialog {title} onclose={() => s.close()} width={720}>
  {#if s.step === "source" || s.step === "reading"}
    <div class="col">
      <p class="hint">
        <Info size={14} />
        <span>Oriel reads ProPresenter's data folder on this computer (nothing in it is changed), then sends what you choose, with the media it uses, to a Codex.</span>
      </p>
      <label class="field">
        <span>ProPresenter's data folder</span>
        <span class="row-in">
          <input aria-label="ProPresenter's data folder" bind:value={s.folder} placeholder="Documents\ProPresenter" disabled={s.step === "reading"} />
          <Button onclick={() => void s.browse()} disabled={s.step === "reading"}><FolderOpen size={14} /> Browse…</Button>
        </span>
      </label>
      {#if s.step === "reading"}
        <p class="note" data-testid="pp-reading"><Loader size={12} class="spin" /> Reading the library… (a large library takes a while)</p>
      {/if}
    </div>
  {:else if s.step === "target"}
    <div class="col">
      <p class="summary">Into which Codex?</p>
      <div class="cards" data-testid="pp-targets">
        {#each s.targets as t (t.id)}
          <button type="button" class="card" disabled={!t.online || s.busy} onclick={() => void s.pick(t)}>
            <Server size={20} strokeWidth={1.6} />
            <span class="name">{t.name}</span>
            <span class="meta">{t.here ? "Connected" : hostOf(t.baseUrl)}{t.site ? ` · ${t.site}` : ""}</span>
            <span class="state" class:on={t.online}><span class="dot"></span>{t.online ? "Online" : "Offline"}</span>
          </button>
        {/each}
      </div>
      <p class="note">
        {#if s.scanning}<Loader size={12} class="spin" /> Looking for the other Vespers this computer is paired with…{/if}
        <button type="button" class="link" disabled={s.scanning} onclick={() => void s.scan()}><RefreshCw size={12} /> Look again</button>
      </p>
    </div>
  {:else if s.step === "collection"}
    <div class="col">
      <p class="summary">Into which collection of <strong>{s.target?.name}</strong>?</p>
      <div class="list" role="radiogroup" aria-label="Collection" data-testid="pp-collections">
        {#each s.collections as c (c.collection.id)}
          <label class="row" class:sel={s.collection === c.collection.id}>
            <input type="radio" name="pp-col" value={c.collection.id} bind:group={s.collection} />
            <span class="name">{c.collection.name}</span>
            <span class="meta">{c.counts.presentations} presentations · {c.counts.playlists} playlists</span>
          </label>
        {/each}
        <label class="row" class:sel={s.collection === NEW_COLLECTION}>
          <input type="radio" name="pp-col" value={NEW_COLLECTION} bind:group={s.collection} />
          <span class="name">New collection…</span>
          {#if s.collection === NEW_COLLECTION}<input class="newname" aria-label="New collection's name" bind:value={s.newName} placeholder={s.scanned?.name ?? "Name"} />{/if}
        </label>
      </div>
    </div>
  {:else if s.step === "items" && s.scanned}
    <div class="col">
      <div class="bar-row">
        <p class="summary">{picked} item{picked === 1 ? "" : "s"} to import into <strong>{s.target?.name} ▸ {s.collectionName}</strong></p>
        <label class="search">
          <Search size={13} />
          <input aria-label="Search the items" placeholder="Search" bind:value={s.query} />
        </label>
      </div>
      {#if s.before}<p class="note"><Info size={12} /> This collection took a ProPresenter import before: the configuration isn't ticked (tick it to bring it over again).</p>{/if}
      <div class="sections" data-testid="pp-items">
        {#each sections as sec (sec.key)}
          {@const items = shown(sec)}
          {#if items.length || !s.query}
            <section class="sec" class:off={!!sec.unavailable}>
              <header>
                <button type="button" class="tw" aria-label={open[sec.key] ? `Collapse ${sec.label}` : `Expand ${sec.label}`} onclick={() => (open = { ...open, [sec.key]: !open[sec.key] })}>
                  {#if open[sec.key] || s.query}<ChevronDown size={14} />{:else}<ChevronRight size={14} />{/if}
                </button>
                <label class="head">
                  <input type="checkbox" disabled={!!sec.unavailable} checked={all(sec) === "all"} use:check={all(sec)} onchange={(e) => toggleSection(sec, e.currentTarget.checked)} />
                  <span class="label">{sec.label}</span>
                  {#if sec.server}<span class="tag to">To a Vesper</span>{:else if sec.config}<span class="tag">Configuration</span>{/if}
                </label>
                <span class="count">{sec.unavailable ? `${sec.items.length}` : countText(s.picks, sec)}</span>
              </header>
              {#if sec.unavailable}<p class="why">{sec.unavailable}</p>{/if}
              {#if (open[sec.key] || s.query) && !sec.unavailable}
                <ul>
                  {#each items as it (it.id)}
                    {@const lib = it.kind === "library"}
                    {@const st = lib ? tickState(s.picks, libraryItems(sec, it.id)) : s.picks.has(it.id) ? "all" : "none"}
                    <li class:lib class:inner={it.kind === "presentation" && !!it.group}>
                      <label>
                        <input type="checkbox" checked={st === "all"} use:check={st} onchange={(e) => toggleItem(sec, it, e.currentTarget.checked)} />
                        <span class="name">{it.name || "Untitled"}</span>
                        {#if lib}<span class="meta">{libraryItems(sec, it.id).length} presentations</span>{:else if it.group && it.kind !== "presentation"}<span class="meta">{it.group}</span>{/if}
                      </label>
                    </li>
                  {/each}
                </ul>
              {/if}
            </section>
          {/if}
        {/each}
      </div>
      {#if !importable(sections).length}<p class="note">Nothing in this library can be imported.</p>{/if}
    </div>
  {:else if s.step === "server"}
    <div class="col">
      <p class="summary">Which Vesper gets the {s.serverWhat.toLowerCase()}?</p>
      <p class="hint"><Info size={14} /> <span>Looks belong to each Vesper: their columns are its own screens. The themes and stage themes they use go into {s.target?.name} ▸ {s.collectionName} with the rest. Audio inputs too: each one gets that Vesper's sound device only when it has one of exactly the name ProPresenter used; pick the others' in Settings ▸ Audio.</span></p>
      <div class="cards" data-testid="pp-servers">
        {#each s.targets as t (t.id)}
          <button type="button" class="card" disabled={!t.online || s.busy} onclick={() => void s.pickServer(t)}>
            <Server size={20} strokeWidth={1.6} />
            <span class="name">{t.name}</span>
            <span class="meta">{t.here ? "Connected" : hostOf(t.baseUrl)}{t.site ? ` · ${t.site}` : ""}</span>
            <span class="state" class:on={t.online}><span class="dot"></span>{t.online ? "Online" : "Offline"}</span>
          </button>
        {/each}
      </div>
    </div>
  {:else if s.step === "screens"}
    <div class="col">
      <p class="summary">Match ProPresenter's screens to <strong>{s.lookServer?.name}</strong>'s</p>
      <p class="hint"><Info size={14} /> <span>Each look's column for a ProPresenter screen goes to the screen you choose; a stage screen's stage layout becomes each look's stage theme on the stage screen you choose. Only screens with the same name are chosen for you; a screen left “Not used” keeps no column.</span></p>
      <div class="match" role="table" aria-label="Screens" data-testid="pp-screens">
        <div class="mrow head" role="row"><span role="columnheader">ProPresenter screen</span><span role="columnheader">{s.lookServer?.name ?? "Vesper"} screen</span></div>
        {#each s.lookScreens as sc, i (sc.id)}
          {@const to = s.matched[sc.id] ?? null}
          {@const options = screensFor(sc, s.serverScreens)}
          {#if sc.stage && !s.lookScreens[i - 1]?.stage}
            <div class="mrow group" role="row"><span role="cell">Stage screens</span><span role="cell">Their stage theme on</span></div>
          {/if}
          <div class="mrow" role="row">
            <span class="pp" role="cell">{sc.name || "Untitled screen"}</span>
            <span role="cell">
              <select aria-label={`Screen for ${sc.name}`} value={to ?? ""} onchange={(e) => s.match(sc.id, e.currentTarget.value || null)}>
                <option value="">Not used</option>
                {#each options as t (t.id)}<option value={t.id}>{t.name || "Untitled screen"}</option>{/each}
              </select>
              {#if to && doubled.has(to)}<span class="warn"><TriangleAlert size={12} /> chosen twice: the first one's column is kept</span>{/if}
            </span>
          </div>
        {/each}
      </div>
      {#if s.lookScreens.some((x) => !x.stage) && !audienceScreens(s.serverScreens).length}<p class="note"><TriangleAlert size={12} /> {s.lookServer?.name} has no audience screens: the looks come without columns.</p>{/if}
      {#if s.lookScreens.some((x) => x.stage) && !stageScreens(s.serverScreens).length}<p class="note"><TriangleAlert size={12} /> {s.lookServer?.name} has no stage screens: the looks come without stage themes.</p>{/if}
    </div>
  {:else if s.step === "lookCollisions" && s.lookPreview && s.lookCollisions}
    <div class="col" data-testid="pp-look-collisions">
      <p class="summary">{s.serverWhat} onto <strong>{s.lookServer?.name}</strong>: {lookCounts ? classCountsText(lookCounts) : ""}.</p>
      {#if devicesText}<p class="note" data-testid="pp-input-devices">{devicesText}</p>{/if}
      <CollisionPanel state={s.lookCollisions} mode="import" suffix={`(${PROGRAM})`} onchange={(c) => (s.lookCollisions = c)} />
    </div>
  {:else if s.step === "lookApplying"}
    <div class="col" data-testid="pp-progress">
      <p class="summary">Writing the {s.serverWhat.toLowerCase()} on {s.lookServer?.name}…</p>
    </div>
  {:else if s.step === "sending" || s.step === "applying"}
    <div class="col" data-testid="pp-progress">
      {#if s.step === "applying" && s.settingLater}
        <p class="summary">Setting the looks' Theme rows and stage themes on {s.lookServer?.name}…</p>
      {:else if s.step === "applying"}
        <p class="summary">Importing into {s.target?.name} ▸ {s.collectionName}…</p>
      {:else}
        <p class="summary">{progressText(s.progress, s.target?.name ?? "the Codex")}</p>
        <div class="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progressFraction(s.progress) * 100)}>
          <span style:width={`${Math.round(progressFraction(s.progress) * 100)}%`}></span>
        </div>
      {/if}
    </div>
  {:else if s.step === "collisions" && s.preview && s.collisions}
    <div class="col" data-testid="pp-collisions">
      <p class="summary">Into <strong>{s.target?.name} ▸ {s.collectionName}</strong>: {counts ? classCountsText(counts, PROGRAM) : ""}.</p>
      {#if s.omitted}<p class="note">{s.omitted} media file{s.omitted === 1 ? " was" : "s were"} there already and {s.omitted === 1 ? "wasn't" : "weren't"} sent again.</p>{/if}
      {#if s.missing.length}<p class="note"><TriangleAlert size={12} /> {s.missing.length} media file{s.missing.length === 1 ? " isn't" : "s aren't"} on this computer: listed in the report.</p>{/if}
      <CollisionPanel state={s.collisions} mode="import" program={PROGRAM} onchange={(c) => (s.collisions = c)} />
    </div>
  {:else if s.step === "report" && s.report}
    <div class="col report" data-testid="pp-report">
      {#if noDevice}<p class="note device" data-testid="pp-no-device"><TriangleAlert size={12} /> {noDevice}</p>{/if}
      {#if s.report.counts.length}
        <p class="summary">Imported into <strong>{s.target?.name} ▸ {s.collectionName}</strong>.</p>
        <dl class="counts">
          {#each s.report.counts as c (c.label)}<dt>{c.label}</dt><dd>{c.n}</dd>{/each}
        </dl>
      {/if}
      {#if s.report.looks}
        <p class="summary">{s.serverWhat} onto <strong>{s.lookServer?.name}</strong>.</p>
        <dl class="counts">
          {#each s.report.looks as c (c.label)}<dt>{c.label}</dt><dd>{c.n}</dd>{/each}
        </dl>
      {/if}
      {#snippet group(title: string, lines: string[])}
        {#if lines.length}
          <details>
            <summary>{title} <span class="n">{lines.length}</span></summary>
            <ul>{#each lines.slice(0, 200) as l, i (i)}<li>{l}</li>{/each}</ul>
            {#if lines.length > 200}<p class="note">…and {lines.length - 200} more (Save report… lists them all).</p>{/if}
          </details>
        {/if}
      {/snippet}
      {@render group("Audio inputs without a sound device", s.report.noDevice)}
      {@render group("Changed in the looks on the way in", s.report.lookNotes)}
      {@render group("Media files not found", s.report.missing.map((m) => `${m.name}: ${m.reason}`))}
      {@render group("Fonts substituted", s.report.fonts.map((f) => `${f.family} → ${f.substitute}`))}
      {@render group("Files that couldn't be read", s.report.unreadable.map((f) => `${f.file}: ${f.error}`))}
      {@render group("Features with no Vesper equivalent", s.report.noEquivalent.map((f) => `${f.feature} (${f.n})`))}
      {@render group("Documents not imported", s.report.skipped.map((x) => `${x.name}: ${x.reason}`))}
      {@render group("Actions changed on the way in", s.report.tidied.map((x) => `${x.name}: ${x.reason}`))}
      {#if s.saved}<p class="note">Saved to {s.saved}.</p>{/if}
    </div>
  {/if}
  {#if s.problem}<p class="problem" role="alert"><TriangleAlert size={14} /> <span>{s.problem}</span></p>{/if}

  {#snippet footer()}
    {#if s.step === "source"}
      <Button onclick={() => s.close()}>Cancel</Button>
      <Button variant="primary" disabled={!s.folder.trim() || s.busy} onclick={() => void s.read()}>Read Library</Button>
    {:else if s.step === "reading"}
      <Button onclick={() => s.cancelRead()}>Cancel</Button>
    {:else if s.step === "target"}
      <Button onclick={() => s.close()}>Cancel</Button>
    {:else if s.step === "collection"}
      <Button onclick={() => s.backToTargets()}>Back</Button>
      <Button variant="primary" disabled={s.busy} onclick={() => void s.toItems()}>Next</Button>
    {:else if s.step === "items"}
      <Button onclick={() => s.backToCollection()}>Back</Button>
      <Button variant="primary" disabled={s.busy || picked === 0} onclick={() => void s.next()}>{s.hasServerPicks ? "Next" : "Import"}</Button>
    {:else if s.step === "server"}
      <Button onclick={() => s.backToItems()}>Back</Button>
    {:else if s.step === "screens"}
      <Button onclick={() => s.backToServer()}>Back</Button>
      <Button variant="primary" disabled={s.busy} onclick={() => void s.previewLooks()}>Next</Button>
    {:else if s.step === "lookCollisions"}
      <Button onclick={() => s.close()}>Cancel</Button>
      <Button variant="primary" disabled={s.busy || !s.looksReady} title={s.looksReady ? undefined : "Answer each conflict first"} onclick={() => void s.applyLooks()}>Import</Button>
    {:else if s.step === "sending"}
      <Button onclick={() => s.cancelSend()}>Cancel</Button>
    {:else if s.step === "collisions"}
      <Button onclick={() => s.close()}>Cancel</Button>
      <Button variant="primary" disabled={s.busy || !s.ready} title={s.ready ? undefined : "Answer each conflict first"} onclick={() => void s.apply()}>Import</Button>
    {:else if s.step === "report"}
      <Button onclick={() => void s.saveReport()}>Save Report…</Button>
      <Button variant="primary" onclick={() => s.close()}>Done</Button>
    {:else}
      <Button disabled>Cancel</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .hint,
  .problem {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .problem {
    color: var(--danger-text);
    margin-top: 10px;
  }
  .summary {
    margin: 0;
    color: var(--text);
  }
  .note {
    display: flex;
    gap: 6px;
    align-items: center;
    margin: 0;
    font-size: 12px;
    color: var(--text-meta);
  }
  .note.device {
    font-size: 13px;
    font-weight: 600;
    color: var(--warn-text, var(--text));
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
    color: var(--text-2);
  }
  .row-in {
    display: flex;
    gap: 8px;
  }
  .row-in input {
    flex: 1;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: 10px;
  }
  .card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    padding: 12px;
    border: 1px solid var(--line-strong);
    border-radius: 10px;
    background: var(--surface-raised, var(--surface-sunk));
    color: var(--text-2);
    text-align: left;
    cursor: pointer;
  }
  .card:hover:not(:disabled) {
    border-color: var(--accent-ring);
  }
  .card:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .name {
    font-weight: 600;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .meta {
    font-size: 12px;
    color: var(--text-meta);
  }
  .state {
    display: inline-flex;
    gap: 5px;
    align-items: center;
    font-size: 11px;
    color: var(--text-meta);
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-meta);
  }
  .state.on .dot {
    background: var(--ok-text);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 320px;
    overflow: auto;
  }
  .row {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: pointer;
  }
  .row.sel {
    border-color: var(--accent-ring);
  }
  .row .meta {
    margin-left: auto;
  }
  .newname {
    margin-left: auto;
    width: 220px;
  }
  .bar-row {
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
  }
  .search {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    color: var(--text-meta);
  }
  .search input {
    width: 200px;
  }
  .sections {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: min(52vh, 460px);
    overflow: auto;
    padding-right: 4px;
  }
  .sec {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px 8px;
  }
  .sec.off {
    opacity: 0.7;
  }
  .sec header {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .tw {
    background: none;
    border: 0;
    padding: 0;
    color: var(--text-meta);
    cursor: pointer;
    display: inline-flex;
  }
  .head {
    display: inline-flex;
    gap: 8px;
    align-items: center;
    flex: 1;
    cursor: pointer;
  }
  .label {
    font-weight: 600;
    color: var(--text);
  }
  .tag {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-meta);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 0 4px;
  }
  .count {
    font-size: 12px;
    color: var(--text-meta);
  }
  .tag.to {
    color: var(--accent-text, var(--accent));
    border-color: var(--accent-ring);
  }
  .match {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: 8px;
    max-height: min(46vh, 380px);
    overflow: auto;
  }
  .mrow {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr);
    gap: 12px;
    align-items: center;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
    font-size: 13px;
  }
  .mrow:first-child {
    border-top: 0;
  }
  .mrow.head {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-meta);
  }
  .mrow.group {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-meta);
    background: var(--surface-panel);
  }
  .mrow .pp {
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mrow select {
    width: 100%;
    max-width: 280px;
  }
  .warn {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    margin-left: 8px;
    font-size: 11px;
    color: var(--warn-text, var(--text-meta));
  }
  .why {
    margin: 4px 0 0 22px;
    font-size: 12px;
    color: var(--text-meta);
  }
  .sec ul {
    list-style: none;
    margin: 4px 0 0;
    padding: 0 0 0 22px;
  }
  .sec li label {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 2px 0;
    font-size: 13px;
    cursor: pointer;
  }
  .sec li .name {
    font-weight: 400;
  }
  .sec li.lib .name {
    font-weight: 600;
  }
  .sec li.inner {
    padding-left: 22px;
  }
  .sec li .meta {
    margin-left: auto;
  }
  .bar {
    height: 8px;
    border-radius: 4px;
    background: var(--surface-sunk);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .counts {
    display: grid;
    grid-template-columns: max-content max-content;
    gap: 4px 16px;
    margin: 0;
    font-size: 13px;
  }
  .counts dt {
    color: var(--text-2);
  }
  .counts dd {
    margin: 0;
    font-weight: 600;
    color: var(--text);
  }
  .report details {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px 10px;
    font-size: 13px;
  }
  .report details ul {
    margin: 6px 0 0;
    padding-left: 18px;
    max-height: 160px;
    overflow: auto;
    color: var(--text-2);
  }
  .report summary {
    cursor: pointer;
    color: var(--text);
  }
  .report .n {
    color: var(--text-meta);
  }
  .link {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent-text, var(--accent));
    cursor: pointer;
    font-size: 12px;
  }
  :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
