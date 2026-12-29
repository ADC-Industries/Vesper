<script lang="ts">
  // Add or edit a camera (admins): name, model, picture (a discovered network source, or a name
  // or host:port typed) and whether it stays connected while no scene uses it, control (none, network, VISCA with transport, address, port and reply
  // timeout). The form's checks run before saving; the server's `error.field` lands on its field.
  import { tick } from "svelte";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Field from "@vesper/ui/Field.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { CameraModel, LiveSource, TranseptCameraEntry, ViscaTransport } from "$protocol";
  import * as act from "./actions";
  import {
    CONTROLS,
    DEFAULT_PORT,
    MODELS,
    REPLY_TIMEOUT_DEFAULT_MS,
    REPLY_TIMEOUT_MAX_MS,
    REPLY_TIMEOUT_MIN_MS,
    formField,
    formFrom,
    newForm,
    sourceChoices,
    toPayload,
    transportsFor,
    validate,
    withControl,
    withModel,
    withTransport,
    type ControlKind,
    type FormErrors,
    type FormField,
  } from "./cameraForm";

  /** Each field's control (focused when it has the first error). */
  const IDS: Record<FormField, string> = {
    name: "cam-name",
    source: "cam-source",
    control: "cam-control",
    transport: "cam-transport",
    address: "cam-address",
    port: "cam-port",
    replyTimeoutMs: "cam-timeout",
  };

  let {
    camera,
    cameras,
    sources,
    onclose,
    onsaved,
  }: {
    /** The camera changed; null adds one. */
    camera: TranseptCameraEntry | null;
    cameras: TranseptCameraEntry[];
    sources: LiveSource[];
    onclose: () => void;
    onsaved: (c: TranseptCameraEntry) => void;
  } = $props();

  // (the dialog is made afresh for each camera)
  // svelte-ignore state_referenced_locally
  let form = $state(camera ? formFrom(camera) : newForm(cameras.map((c) => c.name)));
  let errors = $state<FormErrors>({});
  let general = $state<string | null>(null);
  let busy = $state(false);

  // svelte-ignore state_referenced_locally
  const others = cameras.filter((c) => c.id !== camera?.id).map((c) => c.name);
  let transports = $derived(transportsFor(form.model));
  // The list narrows to what is typed, unless it is one of them already (then all show).
  let choices = $derived.by(() => {
    const all = sourceChoices(sources);
    return all.some((c) => c.name === form.source.trim()) ? all : sourceChoices(sources, form.source);
  });

  function clear(...fields: (keyof FormErrors)[]) {
    if (fields.some((f) => errors[f])) {
      const next = { ...errors };
      for (const f of fields) delete next[f];
      errors = next;
    }
  }

  /** Shows the first field with an error (the dialog may scroll). */
  async function showError() {
    await tick();
    const f = (Object.keys(IDS) as FormField[]).find((k) => errors[k]);
    const el = f ? document.getElementById(IDS[f]) : null;
    el?.scrollIntoView({ block: "center" });
    if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement) el.focus();
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    general = null;
    errors = validate(form, others);
    if (Object.keys(errors).length) return void showError();
    busy = true;
    try {
      const c = await act.saveCamera(camera?.id ?? null, toPayload(form));
      if (c) onsaved(c);
    } catch (err) {
      const f = err instanceof ApiRequestError ? formField(err.field) : null;
      if (f) {
        errors = { [f]: errorText(err) };
        void showError();
      } else general = errorText(err);
    } finally {
      busy = false;
    }
  }
</script>

