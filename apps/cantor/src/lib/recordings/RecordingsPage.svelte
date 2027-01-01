<script lang="ts">
  // Cantor Live's Recordings page: what Record records (the channels, every one on the desk by
  // default; the name), the recordings list (waveform, name, date, length, size, tracks, where
  // it is kept; rename; delete with a confirmation; "growing" while it records), and the
  // virtual soundcheck: a recording played in place of the stage (after a confirmation), its
  // transport and scrub bar over the waveform, the slow section loop (0.5–1.5×, pitch kept),
  // "keep live" per channel, and "Load the desk from this recording" (the desk as the recording
  // started saved as a snapshot, recalled only after a second confirmation). Markers (Cantor
  // Live 3): drawn on each waveform; while recording the latest ones under Record (the header's
  // Marker button or M drops one); in the soundcheck a list to rename, recolour, delete, add at
  // the playhead and go to (also by a click on a marker's flag on the scrub bar). Admins turn
  // the markers Vesper drops by itself on or off. Transcript opens a recording's transcript
  // (made when asked, TranscriptDialog). Sound operators and admins alike.
  import type { CantorRecording } from "$protocol";
  import Play from "lucide-svelte/icons/play";
  import Pause from "lucide-svelte/icons/pause";
  import Square from "lucide-svelte/icons/square";
  import Repeat from "lucide-svelte/icons/repeat";
  import Pencil from "lucide-svelte/icons/pencil";
  import Trash from "lucide-svelte/icons/trash-2";
  import Disc from "lucide-svelte/icons/disc-3";
  import History from "lucide-svelte/icons/history";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import Flag from "lucide-svelte/icons/flag";
  import FileText from "lucide-svelte/icons/file-text";
  import SkipBack from "lucide-svelte/icons/skip-back";
  import SkipForward from "lucide-svelte/icons/skip-forward";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import TranscriptDialog from "@vesper/ui/TranscriptDialog.svelte";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import RecordButton from "./RecordButton.svelte";
  import Waveform from "./Waveform.svelte";
  import { recorder } from "./recorder.svelte";
  import { hasTranscripts, transcriptBadge, transcriptBlocked, transcripts } from "./transcripts";
  import {
    LOOP_SPEEDS,
    MARKER_SWATCHES,
    clockNow,
    clockText,
    defaultSection,
    editBlocked,
    isLive,
    keepLive,
    markerAfter,
    markerBefore,
    markerByText,
    markerColor,
    placeText,
    sectionLoop,
    sizeText,
    snapshotFromRecording,
    snapshotNameFor,
    soundcheck,
    soundcheckAt,
    startedText,
    stopCommands,
    tracksText,
    transport,
  } from "./recordings";

  let rec = $derived(recorder.recording);
  let sc = $derived(recorder.soundcheck);
  let list = $derived(recorder.list);
  let channels = $derived(session.deskView?.channels ?? []);
  let chosen = $derived(recorder.chosen);
  let elapsed = $derived(rec ? clockNow(rec.position, session.deskReadAt, recorder.now) : 0);
  let scRec = $derived(sc ? (list?.recordings.find((r) => r.name === sc.name) ?? null) : null);
  let scAt = $derived(sc ? soundcheckAt(sc, session.deskReadAt, recorder.now) : 0);
  let recNow = $derived(rec ? (list?.recordings.find((r) => r.name === rec.name) ?? null) : null);
  let scMarkers = $derived(scRec?.markers ?? []);
  let colouring = $state<number | null>(null);
  const isAdmin = $derived(session.role === "admin");

  async function goTo(at: number) {
    await cmd(transport("locate", at));
  }
  async function addAtPlayhead() {
    if (!sc) return;
    await recorder.addMarkerAt(sc.name, scAt);
  }
  async function setAuto(on: boolean) {
    await cmd({ cmd: "auto_markers", body: { on } });
  }

  // The list: read when the page opens, and again when a recording starts or stops (on its
  // name alone: `rec` is a new object at every desk update while it records).
  let recName = $derived(rec?.name ?? null);
  $effect(() => {
    void recName;
    void recorder.refresh();
  });

  function toggleChannel(n: number, on: boolean) {
    const now = recorder.chosen;
    recorder.channels = on ? [...new Set([...now, n])].sort((a, b) => a - b) : now.filter((c) => c !== n);
  }

  // ---- The soundcheck ----
  let starting = $state<CantorRecording | null>(null);
  async function startSoundcheck(r: CantorRecording) {
    starting = null;
    await recorder.run(() => session.command([soundcheck(r.name)]));
  }
  const cmd = (...c: Parameters<typeof session.command>[0]) => recorder.run(() => session.command(c));

  let section = $state<{ from: number; to: number; speed: number } | null>(null);
  // The section shown: the desk's while it loops one, else the one being set up.
  let shownSection = $derived(sc?.section ?? section);
  function editSection() {
    if (!sc) return;
    section = { ...(sc.section ?? defaultSection(scAt, sc.seconds)), speed: sc.section?.speed ?? 0.75 };
  }
  async function applySection(on: boolean) {
    if (!on) {
      await cmd(sectionLoop(null));
      return;
    }
    if (!section) editSection();
    if (section) await cmd(sectionLoop(section));
  }

  // ---- Transcripts ----
  let reading = $state<CantorRecording | null>(null);
  const withTranscripts = $derived(hasTranscripts());
  $effect(() => (withTranscripts ? transcripts.follow() : undefined));
  // One made meanwhile: the list says so.
  let made = $derived(transcripts.status?.jobs.filter((j) => j.state === "done").length ?? 0);
  $effect(() => {
    if (made) void recorder.refresh();
  });

  // ---- Rename, delete, load the desk ----
  let renaming = $state<CantorRecording | null>(null);
  let newTitle = $state("");
  let deleting = $state<CantorRecording | null>(null);
  let loading = $state<CantorRecording | null>(null);
  let snapName = $state("");
  let saved = $state<string | null>(null);

  function openRename(r: CantorRecording) {
    renaming = r;
    newTitle = r.title;
  }
  async function doRename() {
    const r = renaming!;
    if (await recorder.rename(r.name, newTitle)) renaming = null;
  }
  async function doDelete() {
    const r = deleting!;
    deleting = null;
    if (await recorder.remove(r.name)) toasts.push("info", `“${r.title}” was deleted (it is in the media library's trash)`);
  }
  function openLoad(r: CantorRecording) {
    loading = r;
    snapName = snapshotNameFor(r.title, session.deskView?.snapshots ?? []);
  }
  async function doLoad() {
    const r = loading!;
    const name = snapName.trim();
    if (await recorder.run(() => session.command([snapshotFromRecording(r.name, name)]))) {
      loading = null;
      saved = name;
    }
  }
  async function recallSaved() {
    const name = saved!;
    saved = null;
    await cmd({ cmd: "snapshot_recall", body: { name } });
  }
