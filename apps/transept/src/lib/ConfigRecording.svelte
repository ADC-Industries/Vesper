<script lang="ts">
  // Config ▸ Recording (the owner's TranseptConfig): the file type and quality, what is
  // recorded (program, the cameras and inputs ticked on their own, starting with the stream), where the files go
  // (folder, names, parts, the free space kept) and the recordings so far (read-only). Admins
  // save (`PUT /api/v1/transept/recording/settings`; from the next recording); operators read.
  import Lock from "lucide-svelte/icons/lock";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Button from "@vesper/ui/Button.svelte";
  import Field from "@vesper/ui/Field.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { RecordingContainer, StreamQuality } from "$protocol";
  import { session } from "./session.svelte";
  import { unsaved } from "./unsaved.svelte";
  import { streams } from "./streams.svelte";
  import { toasts } from "./toasts.svelte";
  import {
    CONTAINERS,
    QUALITIES,
    RECORDING_MBPS,
    bytesText,
    diskLeft,
    fileLength,
    fileNameExample,
    hourOfRecording,
    isoCount,
    qualityName,
    recordableInputs,
    recordingField,
    recordingFormFrom,
    recordingPayload,
    scaledMbps,
    validateRecording,
    withId,
    type RecordingErrors,
    type RecordingForm,
  } from "./streams";

  let canEdit = $derived(session.role === "admin");
  let settings = $derived(streams.settings);
  let format = $derived(session.transept?.runningFormat ?? session.transept?.format ?? null);
  let draft = $state<RecordingForm | null>(null);
  let shown = $derived(draft ?? (settings ? recordingFormFrom(settings.recording) : null));
  let dirty = $derived(!!draft && !!settings && JSON.stringify(recordingPayload(draft)) !== JSON.stringify(recordingPayload(recordingFormFrom(settings.recording))));
  let errors = $state<RecordingErrors>({});
  let busy = $state(false);
  let disk = $derived(diskLeft(streams.status?.disk));
  /** The default folder: the one in use while none is set. */
  let defaultFolder = $derived(settings && !settings.recording.folder ? settings.recordingsFolder : null);
  let qualities = $derived(QUALITIES.map((q) => ({ value: q, label: `${qualityName(q)} · ${scaledMbps(RECORDING_MBPS[q], format, true)} Mb/s` })));
  let off = $derived(!canEdit || busy);
  let cameras = $derived((session.transept?.cameras ?? []).map((c) => ({ id: c.id, name: c.name })));
  let others = $derived(recordableInputs(session.transept?.inputs ?? []));
  let isos = $derived(shown ? isoCount(shown, cameras, others) : 0);
  let hour = $derived(shown ? hourOfRecording(shown, isos, format, session.transept?.vertical?.enabled ?? false) : null);

  $effect(() => {
    if (settings) void streams.readRecordings();
  });

  function set<K extends keyof RecordingForm>(k: K, v: RecordingForm[K]) {
    if (!shown) return;
    draft = { ...shown, [k]: v };
    if (k in errors) {
      const next = { ...errors };
      delete next[k as keyof RecordingErrors];
      errors = next;
    }
  }

  /** Saves; true when the server took the settings. */
  async function save(): Promise<boolean> {
    if (!draft || busy) return false;
    errors = validateRecording(draft);
    if (Object.keys(errors).length) return false;
    busy = true;
    try {
      if (await streams.saveRecording(recordingPayload(draft))) {
        draft = null;
        return true;
      }
      return false;
    } catch (e) {
      const f = e instanceof ApiRequestError ? recordingField(e.field) : null;
      if (f) errors = { [f]: errorText(e) };
      else toasts.error("Couldn't save the recording settings", e);
      return false;
    } finally {
      busy = false;
    }
  }

  function revert() {
    draft = null;
    errors = {};
  }

  // Another section or page with changes: asked first.
  $effect(() => unsaved.register({ what: () => "the recording settings", dirty: () => canEdit && dirty, save, discard: revert }));
</script>