<Dialog title={camera ? `Edit ${camera.name}` : "Add a camera"} width={620} escape {onclose}>
  <form id="camera-form" class="form" onsubmit={submit} novalidate data-testid="camera-form">
    <Field label="Name" for="cam-name" error={errors.name}>
      <input id="cam-name" type="text" maxlength={64} bind:value={form.name} oninput={() => clear("name")} autocomplete="off" />
    </Field>

    <div class="field">
      <span class="lbl">Model</span>
      <Segmented label="Model" options={MODELS} value={form.model} onchange={(m: CameraModel) => ((form = withModel(form, m)), clear("transport"))} />
      <p class="hint">{form.model === "ptzOptics" ? "PTZOptics: plain VISCA over TCP (port 5678) or UDP (port 1259)." : "Any camera: the control exactly as set below."}</p>
    </div>

    <Field label="Picture" for="cam-source" error={errors.source} hint="A network source (IDN, or compatible with NDI®): pick one below, or type its name (HOST (name)) or host:port. Empty: no picture, moved from here only.">
      <input id="cam-source" type="text" maxlength={256} bind:value={form.source} oninput={() => clear("source", "control")} placeholder="None" autocomplete="off" spellcheck="false" />
    </Field>
    <div class="sources" role="listbox" aria-label="Network sources" data-testid="source-choices">
      {#each choices as s (s.name)}
        <button
          type="button"
          role="option"
          aria-selected={s.name === form.source.trim()}
          class:on={s.name === form.source.trim()}
          onclick={() => ((form.source = s.name), clear("source", "control"))}
        >
          <span class="sn">{s.name}</span>{#if s.detail}<span class="sd">{s.detail}</span>{/if}
        </button>
      {:else}
        <p class="none">{sources.length ? "No network source matches; the name typed is used as it is." : "No network sources found yet. Type the source's name or host:port."}</p>
      {/each}
    </div>

    <div class="field">
      <Switch
        label="Keep connected"
        showLabel
        checked={form.keepConnected && !!form.source.trim()}
        disabled={!form.source.trim()}
        onchange={(v) => (form.keepConnected = v)}
        data-testid="camera-keep"
      />
      <p class="hint">
        On: its picture is always there, for a camera you must be able to cut to at any moment. It costs one more full picture on the network (often 100 Mb/s or more) and some processor time, all the time. Off: it connects when a scene on
        preview or program uses it.
      </p>
    </div>

    <div class="field" id="cam-control">
      <span class="lbl">Control</span>
      <Segmented label="Control" options={CONTROLS} value={form.control} onchange={(k: ControlKind) => ((form = withControl(form, k)), clear("control"))} />
      {#if errors.control}
        <p class="hint err" role="alert">{errors.control}</p>
      {:else}
        <p class="hint">{CONTROLS.find((c) => c.value === form.control)?.title}</p>
      {/if}
    </div>

    {#if form.control === "visca"}
      <div class="visca">
        <Field label="VISCA" for="cam-transport" error={errors.transport}>
          <Select id="cam-transport" options={transports} value={form.transport} onchange={(t: ViscaTransport) => ((form = withTransport(form, t)), clear("transport", "port"))} />
        </Field>
        <div class="row">
          <div>
            <Field label="Address" for="cam-address" error={errors.address}>
              <input id="cam-address" type="text" bind:value={form.address} oninput={() => clear("address")} placeholder="192.168.1.50" autocomplete="off" spellcheck="false" />
            </Field>
          </div>
          <div>
            <Field label="Port" for="cam-port" error={errors.port}>
              <input id="cam-port" type="text" inputmode="numeric" bind:value={form.port} oninput={() => clear("port")} placeholder={String(DEFAULT_PORT[form.transport])} />
            </Field>
          </div>
          <div>
            <Field label="Reply timeout (ms)" for="cam-timeout" error={errors.replyTimeoutMs}>
              <input id="cam-timeout" type="text" inputmode="numeric" bind:value={form.replyTimeoutMs} oninput={() => clear("replyTimeoutMs")} placeholder={String(REPLY_TIMEOUT_DEFAULT_MS)} />
            </Field>
          </div>
        </div>
        <p class="hint">
          The address is the camera's IP address or host name, without the port. The reply timeout ({REPLY_TIMEOUT_MIN_MS}–{REPLY_TIMEOUT_MAX_MS} ms) is how long the camera has to answer before it shows as unreachable.
        </p>
      </div>
    {/if}

    {#if general}<p class="error" role="alert">{general}</p>{/if}
  </form>
  {#snippet footer()}
    <Button onclick={onclose}>Cancel</Button>
    <Button type="submit" form="camera-form" variant="primary" disabled={busy}>
      {#if busy}<Loader size={14} class="spin" />{/if}
      {camera ? "Save" : "Add camera"}
    </Button>
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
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
  .hint.err {
    color: var(--danger-text);
  }
  .sources {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: min(150px, 18vh);
    overflow-y: auto;
    margin-top: -6px;
    padding: 4px;
    border-radius: var(--r);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .sources button {
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 5px 8px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: var(--fs-sm);
  }
  .sources button:hover {
    background: var(--surface-raised);
  }
  .sources button.on {
    background: var(--accent-sel);
  }
  .sn {
    font-weight: 600;
  }
  .sd {
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .none {
    margin: 0;
    padding: 5px 8px;
    font-size: var(--fs-sm);
    color: var(--text-meta);
  }
  .visca {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 96px 140px;
    gap: 10px;
    align-items: start;
  }
  .row input {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .error {
    margin: 0;
    color: var(--danger-text);
    background: var(--danger-soft);
    border: 1px solid rgba(240, 107, 107, 0.4);
    padding: 8px 10px;
    border-radius: var(--r);
  }
</style>
