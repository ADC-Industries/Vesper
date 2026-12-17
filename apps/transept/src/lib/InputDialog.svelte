<script lang="ts">
  // Add or edit an input (admins; a title: operators too): its name and kind, then the kind's fields: a network source
  // (picked from GET /sources or typed), a still (an image from Vesper's media library), a
  // colour, a Vesper screen, a title (style, lines, font from GET /transept/fonts, colours) or a
  // camera preset. The form's checks run before saving; the server's `field` lands on its field.
  import { onMount, tick } from "svelte";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Button from "@vesper/ui/Button.svelte";
  import ColorWell from "@vesper/ui/ColorWell.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Field from "@vesper/ui/Field.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { LiveSource, MediaBinItemInfo, MediaBinNode, ScreenEntry, TitleStyle, TranseptCameraEntry, TranseptInputEntry } from "$protocol";
  import * as lib from "./libraryActions";
  import { sourceChoices } from "./cameraForm";
  import { session } from "./session.svelte";
  import {
    INPUT_KINDS,
    TITLE_STYLES,
    inputBody,
    inputFormField,
    inputFormFrom,
    newInputForm,
    uniqueName,
    validateInput,
    type InputErrors,
    type InputField,
    type InputKind,
  } from "./library";

  let {
    input,
    inputs,
    cameras,
    kind = "network",
    titleOnly = false,
    onclose,
    onsaved,
  }: {
    /** The input changed; null adds one. */
    input: TranseptInputEntry | null;
    inputs: TranseptInputEntry[];
    cameras: TranseptCameraEntry[];
    /** The kind a new input starts as. */
    kind?: InputKind;
    /** Only a title may be added (an operator: titles are the collection's documents). */
    titleOnly?: boolean;
    onclose: () => void;
    onsaved: (i: TranseptInputEntry) => void;
  } = $props();

  // (the dialog is made afresh for each input)
  // svelte-ignore state_referenced_locally
  let form = $state(input ? inputFormFrom(input) : newInputForm(titleOnly ? "title" : kind));
  let errors = $state<InputErrors>({});
  let general = $state<string | null>(null);
  let busy = $state(false);
  // svelte-ignore state_referenced_locally
  const others = inputs.filter((i) => i.id !== input?.id).map((i) => i.name);

  let sources = $state.raw<LiveSource[]>([]);
  let screens = $state.raw<ScreenEntry[]>([]);
  let fontList = $state.raw<string[]>([]);
  let bins = $state.raw<{ id: string; name: string }[]>([]);
  let bin = $state("");
  let images = $state.raw<MediaBinItemInfo[]>([]);
  let loadingImages = $state(false);

  function flatten(nodes: MediaBinNode[], path = ""): { id: string; name: string }[] {
    return nodes.flatMap((n) => {
      const name = path ? `${path} ▸ ${n.name}` : n.name;
      return [...(n.id ? [{ id: n.id, name }] : []), ...flatten(n.children, name)];
    });
  }

  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    void conn.rest.liveSources().then((l) => (sources = l.sources), () => {});
    void conn.rest.screenEntries().then((s) => (screens = s), () => {});
    void lib.fonts().then((f) => (fontList = f));
    void conn.rest.mediaBins().then(
      (b) => {
        bins = flatten(b);
        if (bins[0]) void pickBin(bins[0].id);
      },
      () => {},
    );
  });

  async function pickBin(id: string) {
    const conn = session.conn;
    bin = id;
    if (!conn) return;
    loadingImages = true;
    try {
      const d = await conn.rest.mediaBin(id);
      if (bin === id) images = d.items.filter((i) => i.kind === "image");
    } catch {
      if (bin === id) images = [];
    } finally {
      if (bin === id) loadingImages = false;
    }
  }

  let choices = $derived.by(() => {
    const all = sourceChoices(sources);
    return all.some((c) => c.name === form.source.trim()) ? all : sourceChoices(sources, form.source);
  });

  function clear(...fields: InputField[]) {
    if (fields.some((f) => errors[f])) {
      const next = { ...errors };
      for (const f of fields) delete next[f];
      errors = next;
    }
  }

  /** A name from what was picked, while the name is still empty. */
  function suggest(name: string) {
    if (!form.name.trim() && name) form.name = uniqueName(name, others);
  }

  async function showError() {
    await tick();
    const el = document.querySelector<HTMLElement>("[data-testid='input-form'] [aria-invalid='true'], [data-testid='input-form'] .err");
    el?.scrollIntoView({ block: "center" });
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    general = null;
    errors = validateInput(form, others);
    if (Object.keys(errors).length) return void showError();
    busy = true;
    try {
      onsaved(await lib.saveInput(input?.id ?? null, inputBody(form)));
    } catch (err) {
      const f = err instanceof ApiRequestError ? inputFormField(err.field) : null;
      if (f) {
        errors = { [f]: errorText(err) };
        void showError();
      } else general = errorText(err);
    } finally {
      busy = false;
    }
  }

  const fontOptions = $derived([{ value: "", label: "Default (sans serif)" }, ...[...new Set([...fontList, ...(form.font ? [form.font] : [])])].map((f) => ({ value: f, label: f }))]);
  const presetOptions = Array.from({ length: 16 }, (_, i) => ({ value: String(i + 1), label: `Preset ${i + 1}` }));
  let camera = $derived(cameras.find((c) => c.id === form.camera));