<div class="recording" data-testid="config-recording">
  {#if !canEdit}
    <span class="readonly" data-testid="recording-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin changes how recordings are made. You can see it here, and record from the Switcher.</span>
  {/if}
  {#if !shown || !settings}
    <p class="quiet">Reading the recording settings…</p>
  {:else}
    <div class="grid">
      <section class="card" aria-label="Recording format">
        <h2>Format</h2>
        <div class="field">
          <span class="lbl">File type</span>
          <Segmented label="File type" options={CONTAINERS.map((c) => ({ value: c.value, label: c.label, disabled: off }))} value={shown.container} onchange={(v: RecordingContainer) => set("container", v)} />
          <p class="hint">{CONTAINERS.find((c) => c.value === shown?.container)?.note} H.264, plays on anything.</p>
        </div>
        <div class="field">
          <span class="lbl">Quality</span>
          <Segmented label="Recording quality" size="sm" options={qualities.map((q) => ({ ...q, disabled: off }))} value={shown.quality} onchange={(v: StreamQuality) => set("quality", v)} />
          <p class="hint">At the program's format; each camera recorded on its own takes as much again. When the server is very busy those files take fewer pictures, so that the stream keeps up.</p>
        </div>
      </section>

      <section class="card" aria-label="What to record">
        <h2>What to record</h2>
        <label class="check"><input type="checkbox" checked disabled /> Program, always</label>
        <Switch label="Cameras on their own, for editing later (ISO)" showLabel checked={shown.iso} disabled={off} onchange={(v) => set("iso", v)} data-testid="rec-iso" />
        {#if shown.iso}
          <div class="isos" role="group" aria-label="Recorded on their own" data-testid="rec-isos">
            {#each cameras as c (c.id)}
              <label class="check"><input type="checkbox" checked={!shown.isoWithout.includes(c.id)} disabled={off} onchange={(e) => shown && set("isoWithout", withId(shown.isoWithout, c.id, !e.currentTarget.checked))} /> <span>{c.name}</span></label>
            {:else}
              <p class="hint">No cameras yet. Each one you add is recorded.</p>
            {/each}
            {#if others.length}
              <span class="lbl">Screens and other video</span>
              {#each others as i (i.id)}
                <label class="check"><input type="checkbox" checked={shown.isoInputs.includes(i.id)} disabled={off} onchange={(e) => shown && set("isoInputs", withId(shown.isoInputs, i.id, e.currentTarget.checked))} /> <span>{i.name}</span></label>
              {/each}
            {/if}
          </div>
        {/if}
        <Switch
          label="The vertical version, beside the program"
          showLabel
          checked={shown.vertical}
          disabled={off || (!session.transept?.vertical?.enabled && !shown.vertical)}
          onchange={(v) => set("vertical", v)}
          data-testid="rec-vertical"
        />
        <Switch label="Start recording when the stream goes live" showLabel checked={shown.autoRecord} disabled={off} onchange={(v) => set("autoRecord", v)} />
        {#if hour}<p class="hint" data-testid="rec-hour">About {bytesText(hour.all)} an hour{isos ? `, ${bytesText(hour.each)} for each file` : ""}.</p>{/if}
        {#if shown.iso}<p class="hint">These files line up with program in an editor: each one's time code is the time of day. A camera you add later is recorded too.</p>{/if}
      </section>

      <section class="card wide" aria-label="Where recordings go">
        <h2>Where recordings go</h2>
        <div class="row2">
          <Field label="Folder on the server" for="rec-folder" error={errors.folder} hint={defaultFolder ? `Empty: ${defaultFolder}` : `Now: ${settings.recordingsFolder}. Empty: the server's own recordings folder.`}>
            <input id="rec-folder" type="text" value={shown.folder} disabled={off} oninput={(e) => set("folder", e.currentTarget.value)} placeholder={defaultFolder ?? "The server's recordings folder"} spellcheck="false" autocomplete="off" />
          </Field>
          <Field label="File names start with" for="rec-name" error={errors.name}>
            <input id="rec-name" type="text" maxlength={64} value={shown.name} disabled={off} oninput={(e) => set("name", e.currentTarget.value)} autocomplete="off" />
          </Field>
        </div>
        <p class="hint example" data-testid="rec-example">{fileNameExample(shown)}</p>
        <div class="row3">
          <Field label="New part every (minutes)" for="rec-split-min" error={errors.splitMinutes} hint="0: never">
            <input id="rec-split-min" type="text" inputmode="numeric" value={shown.splitMinutes} disabled={off} oninput={(e) => set("splitMinutes", e.currentTarget.value)} />
          </Field>
          <Field label="New part every (MB)" for="rec-split-mb" error={errors.splitMb} hint="0: never">
            <input id="rec-split-mb" type="text" inputmode="numeric" value={shown.splitMb} disabled={off} oninput={(e) => set("splitMb", e.currentTarget.value)} />
          </Field>
          <Field label="Keep free (GB)" for="rec-min-free" error={errors.minFreeGb} hint="Won't start with less; stops under half">
            <input id="rec-min-free" type="text" inputmode="decimal" value={shown.minFreeGb} disabled={off} oninput={(e) => set("minFreeGb", e.currentTarget.value)} />
          </Field>
        </div>
        {#if disk}
          <p class="space" class:low={disk.low} data-testid="rec-disk">
            <span class="lbl">Space</span>{disk.text}{dirty ? " (as saved)" : ""}{disk.tooLittle ? ": too little to start a recording" : disk.warn ? `: ${disk.warn.charAt(0).toLowerCase()}${disk.warn.slice(1)}` : ""}
          </p>
        {/if}
      </section>
    </div>

    {#if canEdit}
      <div class="bar">
        <span class="quiet">{streams.status?.recording ? "Recording now: changes apply to the next recording." : "Changes apply from the next recording."}</span>
        <div class="spacer"></div>
        <Button icon={RotateCcw} disabled={!draft || busy} onclick={revert}>Revert</Button>
        <Button variant="primary" disabled={!dirty || busy} onclick={() => void save()} data-testid="rec-save">Save</Button>
      </div>
    {/if}

    <section class="card files" aria-label="Recordings">
      <div class="fhead">
        <h2>Recordings</h2>
        <span class="quiet">In {settings.recordingsFolder}, newest first</span>
        <div class="spacer"></div>
        <Button size="sm" icon={RefreshCw} onclick={() => void streams.readRecordings()}>Refresh</Button>
      </div>
      {#if !streams.recordings}
        <p class="quiet">Reading…</p>
      {:else if !streams.recordings.length}
        <p class="quiet">No recordings yet.</p>
      {:else}
        <table data-testid="rec-files">
          <thead><tr><th>Name</th><th class="num">Size</th><th class="num">Length</th><th>Written</th></tr></thead>
          <tbody>
            {#each streams.recordings as f (f.name)}
              <tr class:now={f.recording}>
                <td class="name">{f.name}</td>
                <td class="num">{bytesText(f.bytes)}</td>
                <td class="num">{fileLength(f)}</td>
                <td>{new Date(f.modifiedMs).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </section>
  {/if}
</div>

<style>
  .recording {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 1000px;
  }
  .readonly {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 16px;
    align-items: start;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding: 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .card.wide {
    grid-column: 1 / -1;
  }
  h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    align-items: flex-start;
  }
  .lbl {
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .hint {
    margin: 0;
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.45;
  }
  .hint.example {
    margin-top: -6px;
    overflow-wrap: anywhere;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text-2);
  }
  .check span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .isos {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 260px;
    overflow-y: auto;
    padding-left: 12px;
    border-left: 2px solid var(--line);
  }
  .isos .lbl {
    margin-top: 6px;
  }
  .row2 {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    gap: 12px;
  }
  .row3 {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px;
  }
  .space {
    display: flex;
    align-items: baseline;
    gap: 12px;
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .space.low {
    color: var(--danger-text);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .quiet {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .spacer {
    flex: 1;
  }
  .fhead {
    display: flex;
    align-items: baseline;
    gap: 12px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-sm);
  }
  th {
    text-align: left;
    font-size: var(--fs-xs);
    font-weight: 600;
    color: var(--text-label);
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 6px 8px;
    border-bottom: 1px solid var(--line);
    color: var(--text-2);
  }
  td.name {
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  tr.now td {
    color: #ffb3b8;
  }
</style>
