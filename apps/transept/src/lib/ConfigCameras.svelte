<script lang="ts">
  // Config ▸ Cameras: every camera (name, model, picture, control, status) with Add, Edit and
  // Remove for admins, and the camera picked: its connection and its 16 presets (names, and
  // Store where the camera points now). Operators see it all, read-only. The network sources
  // the add / edit dialog offers come from `GET /api/v1/sources`, kept current by `sourcesChanged`.
  import { onMount } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import Pencil from "lucide-svelte/icons/pencil";
  import Trash from "lucide-svelte/icons/trash-2";
  import Lock from "lucide-svelte/icons/lock";
  import Video from "lucide-svelte/icons/video";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import EmptyState from "@vesper/ui/EmptyState.svelte";
  import StatusDot from "@vesper/ui/StatusDot.svelte";
  import type { LiveSource, LiveSourceList, TranseptCameraEntry } from "$protocol";
  import * as act from "./actions";
  import { session } from "./session.svelte";
  import { cameraStatus, presetLabel } from "./switcher";
  import { MAX_CAMERAS, REPLY_TIMEOUT_DEFAULT_MS, controlText, modelText } from "./cameraForm";
  import CameraDialog from "./CameraDialog.svelte";

  let cameras = $derived(session.transept?.cameras ?? []);
  let canEdit = $derived(session.role === "admin");
  let cam = $derived(cameras.find((c) => c.id === session.configCamera) ?? cameras[0] ?? null);
  let status = $derived(cam ? cameraStatus(cam.status) : null);

  /** The add / edit dialog: null closed, "new", or the camera being changed. */
  let editing = $state<"new" | TranseptCameraEntry | null>(null);
  let removing = $state<TranseptCameraEntry | null>(null);
  let busy = $state(false);
  let storedAt = $state<number | null>(null);

  let sources = $state.raw<LiveSource[]>([]);
  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    conn.rest
      .get<LiveSourceList>("/sources")
      .then((l) => {
        if (session.conn === conn) sources = l.sources;
      })
      .catch(() => {
        /* offline or not offered: the source is typed */
      });
    return conn.onSourcesChanged((s) => (sources = s));
  });

  function pick(c: TranseptCameraEntry) {
    session.configCamera = c.id;
    storedAt = null;
  }

  async function confirmRemove() {
    const c = removing;
    if (!c || busy) return;
    busy = true;
    const ok = await act.removeCamera(c.id, c.name);
    busy = false;
    if (ok) {
      removing = null;
      if (session.configCamera === c.id) session.configCamera = null;
    }
  }

  function saved(c: TranseptCameraEntry) {
    editing = null;
    session.configCamera = c.id;
  }

  async function rename(n: number, input: HTMLInputElement) {
    if (!cam) return;
    const name = input.value.trim();
    const was = cam.presets.find((p) => p.number === n)?.name ?? "";
    if (name === was) return;
    if (!(await act.renamePreset(cam.id, n, name))) input.value = was;
  }

  async function store(n: number) {
    if (!cam) return;
    if (await act.storePreset(cam.id, n)) storedAt = n;
  }

  let named = $derived(cam ? cam.presets.filter((p) => p.name.trim()).length : 0);
</script>