</script>

<Dialog title={input ? `Edit ${input.name}` : titleOnly ? "Add a title" : "Add an input"} width={640} escape {onclose}>
  <form id="input-form" class="form" onsubmit={submit} novalidate data-testid="input-form">
    {#if !input && !titleOnly}
      <div class="field">
        <span class="lbl">Kind</span>
        <Segmented label="Kind" size="sm" options={INPUT_KINDS} value={form.kind} onchange={(k: InputKind) => ((form.kind = k), (errors = {}))} />
        <p class="hint">{INPUT_KINDS.find((k) => k.value === form.kind)?.title}</p>
      </div>
    {/if}

    <Field label="Name" for="in-name" error={errors.name}>
      <input id="in-name" type="text" maxlength={64} bind:value={form.name} oninput={() => clear("name")} autocomplete="off" aria-invalid={!!errors.name} />
    </Field>

    {#if form.kind === "network"}
      <Field label="Network source" for="in-source" error={errors.source} hint="An IDN source, or one compatible with NDI®: pick one below, or type its name (HOST (name)) or host:port. Received only while a scene shows it.">
        <input id="in-source" type="text" maxlength={256} bind:value={form.source} oninput={() => clear("source")} autocomplete="off" spellcheck="false" aria-invalid={!!errors.source} />
      </Field>
      <div class="pick" role="listbox" aria-label="Network sources">
        {#each choices as s (s.name)}
          <button type="button" role="option" aria-selected={s.name === form.source.trim()} class:on={s.name === form.source.trim()} onclick={() => ((form.source = s.name), clear("source"), suggest(s.name.replace(/^.*\((.*)\)$/, "$1")))}>
            <span class="sn">{s.name}</span>{#if s.detail}<span class="sd">{s.detail}</span>{/if}
          </button>
        {:else}
          <p class="none">{sources.length ? "No network source matches; the name typed is used as it is." : "No network sources found yet. Type the source's name or host:port."}</p>
        {/each}
      </div>
    {:else if form.kind === "still"}
      <div class="field">
        <span class="lbl">Image from the media library</span>
        {#if bins.length}
          <Select label="Media bin" options={bins.map((b) => ({ value: b.id, label: b.name }))} value={bin} onchange={(v: string) => void pickBin(v)} />
        {/if}
        <div class="images" role="listbox" aria-label="Images">
          {#if loadingImages}
            <p class="none"><Loader size={14} class="spin" /> Reading the bin…</p>
          {:else}
            {#each images as m (m.id)}
              <button type="button" role="option" class="img" aria-selected={form.media === m.asset} class:on={form.media === m.asset} title={m.name} onclick={() => ((form.media = m.asset), clear("media"), suggest(m.name))}>
                <img src={session.conn?.rest.mediaThumbnailUrl(m.asset, 160)} alt="" loading="lazy" />
                <span>{m.name}</span>
              </button>
            {:else}
              <p class="none">{bins.length ? "No images in this bin." : "The media library has no bins: add images in Oriel first."}</p>
            {/each}
          {/if}
        </div>
        {#if errors.media}<p class="hint err" role="alert">{errors.media}</p>{:else}<p class="hint">Read once when the switcher starts or the input is saved, fitted within the program; its transparency is kept.</p>{/if}
      </div>
    {:else if form.kind === "colour"}
      <div class="field">
        <span class="lbl">Colour</span>
        <ColorWell label="Colour" showHex value={form.colour} onchange={(v) => ((form.colour = v), clear("colour"))} />
        {#if errors.colour}<p class="hint err" role="alert">{errors.colour}</p>{/if}
      </div>
    {:else if form.kind === "screen"}
      <div class="field">
        <span class="lbl">Vesper screen</span>
        <div class="pick" role="listbox" aria-label="Screens" data-testid="screen-choices">
          {#each screens as s (s.id)}
            <button type="button" role="option" aria-selected={form.screen === s.id} class:on={form.screen === s.id} onclick={() => ((form.screen = s.id), clear("screen"), suggest(s.name ?? ""))}>
              <span class="sn">{s.name ?? "Screen"}</span><span class="sd">{[s.size ? `${s.size.width}×${s.size.height}` : null, s.enabled === false ? "off" : null].filter(Boolean).join(" · ")}</span>
            </button>
          {:else}
            <p class="none">This server has no screens.</p>
          {/each}
        </div>
        {#if errors.screen}<p class="hint err" role="alert">{errors.screen}</p>{:else}<p class="hint">Rendered here and handed to the switcher with no network hop, its transparency keyed: a lower-third screen keys over a camera. A screen that is off shows nothing.</p>{/if}
      </div>
    {:else if form.kind === "title"}
      <div class="field">
        <span class="lbl">Style</span>
        <Segmented label="Title style" size="sm" options={TITLE_STYLES} value={form.style} onchange={(s: TitleStyle) => (form.style = s)} />
      </div>
      <Field label="Text" for="in-text" error={errors.text}>
        <input id="in-text" type="text" maxlength={200} bind:value={form.text} oninput={() => clear("text")} placeholder="Speaker's name" aria-invalid={!!errors.text} />
      </Field>
      <Field label="Second line" for="in-subtext" error={errors.subtext} hint="Smaller, under the text. Empty: one line. Operators change both lines live.">
        <input id="in-subtext" type="text" maxlength={200} bind:value={form.subtext} oninput={() => clear("subtext")} placeholder="Their role" aria-invalid={!!errors.subtext} />
      </Field>
      <div class="row3">
        <Field label="Font" for="in-font" error={errors.font}>
          <Select id="in-font" options={fontOptions} value={form.font} onchange={(v: string) => ((form.font = v), clear("font"))} />
        </Field>
        <div class="field">
          <span class="lbl">Text colour</span>
          <ColorWell label="Text colour" value={form.textColour || "#ffffff"} onchange={(v) => ((form.textColour = v), clear("textColour"))} />
          {#if errors.textColour}<p class="hint err" role="alert">{errors.textColour}</p>{/if}
        </div>
        <div class="field">
          <span class="lbl">Band</span>
          <div class="band">
            <Select
              label="Band"
              options={[
                { value: "", label: "Style's band" },
                { value: "none", label: "None" },
                { value: "colour", label: "Colour" },
              ]}
              value={form.background === "" || form.background === "none" ? form.background : "colour"}
              onchange={(v: string) => ((form.background = v === "colour" ? "#16285a" : v), clear("background"))}
            />
            {#if form.background && form.background !== "none"}
              <ColorWell label="Band colour" value={form.background.slice(0, 7)} onchange={(v) => ((form.background = v), clear("background"))} />
            {/if}
          </div>
          {#if errors.background}<p class="hint err" role="alert">{errors.background}</p>{/if}
        </div>
      </div>
      <div class="title-preview {form.style}" aria-hidden="true">
        <span class="tband" style:background={form.background === "none" ? "transparent" : form.background || "rgba(12,13,16,0.78)"} style:color={form.textColour || "#fff"} style:font-family={form.font || "inherit"}>
          <span class="t1">{form.text || "Text"}</span>
          {#if form.subtext}<span class="t2">{form.subtext}</span>{/if}
        </span>
      </div>
    {:else}
      <div class="row2">
        <Field label="Camera" for="in-camera" error={errors.camera}>
          <Select
            id="in-camera"
            options={[{ value: "", label: "Pick a camera" }, ...cameras.map((c) => ({ value: c.id, label: c.name }))]}
            value={form.camera}
            onchange={(v: string) => ((form.camera = v), clear("camera"), suggest(`${cameras.find((c) => c.id === v)?.name ?? ""} preset ${form.preset}`.trim()))}
          />
        </Field>
        <Field label="Preset" for="in-preset" error={errors.preset}>
          <Select
            id="in-preset"
            options={presetOptions.map((p) => {
              const name = camera?.presets.find((x) => String(x.number) === p.value)?.name;
              return name ? { ...p, label: `${p.value} · ${name}` } : p;
            })}
            value={String(form.preset)}
            onchange={(v: string) => ((form.preset = Number(v)), clear("preset"))}
          />
        </Field>
      </div>
      <p class="hint">Shows the camera. The switcher moves it to the preset when a scene showing this input goes to preview (not while the camera is on air another way) or straight to program.</p>
    {/if}

    {#if general}<p class="error" role="alert">{general}</p>{/if}
  </form>
  {#snippet footer()}
    <Button onclick={onclose}>Cancel</Button>
    <Button type="submit" form="input-form" variant="primary" disabled={busy}>
      {#if busy}<Loader size={14} class="spin" />{/if}
      {input ? "Save" : titleOnly ? "Add title" : "Add input"}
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
    min-width: 0;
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
  .pick,
  .images {
    align-self: stretch;
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: min(170px, 20vh);
    overflow-y: auto;
    padding: 4px;
    border-radius: var(--r);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .pick button {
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
  .pick button:hover,
  .images button:hover {
    background: var(--surface-raised);
  }
  .pick button.on,
  .images button.on {
    background: var(--accent-sel);
  }
  .images {
    flex-direction: row;
    flex-wrap: wrap;
    max-height: min(220px, 26vh);
    gap: 6px;
  }
  .img {
    width: 120px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 4px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--text);
    font-size: var(--fs-xs);
    text-align: left;
  }
  .img img {
    width: 100%;
    aspect-ratio: 16 / 9;
    object-fit: cover;
    border-radius: var(--r-xs);
    background: #000;
  }
  .img span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sn {
    font-weight: 600;
  }
  .sd {
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .none {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 5px 8px;
    font-size: var(--fs-sm);
    color: var(--text-meta);
  }
  .row2,
  .row3 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 160px;
    gap: 12px;
    align-items: start;
  }
  .row3 {
    grid-template-columns: minmax(0, 1fr) auto auto;
  }
  .band {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .title-preview {
    position: relative;
    aspect-ratio: 16 / 9;
    max-height: 160px;
    border-radius: var(--r);
    background: linear-gradient(160deg, #2e3a30, #1b1d22);
    overflow: hidden;
    border: 1px solid var(--line);
  }
  .tband {
    position: absolute;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 12px;
  }
  .lowerThird .tband {
    left: 6%;
    bottom: 12%;
    max-width: 60%;
  }
  .centre .tband {
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    align-items: center;
  }
  .top .tband {
    left: 0;
    right: 0;
    top: 0;
    align-items: center;
  }
  .t1 {
    font-weight: 700;
    font-size: 15px;
  }
  .t2 {
    font-size: 11px;
    opacity: 0.85;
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