</script>

<div class="page" data-testid="page-recordings">
  <div class="content">
    <section class="card record" data-testid="record-card">
      <div class="row">
        <h3>Record</h3>
        <span class="spacer"></span>
        {#if rec}
          <span class="live" data-testid="recording-now"><span class="dot"></span> Recording “{rec.name}” · {clockText(elapsed)} · {sizeText(rec.bytes)}</span>
        {/if}
        <RecordButton />
      </div>
      {#if rec?.error}<p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> {rec.error}</p>{/if}
      {#if rec}
        <div class="recmarkers" data-testid="rec-markers">
          <span class="label"><Flag size={12} aria-hidden="true" /> Markers</span>
          {#each (recNow?.markers ?? []).slice(-6) as m (m.id)}
            <span class="mchip" title={markerByText(m)}><span class="dotm" style:background={markerColor(m)}></span>{clockText(m.at)} {m.name}</span>
          {:else}
            <span class="meta">None yet: the Marker button in the header (or the M key) drops one now.</span>
          {/each}
        </div>
      {/if}
      {#if rec && rec.dropped > 0}<p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> {rec.dropped} blocks were lost: the disk can't keep up.</p>{/if}
      {#if rec && rec.lag >= 1}<p class="warnbox" data-testid="rec-lag"><TriangleAlert size={16} aria-hidden="true" /> The disk is {rec.lag.toFixed(1)} s behind the recording.</p>{/if}
      <div class="chosen">
        <span class="label">Channels</span>
        <button class="link" disabled={!!rec} onclick={() => (recorder.channels = null)}>Every channel on the desk</button>
        <button class="link" disabled={!!rec} onclick={() => (recorder.channels = [])}>None</button>
        <span class="meta">{chosen.length} of {channels.length} {recorder.channels === null ? "(every channel on the desk)" : ""}</span>
      </div>
      <div class="chips" role="group" aria-label="Channels to record">
        {#each channels as c (c.n)}
          <label class="chip" class:on={chosen.includes(c.n)} class:parked={c.parked} title={c.parked ? "Not on the desk" : c.source}>
            <input type="checkbox" checked={chosen.includes(c.n)} disabled={!!rec} onchange={(e) => toggleChannel(c.n, (e.currentTarget as HTMLInputElement).checked)} />
            <span class="n">{c.n}</span>
            {c.name}
          </label>
        {/each}
      </div>
      <div class="row">
        <label class="nm">
          <span class="label">Name</span>
          <input type="text" maxlength="100" placeholder="The date and time" bind:value={recorder.name} disabled={!!rec} />
        </label>
        <span class="meta">
          Each channel's input before any processing, a 32-bit float WAV per channel, into
          {list?.library ? "the media library (Recordings)" : `the desk's own folder on ${session.server?.name ?? "the server"}`}.
        </span>
      </div>
      <div class="row">
        <label class="auto" title={isAdmin ? "" : "An admin changes this"}>
          <input type="checkbox" checked={session.cantor?.autoMarkers ?? true} disabled={!isAdmin || recorder.busy} onchange={(e) => setAuto((e.currentTarget as HTMLInputElement).checked)} data-testid="auto-markers" />
          Drop markers by themselves as the show runs
        </label>
        <span class="meta">At each new song or presentation on the screens (“Song: title”), and at each playlist section such as “Sermon”. The titles stay on this server with the recording.</span>
      </div>
    </section>

    {#if sc}
      <section class="card soundcheck" data-testid="soundcheck-card">
        <div class="row">
          <h3><Disc size={14} aria-hidden="true" /> Soundcheck: {scRec?.title ?? sc.name}</h3>
          <span class="spacer"></span>
          <Button size="sm" variant="primary" onclick={() => cmd(soundcheck(null))}>End soundcheck</Button>
        </div>
        {#if sc.error}<p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> {sc.error}</p>{/if}
        <div class="transport">
          {#if sc.playing}
            <Button icon={Pause} iconOnly aria-label="Pause" onclick={() => cmd(transport("pause"))} />
          {:else}
            <Button icon={Play} iconOnly variant="primary" aria-label="Play" onclick={() => cmd(transport("play"))} data-testid="sc-play" />
          {/if}
          <Button icon={Square} iconOnly aria-label="Stop (back to the start)" onclick={() => cmd(...stopCommands())} />
          <Button icon={Repeat} iconOnly pressed={sc.loop} aria-label="Loop the whole recording" onclick={() => cmd(transport("loop", !sc.loop))} />
          <span class="clock" data-testid="sc-position">{clockText(scAt)} / {clockText(sc.seconds)}</span>
          {#if sc.section}<span class="tag">Section {clockText(sc.section.from)}–{clockText(sc.section.to)} at {sc.section.speed}×</span>{/if}
        </div>
        <Waveform
          recording={{ name: sc.name, seconds: sc.seconds, growing: false }}
          points={800}
          height={72}
          position={scAt}
          section={shownSection}
          onscrub={(s) => cmd(transport("locate", s))}
          label="Soundcheck position"
          markers={scMarkers}
          onmarker={(m) => goTo(m.at)}
        />
        <div class="markers" data-testid="sc-markers">
          <div class="row tight">
            <h4><Flag size={12} aria-hidden="true" /> Markers</h4>
            <Button size="sm" icon={SkipBack} iconOnly aria-label="Previous marker" disabled={!markerBefore(scMarkers, scAt)} onclick={() => goTo(markerBefore(scMarkers, scAt)!.at)} />
            <Button size="sm" icon={SkipForward} iconOnly aria-label="Next marker" disabled={!markerAfter(scMarkers, scAt)} onclick={() => goTo(markerAfter(scMarkers, scAt)!.at)} />
            <span class="spacer"></span>
            <Button size="sm" icon={Flag} onclick={addAtPlayhead} disabled={recorder.busy} data-testid="marker-add">Add at the playhead ({clockText(scAt)})</Button>
          </div>
          {#if scMarkers.length === 0}
            <p class="meta">No markers in this recording. Add one at the playhead; while recording, the Marker button (or M) drops one{isAdmin || session.cantor?.autoMarkers ? ", and Vesper drops one at each song or presentation" : ""}.</p>
          {:else}
            <ul class="mlist">
              {#each scMarkers as m (m.id)}
                <li class:here={Math.abs(scAt - m.at) < 0.5}>
                  <span class="swwrap">
                    <button class="swatch" style:background={markerColor(m)} aria-label={`Colour of ${m.name}`} onclick={() => (colouring = colouring === m.id ? null : m.id)}></button>
                    {#if colouring === m.id}
                      <span class="palette" role="group" aria-label="Colour">
                        {#each MARKER_SWATCHES as c (c)}
                          <button class="swatch" style:background={c} aria-label={`Colour ${c}`} onclick={() => { colouring = null; void recorder.editMarker(sc.name, m.id, { color: c }); }}></button>
                        {/each}
                        <button class="link" onclick={() => { colouring = null; void recorder.editMarker(sc.name, m.id, { color: "" }); }}>Default</button>
                      </span>
                    {/if}
                  </span>
                  <button class="clock link" title="Go there" onclick={() => goTo(m.at)}>{clockText(m.at)}</button>
                  <input
                    class="mname"
                    type="text"
                    maxlength="120"
                    value={m.name}
                    aria-label="Marker name"
                    onchange={(e) => recorder.editMarker(sc.name, m.id, { name: (e.currentTarget as HTMLInputElement).value })}
                  />
                  {#if m.kind}<span class="kind">{m.kind}</span>{/if}
                  <span class="meta by">{markerByText(m)}</span>
                  <Button size="sm" variant="ghost" icon={Trash} iconOnly aria-label={`Delete marker ${m.name}`} onclick={() => recorder.removeMarker(sc.name, m.id)} />
                </li>
              {/each}
            </ul>
          {/if}
        </div>
        <div class="loop">
          <span class="label">Slow section loop</span>
          {#if section || sc.section}
            {@const s = section ?? { ...sc.section!, speed: sc.section!.speed }}
            <label>From (s) <input type="number" min="0" max={sc.seconds} step="0.1" value={s.from.toFixed(1)} onchange={(e) => (section = { ...s, from: Number((e.currentTarget as HTMLInputElement).value) })} /></label>
            <Button size="sm" variant="ghost" onclick={() => (section = { ...s, from: Math.min(scAt, s.to) })}>From the playhead</Button>
            <label>To (s) <input type="number" min="0" max={sc.seconds} step="0.1" value={s.to.toFixed(1)} onchange={(e) => (section = { ...s, to: Number((e.currentTarget as HTMLInputElement).value) })} /></label>
            <Button size="sm" variant="ghost" onclick={() => (section = { ...s, to: Math.max(scAt, s.from) })}>To the playhead</Button>
            <label class="speed">
              Speed
              <input type="range" min={LOOP_SPEEDS.min} max={LOOP_SPEEDS.max} step="0.05" value={s.speed} oninput={(e) => (section = { ...s, speed: Number((e.currentTarget as HTMLInputElement).value) })} aria-label="Loop speed" />
              <span class="clock">{s.speed.toFixed(2)}×</span>
            </label>
            <Button size="sm" variant="primary" onclick={() => applySection(true)} data-testid="loop-apply">{sc.section ? "Change" : "Loop it"}</Button>
            {#if sc.section}<Button size="sm" onclick={() => { section = null; void applySection(false); }}>Let go</Button>{/if}
            <span class="meta">The pitch stays as it is.</span>
          {:else}
            <Button size="sm" onclick={editSection} data-testid="loop-setup">Loop a section…</Button>
            <span class="meta">Loop a passage at 0.5–1.5× speed, the pitch kept.</span>
          {/if}
        </div>
        <h4>Keep live</h4>
        <p class="meta">A channel kept live takes the stage again; the others play the recording.</p>
        <div class="chips" role="group" aria-label="Channels kept live">
          {#each scRec?.tracks ?? [] as t (t.channel)}
            <label class="chip" class:on={isLive(sc, t.channel)}>
              <input type="checkbox" checked={isLive(sc, t.channel)} onchange={(e) => cmd(keepLive(t.channel, (e.currentTarget as HTMLInputElement).checked))} />
              <span class="n">{t.channel}</span>
              {t.name}
            </label>
          {/each}
        </div>
      </section>
    {/if}

    <section class="card list" data-testid="recordings-list">
      <div class="row">
        <h3>Recordings</h3>
        <span class="spacer"></span>
        <span class="meta">{list?.library ? "In the media library: Recordings" : list ? "In the desk's own folder" : ""}</span>
      </div>
      {#if list?.problem}
        <p class="meta">{list.problem}</p>
      {:else if list && list.recordings.length === 0}
        <p class="meta empty">No recordings yet. Record a service or a rehearsal; it can then be played back through the desk to mix it with no one on stage.</p>
      {:else if list}
        <table>
          <thead>
            <tr>
              <th class="wavecol">Waveform</th>
              <th>Name</th>
              <th>Started</th>
              <th class="r">Length</th>
              <th class="r">Size</th>
              <th class="r">Tracks</th>
              <th>Kept in</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each list.recordings as r (r.name)}
              {@const blocked = editBlocked(r, sc?.name ?? null)}
              <tr class:playing={sc?.name === r.name} data-testid={`recording-${r.name}`}>
                <td class="wavecol"><Waveform recording={r} points={240} height={34} markers={r.markers} /></td>
                <td>
                  <div class="title">{r.title}{#if r.growing}<span class="growing">Recording…</span>{/if}</div>
                  {#if r.title !== r.name}<div class="meta">{r.name}</div>{/if}
                  {#if r.markers.length}
                    <div class="meta" title={r.markers.map((m) => `${clockText(m.at)} ${m.name}`).join("\n")}>
                      <Flag size={11} aria-hidden="true" /> {r.markers.length} {r.markers.length === 1 ? "marker" : "markers"}
                    </div>
                  {/if}
                  {#if withTranscripts && transcriptBadge(r.transcripts, transcripts.jobFor(r.libraryId ?? null), transcripts.status)}
                    <div class="meta" data-testid="transcript-badge">
                      <FileText size={11} aria-hidden="true" /> {transcriptBadge(r.transcripts, transcripts.jobFor(r.libraryId ?? null), transcripts.status)}
                    </div>
                  {/if}
                </td>
                <td>{startedText(r.started)}</td>
                <td class="r clock">{clockText(r.growing && rec?.name === r.name ? elapsed : r.seconds)}</td>
                <td class="r">{sizeText(r.growing && rec?.name === r.name ? rec.bytes : r.bytes)}</td>
                <td class="r" title={r.tracks.map((t) => `${t.channel} ${t.name}`).join("\n")}>{tracksText(r.tracks.length)}</td>
                <td title={r.inCloud ? "Playing it brings it back to the server first" : undefined}>{placeText(r)}</td>
                <td class="actions">
                  <Button
                    size="sm"
                    icon={Disc}
                    disabled={r.growing || !!rec || sc?.name === r.name}
                    title={rec ? "No soundcheck while recording: stop the recording first" : "Play it through the desk in place of the stage"}
                    onclick={() => (starting = r)}
                    data-testid="soundcheck-start">Soundcheck</Button
                  >
                  <Button size="sm" icon={History} disabled={r.growing} title="Save the desk as it was when this recording started, as a snapshot" onclick={() => openLoad(r)}>Load the desk…</Button>
                  {#if withTranscripts}
                    <Button size="sm" icon={FileText} disabled={!!transcriptBlocked(r)} title={transcriptBlocked(r) ?? "What was said, as text"} onclick={() => (reading = r)} data-testid="transcript-open">Transcript…</Button>
                  {/if}
                  <Button size="sm" variant="ghost" icon={Pencil} iconOnly aria-label={`Rename ${r.title}`} title={blocked ?? "Rename"} disabled={!!blocked} onclick={() => openRename(r)} />
                  <Button size="sm" variant="ghost" icon={Trash} iconOnly aria-label={`Delete ${r.title}`} title={blocked ?? "Delete"} disabled={!!blocked} onclick={() => (deleting = r)} />
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {:else}
        <p class="meta">Reading the recordings…</p>
      {/if}
    </section>
  </div>
</div>

{#if starting}
  <Dialog title="Start a virtual soundcheck?" onclose={() => (starting = null)} width={460}>
    <p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> The room will hear “{starting.title}” in place of the stage on every channel it recorded, until the soundcheck ends. Channels can be kept live one by one.</p>
    <p class="meta">It starts paused at the beginning.</p>
    {#snippet footer()}
      <Button onclick={() => (starting = null)}>Cancel</Button>
      <Button variant="danger" onclick={() => startSoundcheck(starting!)} data-testid="soundcheck-confirm">Start soundcheck</Button>
    {/snippet}
  </Dialog>
{/if}

{#if reading?.libraryId}
  <TranscriptDialog item={reading.libraryId} title={reading.title} watch={transcripts} escape onclose={() => (reading = null)} onchange={() => recorder.refresh()} />
{/if}

{#if renaming}
  <Dialog title="Rename the recording" onclose={() => (renaming = null)} width={420}>
    <label class="nm wide">
      <span class="label">Name</span>
      <input type="text" maxlength="120" bind:value={newTitle} />
    </label>
    <p class="meta">Its folder stays “{renaming.name}”; the media library shows the new name.</p>
    {#snippet footer()}
      <Button onclick={() => (renaming = null)}>Cancel</Button>
      <Button variant="primary" disabled={recorder.busy} onclick={doRename}>Rename</Button>
    {/snippet}
  </Dialog>
{/if}

{#if deleting}
  <Dialog title={`Delete “${deleting.title}”?`} onclose={() => (deleting = null)} width={420}>
    <p>The recording, {tracksText(deleting.tracks.length)} and {sizeText(deleting.bytes)}, goes to the media library's trash.</p>
    {#snippet footer()}
      <Button onclick={() => (deleting = null)}>Cancel</Button>
      <Button variant="danger" onclick={doDelete} data-testid="delete-confirm">Delete</Button>
    {/snippet}
  </Dialog>
{/if}

{#if loading}
  <Dialog title="Load the desk from this recording" onclose={() => (loading = null)} width={460}>
    <p>The desk as it was when “{loading.title}” started is saved as a snapshot. Nothing on the desk changes until you recall it.</p>
    <label class="nm wide">
      <span class="label">Snapshot name</span>
      <input type="text" maxlength="64" bind:value={snapName} />
    </label>
    {#snippet footer()}
      <Button onclick={() => (loading = null)}>Cancel</Button>
      <Button variant="primary" disabled={!snapName.trim() || recorder.busy} onclick={doLoad} data-testid="load-save">Save snapshot</Button>
    {/snippet}
  </Dialog>
{/if}

{#if saved}
  <Dialog title="Recall it now?" onclose={() => (saved = null)} width={460}>
    <p>Saved as the snapshot “{saved}”. Recalling it changes the whole desk to how it was then, with the recall fade.</p>
    {#snippet footer()}
      <Button onclick={() => (saved = null)}>Not now</Button>
      <Button variant="danger" onclick={recallSaved} data-testid="load-recall">Recall now</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .content {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px 24px;
  }
  .card {
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 14px;
    margin-bottom: 14px;
  }
  .soundcheck {
    border-color: var(--warn);
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 13px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  h4 {
    margin: 14px 0 4px;
    font-size: 12px;
    color: var(--text-label);
  }
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 10px;
  }
  .row:last-child {
    margin-bottom: 0;
  }
  .spacer {
    flex: 1;
  }
  .meta {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .meta.empty {
    padding: 12px 0;
  }
  .label {
    color: var(--text-label);
    font-size: var(--fs-sm);
    margin-right: 6px;
  }
  .live {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--danger-text);
    font-variant-numeric: tabular-nums;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--danger);
  }
  .chosen {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 4px 0 6px;
  }
  .link {
    background: none;
    border: none;
    padding: 0;
    color: var(--accent-link);
    cursor: pointer;
    font-size: var(--fs-sm);
  }
  .link:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-bottom: 10px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px 3px 4px;
    border: 1px solid var(--line);
    border-radius: var(--r-pill);
    background: var(--surface-sunk);
    font-size: var(--fs-sm);
    cursor: pointer;
    max-width: 180px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip.on {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 18%, var(--surface-sunk));
  }
  .chip.parked {
    opacity: 0.55;
  }
  .chip input {
    margin: 0;
  }
  .n {
    font-family: var(--mono);
    color: var(--text-meta);
    min-width: 2ch;
    text-align: right;
  }
  .nm {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .nm.wide {
    display: flex;
    flex-direction: column;
    align-items: stretch;
  }
  .nm input {
    min-width: 220px;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }
  .clock {
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
  }
  .tag {
    padding: 2px 8px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--warn) 25%, transparent);
    font-size: var(--fs-sm);
  }
  .loop {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }
  .loop input[type="number"] {
    width: 96px;
  }
  .speed {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .warnbox {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 8px 10px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    text-align: left;
    font-weight: 500;
    color: var(--text-label);
    font-size: var(--fs-sm);
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 6px 8px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
  }
  tr.playing td {
    background: color-mix(in srgb, var(--warn) 10%, transparent);
  }
  .r {
    text-align: right;
  }
  .wavecol {
    width: 22%;
    min-width: 140px;
  }
  .title {
    font-weight: 600;
  }
  .growing {
    margin-left: 8px;
    padding: 1px 6px;
    border-radius: var(--r-pill);
    background: var(--danger);
    color: #fff;
    font-size: var(--fs-xs);
    font-weight: 600;
  }
  .actions {
    white-space: nowrap;
    text-align: right;
  }
  .row.tight {
    margin: 10px 0 4px;
  }
  .row.tight h4 {
    margin: 0;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .mlist {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 220px;
    overflow: auto;
  }
  .mlist li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 4px;
    border-radius: var(--r-sm);
  }
  .mlist li.here {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .mname {
    flex: 1;
    min-width: 120px;
  }
  .swwrap {
    position: relative;
    display: inline-flex;
  }
  .swatch {
    width: 16px;
    height: 16px;
    border-radius: 3px;
    border: 1px solid var(--line);
    padding: 0;
    cursor: pointer;
  }
  .palette {
    position: absolute;
    top: 20px;
    left: 0;
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px;
    background: var(--bg-1);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    box-shadow: var(--shadow-dialog);
  }
  .kind {
    padding: 1px 6px;
    border-radius: var(--r-pill);
    background: var(--surface-sunk);
    font-size: var(--fs-xs);
    color: var(--text-meta);
  }
  .by {
    white-space: nowrap;
  }
  .recmarkers {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin: 0 0 10px;
  }
  .mchip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 8px;
    border-radius: var(--r-pill);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
  }
  .dotm {
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .auto {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