<div class="cams" data-testid="config-cameras">
  <div class="bar">
    {#if canEdit}
      <Button variant="primary" icon={Plus} disabled={cameras.length >= MAX_CAMERAS} title={cameras.length >= MAX_CAMERAS ? `Transept takes up to ${MAX_CAMERAS} cameras` : undefined} onclick={() => (editing = "new")}>
        Add camera
      </Button>
      <span class="quiet">Each camera gets a scene of its own on the switcher.</span>
    {:else}
      <span class="readonly" data-testid="cameras-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin adds and changes cameras. You can see them here and aim them from the switcher.</span>
    {/if}
  </div>

  {#if !cameras.length}
    <div class="empty">
      <EmptyState icon={Video} title="No cameras yet">
        {canEdit ? "Add a camera: its picture from the network, and how Transept moves it." : "A site admin adds the cameras here."}
      </EmptyState>
    </div>
  {:else}
    <section class="card list" aria-label="Cameras">
      <table>
        <thead>
          <tr>
            <th class="dotcol"><span class="sr">Status</span></th>
            <th>Name</th>
            <th>Model</th>
            <th>Picture</th>
            <th>Control</th>
            <th>Status</th>
            {#if canEdit}<th class="act"><span class="sr">Actions</span></th>{/if}
          </tr>
        </thead>
        <tbody>
          {#each cameras as c (c.id)}
            {@const st = cameraStatus(c.status)}
            <!-- (the name's button picks the row from the keyboard; a click anywhere on it does too) -->
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
            <tr class:on={c.id === cam?.id} onclick={() => pick(c)} data-testid="camera-row">
              <td class="dotcol"><StatusDot status={st.status} /></td>
              <td class="name"><button type="button" class="rowpick" aria-pressed={c.id === cam?.id} onclick={(e) => (e.stopPropagation(), pick(c))}>{c.name}</button></td>
              <td>{modelText(c.model)}</td>
              <td class="src" title={c.source ?? ""}>{c.source ?? "None"}</td>
              <td title={controlText(c.control)}>{controlText(c.control)}</td>
              <td class="st" title={st.detail ?? st.text}>{st.text}</td>
              {#if canEdit}
                <td class="act">
                  <Button size="sm" variant="ghost" iconOnly icon={Pencil} aria-label={`Edit ${c.name}`} title="Edit" onclick={(e) => (e.stopPropagation(), (editing = c))} />
                  <Button size="sm" variant="ghost" iconOnly icon={Trash} aria-label={`Remove ${c.name}`} title="Remove" onclick={(e) => (e.stopPropagation(), (removing = c))} />
                </td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
    </section>

    {#if cam}
      <div class="detail">
        <section class="card" aria-label="Connection" data-testid="camera-connection">
          <div class="ctitle">
            <h2>{cam.name}</h2>
            {#if canEdit}<Button size="sm" icon={Pencil} onclick={() => (editing = cam)}>Edit</Button>{/if}
          </div>
          <dl>
            <dt>Model</dt>
            <dd>{modelText(cam.model)}</dd>
            <dt>Picture</dt>
            <dd>{cam.source ?? "None (moved from here only)"}{#if cam.keepConnected}, kept connected{/if}</dd>
            <dt>Control</dt>
            <dd>{controlText(cam.control)}</dd>
            {#if cam.control.kind === "visca"}
              <dt>Reply timeout</dt>
              <dd>{cam.control.replyTimeoutMs ?? REPLY_TIMEOUT_DEFAULT_MS} ms</dd>
            {/if}
            <dt>Status</dt>
            <dd class="stat"><StatusDot status={status?.status ?? "off"} />{status?.text}</dd>
          </dl>
          {#if status?.detail}<p class="err">{status.detail}</p>{/if}
        </section>
        <section class="card" aria-label="Presets" data-testid="camera-presets">
          <div class="ctitle">
            <h2>Presets</h2>
            <span class="quiet">{named} of 16 named</span>
          </div>
          <p class="quiet">
            {canEdit
              ? "Aim the camera from the switcher, then press Store on a row to save where it points. Names show on the switcher's preset buttons."
              : "The names show on the switcher's preset buttons. A site admin names them here."}
          </p>
          <div class="presets">
            {#each cam.presets as p (p.number)}
              <div class="preset">
                <span class="num">{p.number}</span>
                <input
                  type="text"
                  value={p.name}
                  maxlength={32}
                  placeholder={presetLabel({ number: p.number, name: "" })}
                  aria-label={`Name of preset ${p.number}`}
                  readonly={!canEdit}
                  onchange={(e) => void rename(p.number, e.currentTarget)}
                  onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                />
                {#if canEdit}
                  <Button size="sm" class={storedAt === p.number ? "stored" : ""} disabled={cam.control.kind === "none"} onclick={() => void store(p.number)}
                    title={cam.control.kind === "none" ? "This camera isn't moved from here" : `Make where ${cam.name} points now preset ${p.number}`}>
                    {storedAt === p.number ? "Stored" : "Store"}
                  </Button>
                {/if}
              </div>
            {/each}
          </div>
        </section>
      </div>
    {/if}
  {/if}
</div>

{#if editing}
  <CameraDialog camera={editing === "new" ? null : editing} {cameras} {sources} onclose={() => (editing = null)} onsaved={saved} />
{/if}

{#if removing}
  {@const c = removing}
  <Dialog title={`Remove ${c.name}?`} width={440} escape onclose={() => (removing = null)}>
    <p class="confirm">Its scene goes with it, and its preset names. The camera itself isn't changed.</p>
    {#snippet footer()}
      <Button onclick={() => (removing = null)}>Cancel</Button>
      <Button variant="danger" disabled={busy} onclick={() => void confirmRemove()}>Remove</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .cams {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 34px;
  }
  .quiet {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-meta);
    line-height: 1.45;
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
  .empty {
    display: grid;
    place-items: center;
    min-height: 280px;
    border: 1px dashed var(--line);
    border-radius: var(--r-card);
  }
  .card {
    padding: 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .list {
    padding: 4px 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }
  th {
    text-align: left;
    padding: 8px 10px;
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 8px 10px;
    border-bottom: 1px solid var(--surface-raised);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
  }
  tbody tr:last-child td {
    border-bottom: 0;
  }
  tbody tr {
    cursor: pointer;
  }
  tbody tr:hover td {
    background: var(--surface-raised);
  }
  tbody tr.on td {
    background: var(--accent-sel);
    color: var(--text);
  }
  .dotcol {
    width: 34px;
    padding-right: 0;
  }
  th:nth-child(2) {
    width: 18%;
  }
  th:nth-child(3) {
    width: 11%;
  }
  th:nth-child(4) {
    width: 20%;
  }
  th:nth-child(6) {
    width: 16%;
  }
  .act {
    width: 76px;
    text-align: right;
    padding: 4px 8px;
  }
  .rowpick {
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    font-weight: 700;
    font-size: var(--fs);
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .detail {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.5fr);
    gap: 16px;
    align-items: start;
  }
  .ctitle {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 28px;
  }
  h2 {
    flex: 1;
    margin: 0;
    font-size: var(--fs);
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  dl {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 10px 12px;
    margin: 0;
  }
  dt {
    color: var(--text-label);
  }
  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .stat {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .err {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--danger-text);
  }
  .presets {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px 16px;
  }
  .preset {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .num {
    flex: none;
    width: 22px;
    text-align: right;
    font-weight: 800;
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
  }
  .preset input {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-sm);
  }
  .preset input[readonly] {
    background: transparent;
  }
  .preset :global(.stored) {
    border-color: #2f6b45;
    color: #9fe3b8;
  }
  .confirm {
    margin: 0;
    color: var(--text-2);
  }
  @media (max-width: 1500px) {
    .detail {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
