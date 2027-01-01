<script lang="ts">
  // Config (the owner's design, CantorConfig; the minimum built): a section list on the left and
  // the section on the right. Admins change it; operators see it (read-only). Changes go to the
  // desk at once (no Save), but for the custom layers (Save layers) and the block size (Apply &
  // restart audio: the desk stops for a moment).
  import { onMount } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Radio from "lucide-svelte/icons/radio";
  import type { CantorCommand, CantorLayer, CantorRecallScope, CantorSources } from "$protocol";
  import { audioOutputs, canChooseOutput, isTauri, type AudioOutputDevice, type ServiceQuestion } from "@vesper/client";
  import Button from "@vesper/ui/Button.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import { readSources } from "../cantorApi";
  import ServiceQuestionDialog from "../ServiceQuestionDialog.svelte";
  import SurfacesCard from "./SurfacesCard.svelte";
  import RoutingPage from "../routing/RoutingPage.svelte";
  import { sectionFromHash } from "../logic";
  import { PHONES_DEVICE_KEY, PHONES_OUTPUT_KEY, pcAudio, phonesDevice } from "../pcAudio.svelte";
  import { tauriPhonesBackend } from "../phonesBackend";
  import { safeNames } from "../console/desk";
  import { LOAD_POLL_MS, heaviest, loadTitle, pctText, pluginLoads, totalLoad } from "../console/pluginLoad";
  import { listenerKind, readMixes, endpointNameProblem, addEndpointCmds } from "../routing/routing";
  import {
    BLOCKS,
    COLOURS,
    LIMITER_MIN_DB,
    MAX_NAME,
    NAME_FAMILIES,
    NET_WAIT_MAX_MS,
    SECTIONS,
    sectionOf,
    addSourceCmd,
    auxNames,
    blockText,
    fedInputs,
    identifyInputCmd,
    identifyReceiverCmd,
    layersCmd,
    layersProblem,
    nameCmd,
    nameRows,
    netWaitCmd,
    newLayerName,
    outputLimiterCmd,
    playedInputs,
    readClock,
    readNetWait,
    recallDefaultsCmd,
    removeSourceCmd,
    scopeText,
    shortWaits,
    soundPlaces,
    shortWaitText,
    sourceRouted,
    stripKeyOf,
    talkbackChannel,
    toggleStrip,
    toggleWedge,
    type NameFamily,
    type SectionId,
  } from "./config";

  let { readOnly = false }: { readOnly?: boolean } = $props();

  let section = $state<SectionId>(sectionOf(typeof location !== "undefined" ? sectionFromHash(location.hash) : ""));
  /** Goes to a section (kept in the URL hash, so a reload stays there). */
  function goSection(id: SectionId) {
    section = id;
    if (typeof location !== "undefined") history.replaceState(null, "", `#config/${id}`);
  }
  /** The question open before Cantor is turned off, and its answer. */
  let question = $state.raw<{ q: ServiceQuestion; answer: (yes: boolean) => void } | null>(null);
  const ask = (q: ServiceQuestion) =>
    new Promise<boolean>((done) => {
      question = {
        q,
        answer: (yes) => {
          question = null;
          done(yes);
        },
      };
    });
  async function turnOff() {
    if (readOnly || busy) return;
    busy = true;
    try {
      await session.turnOff(ask);
    } catch (e) {
      toasts.error("The desk didn't turn off", e);
    } finally {
      busy = false;
    }
  }
  let busy = $state(false);
  let status = $derived(session.cantor);
  let desk = $derived(session.desk);

  /** Runs commands (`anyone`: also for operators, e.g. Identify; else admins only). */
  async function run(cmds: CantorCommand[], what: string, anyone = false): Promise<boolean> {
    if ((readOnly && !anyone) || !cmds.length) return false;
    busy = true;
    try {
      await session.command(cmds);
      return true;
    } catch (e) {
      toasts.error(what, e);
      return false;
    } finally {
      busy = false;
    }
  }

  // ---- Inputs & outputs ----
  let mixes = $derived(readMixes(desk, session.busSources));
  let fed = $derived(fedInputs(desk));
  let sources = $state<CantorSources | null>(null);
  let sourcesError = $state<string | null>(null);
  async function loadSources() {
    const conn = session.conn;
    if (!conn) return;
    try {
      sources = await readSources(conn);
      sourcesError = null;
    } catch (e) {
      sourcesError = e instanceof Error ? e.message : String(e);
    }
  }
  async function addSource(name: string, channels: number) {
    if (!sources) return;
    const r = addSourceCmd(sources, { name, channels }, playedInputs(desk));
    if ("error" in r) return toasts.push("warning", r.error);
    const last = r.first + Math.max(1, Math.min(channels || 1, sources.inputs)) - 1;
    if (await run([r.cmd], `${name} wasn't added`)) {
      toasts.push("info", `${name} is on desk input${last > r.first ? `s ${r.first}–${last}` : ` ${r.first}`}: give channels ${last > r.first ? "those inputs" : "that input"} in Routing.`);
      void loadSources();
    }
  }
  async function takeOff(name: string) {
    const cmd = sources && removeSourceCmd(sources, { name });
    if (cmd && (await run([cmd], `${name} wasn't taken off`))) void loadSources();
  }
  let newOut = $state("");
  let newOutProblem = $derived(endpointNameProblem(newOut, mixes.endpoints.map((e) => e.name)));
  async function addOutput() {
    if (newOutProblem) return;
    if (await run(addEndpointCmds(mixes, session.busSources, newOut, "main"), "The output wasn't added")) newOut = "";
  }
  let renames = $state<Record<string, string>>({});
  function renameOutput(id: string, old: string) {
    const to = (renames[id] ?? old).trim();
    if (to === old) return;
    const problem = endpointNameProblem(to, mixes.endpoints.filter((e) => e.id !== id).map((e) => e.name));
    if (problem) {
      toasts.push("warning", problem);
      renames[id] = old;
      return;
    }
    void run([{ cmd: "endpoint", body: { id, name: to } }], "The output wasn't renamed");
  }
  let removing = $state<string | null>(null);

  // ---- Desk ----
  let family = $state<NameFamily>("channels");
  let rows = $derived(nameRows(desk, family));
  let colourFor = $state<string | null>(null);
  function setName(key: string, name: string, old: string) {
    if (name.trim() === old) return;
    void run([nameCmd(key, { name })], "The name didn't change");
  }
  let layers = $state<CantorLayer[]>([]);
  let layersDirty = $state(false);
  $effect(() => {
    // The kept layers, unless being edited.
    const kept = status?.layers ?? [];
    if (!layersDirty) layers = kept.map((l) => ({ name: l.name, strips: [...l.strips] }));
  });
  let layerAt = $state(0);
  let layerProblem = $derived(layersProblem(layers));
  function editLayers(next: CantorLayer[]) {
    layers = next;
    layersDirty = true;
  }
  async function saveLayers() {
    if (layerProblem) return;
    if (await run([layersCmd(layers)], "The layers weren't saved")) layersDirty = false;
  }
  let channelNames = $derived(nameRows(desk, "channels"));
  let dcaNames = $derived(nameRows(desk, "dca"));

  // ---- Monitoring & IEM ----
  let tbChannel = $derived(talkbackChannel(desk));
  let auxes = $derived(auxNames(desk));
  let outputs = $state<AudioOutputDevice[]>([]);
  let phonesOutput = $state("");
  // The desktop app plays the headphones itself (IDN media) on a device it lists; a browser
  // plays them on one it lets the page choose (Chromium, WebView2), else on the default.
  const shellOutputs = isTauri();
  const chooseOutput = shellOutputs || canChooseOutput();
  let outputsProblem = $state<string | null>(null);
  async function pickOutput(id: string) {
    phonesOutput = id;
    try {
      localStorage.setItem(shellOutputs ? PHONES_DEVICE_KEY : PHONES_OUTPUT_KEY, id);
    } catch {
      /* private mode */
    }
    if (shellOutputs) pcAudio.phones?.outputChanged();
    else await pcAudio.phones?.setWebOutput(id);
  }
  async function loadOutputs() {
    if (!shellOutputs) {
      if (chooseOutput) outputs = await audioOutputs();
      return;
    }
    try {
      outputs = await tauriPhonesBackend().outputs();
      outputsProblem = null;
    } catch (e) {
      outputs = [{ id: "", label: "This computer's default output" }];
      outputsProblem = `The sound devices couldn't be listed: ${String(e instanceof Error ? e.message : e)}`;
    }
  }

  // ---- Snapshots ----
  let scope = $derived<CantorRecallScope>(status?.recallScope ?? { channels: true, buses: true, outputs: true });
  let safes = $derived(session.deskView ? safeNames(session.deskView) : []);
  function setScope(patch: Partial<CantorRecallScope>) {
    void run([recallDefaultsCmd({ ...scope, ...patch })], "The recall scope didn't change");
  }

  // ---- Engine ----
  let clock = $derived(readClock(desk));
  let runningBlock = $derived(typeof (desk as { block?: unknown } | null)?.block === "number" ? ((desk as { block: number }).block) : null);
  let blockChoice = $state<string>("");
  let wantedBlock = $derived(Number(blockChoice || status?.block || 64));
  async function applyBlock() {
    if (readOnly) return;
    busy = true;
    try {
      await session.setBlock(wantedBlock);
      toasts.push("info", `The desk runs ${wantedBlock}-sample blocks.`);
      blockChoice = "";
    } catch (e) {
      toasts.error("The block size didn't change", e);
    } finally {
      busy = false;
    }
  }
  let limiter = $derived(status?.outputLimiter ?? { on: false, ceilingDb: -1 });
  let netWait = $derived(readNetWait(desk));
  let tooShort = $derived(shortWaitText(shortWaits(desk)));
  let places = $derived(soundPlaces(desk));
  let loads = $derived(pluginLoads(desk));
  let heavyOnes = $derived(heaviest(loads, session.deskView));
  let allPlugins = $derived(totalLoad(desk));
  // The network's and the plugins' figures change without an event: read again while they show.
  $effect(() => {
    if (section !== "engine") return;
    const t = setInterval(() => void session.reread(), LOAD_POLL_MS);
    return () => clearInterval(t);
  });
  /** A number field's change: sent unless it is empty; the field then shows what the desk has. */
  async function numberChange(ev: Event, now: () => number, send: (v: number) => CantorCommand, what: string) {
    const input = ev.currentTarget as HTMLInputElement;
    if (input.value.trim() !== "" && Number.isFinite(input.valueAsNumber)) await run([send(input.valueAsNumber)], what);
    input.value = String(now());
  }
  onMount(() => {
    void loadSources();
    const t = setInterval(() => section === "io" && void loadSources(), 5000);
    try {
      phonesOutput = shellOutputs ? phonesDevice() : (localStorage.getItem(PHONES_OUTPUT_KEY) ?? "");
    } catch {
      /* private mode */
    }
    void loadOutputs();
    return () => clearInterval(t);
  });
</script>

<section class="page" data-testid="page-config" aria-label="Config">
  <nav class="side" aria-label="Config sections">
    {#each SECTIONS as s (s.id)}
      <button type="button" class="sec" class:on={section === s.id} aria-current={section === s.id ? "page" : undefined} data-testid={`config-${s.id}`} onclick={() => goSection(s.id)}>
        <span class="l">{s.label}</span>
        <span class="h">{s.hint}</span>
      </button>
    {/each}
    {#if readOnly}<p class="ro" data-testid="config-readonly">A site admin changes these; operators see them.</p>{/if}
  </nav>

  {#if section === "routing"}
    <div class="routing"><RoutingPage {readOnly} /></div>
  {:else}
  <div class="content">
    {#if section === "io"}
      <h2>Inputs & outputs</h2>
      <div class="cols">
        <div class="card">
          <h3>Sources found on IDN <button type="button" class="icon" aria-label="Look again" onclick={() => void loadSources()}><RefreshCw size={13} /></button></h3>
          {#if sourcesError}
            <p class="meta">The sources couldn't be read: {sourcesError}</p>
          {:else if !sources}
            <p class="meta">Looking…</p>
          {:else if sources.problem}
            <p class="meta" data-testid="sources-problem">The desk can't take sources from the network now: {sources.problem}.</p>
          {:else if !sources.site && !sources.sources.length}
            <p class="meta">This server isn't in a site yet, so there are no IDN sources to list. Join a site in Vesper Launcher, then they show here.</p>
          {:else if !sources.sources.length}
            <p class="meta">No audio sources on the network right now.</p>
          {:else}
            <ul class="list" data-testid="idn-sources">
              {#each sources.sources as src (src.name)}
                {@const on = sourceRouted(sources, src)}
                <li>
                  <div class="grow">
                    <div class="nm">{src.device || src.name}</div>
                    <div class="meta">{src.name} · {src.channels ? `${src.channels} ch` : "channels not known"}{src.machine ? ` · on ${src.machine}` : ""}</div>
                  </div>
                  {#if on}
                    <span class="badge">On the desk</span>
                    <Button size="sm" disabled={readOnly || busy} onclick={() => void takeOff(src.name)}>Take off</Button>
                  {:else}
                    <Button size="sm" icon={Plus} disabled={readOnly || busy} onclick={() => void addSource(src.name, src.channels)}>Add</Button>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
          <h3>Desk inputs in use</h3>
          {#if fed.length}
            <ul class="list compact" data-testid="fed-inputs">
              {#each fed as f (f.input)}
                <li>
                  <span class="num">{f.input}</span>
                  <span class="grow">{f.label}</span>
                  {#if f.idn}<button type="button" class="mini" onclick={() => void run([identifyInputCmd(f.input)], "Identify didn't reach it", true)}>Identify</button>{/if}
                </li>
              {/each}
            </ul>
          {:else}
            <p class="meta">Nothing is routed to the desk yet.</p>
          {/if}
        </div>

        <div class="card">
          <h3>Named outputs</h3>
          <p class="meta">Each is its own IDN output (“Cantor <i>name</i>” on the network) that speakers, sound cards and computers listen to. Which mixes each carries, its delay and its level are in Routing ▸ Mixes.</p>
          <ul class="list" data-testid="config-endpoints">
            {#each mixes.endpoints as e (e.id)}
              <li class="ep">
                <div class="grow">
                  <input
                    class="field"
                    value={renames[e.id] ?? e.name}
                    aria-label={`${e.name}: name`}
                    maxlength="40"
                    disabled={readOnly}
                    oninput={(ev) => (renames[e.id] = (ev.currentTarget as HTMLInputElement).value)}
                    onchange={() => renameOutput(e.id, e.name)}
                  />
                  <div class="listeners">
                    {#each e.listeners as l (l.name)}
                      <span class="lst">
                        <span class="k">{listenerKind(l.kind)}</span>
                        {l.name}{l.transport ? ` · ${l.transport}` : ""}
                        <button type="button" class="mini" onclick={() => void run([identifyReceiverCmd(e.id, l.name)], "Identify didn't reach it", true)}>Identify</button>
                      </span>
                    {:else}
                      <span class="meta">Nobody listening</span>
                    {/each}
                  </div>
                </div>
                {#if removing === e.id}
                  <Button size="sm" variant="danger" onclick={() => ((removing = null), void run([{ cmd: "endpoint_remove", body: { id: e.id } }], "The output wasn't removed"))}>Remove</Button>
                  <Button size="sm" onclick={() => (removing = null)}>Keep</Button>
                {:else}
                  <button type="button" class="icon" aria-label={`Remove ${e.name}`} disabled={readOnly} onclick={() => (removing = e.id)}><Trash size={14} /></button>
                {/if}
              </li>
            {:else}
              <li class="meta">None yet.</li>
            {/each}
          </ul>
          <form
            class="addrow"
            onsubmit={(ev) => {
              ev.preventDefault();
              void addOutput();
            }}
          >
            <input class="field" bind:value={newOut} placeholder="New output (e.g. Lobby)" aria-label="New output's name" maxlength="40" disabled={readOnly} />
            <Button size="sm" type="submit" icon={Plus} disabled={readOnly || busy || !!newOutProblem} data-testid="config-add-output">Add</Button>
          </form>
          {#if newOut && newOutProblem}<p class="err">{newOutProblem}</p>{/if}
          <p class="meta">A new output starts with the main mix.</p>
        </div>
      </div>
    {:else if section === "desk"}
      <h2>Desk</h2>
      <div class="card">
        <h3>Names and colours</h3>
        <Segmented label="What to name" size="sm" bind:value={family} options={NAME_FAMILIES.map((f) => ({ value: f.id, label: f.label }))} />
        <div class="names" data-testid="config-names">
          {#each rows as r (r.key)}
            <div class="namerow">
              <span class="num">{r.label}</span>
              <button
                type="button"
                class="swatch"
                style:background={r.color || "transparent"}
                aria-label={`${r.label}: colour`}
                disabled={readOnly}
                onclick={() => (colourFor = colourFor === r.key ? null : r.key)}
              ></button>
              <input
                class="field"
                value={r.name}
                placeholder={r.label}
                maxlength={MAX_NAME}
                aria-label={`${r.label}: name`}
                disabled={readOnly}
                onchange={(ev) => setName(r.key, (ev.currentTarget as HTMLInputElement).value, r.name)}
              />
              {#if colourFor === r.key}
                <div class="palette" role="group" aria-label={`${r.label}: colours`}>
                  {#each COLOURS as c (c)}
                    <button
                      type="button"
                      class="swatch"
                      class:none={!c}
                      class:sel={c === r.color}
                      style:background={c || "transparent"}
                      aria-label={c || "No colour"}
                      onclick={() => ((colourFor = null), void run([nameCmd(r.key, { color: c })], "The colour didn't change"))}
                    ></button>
                  {/each}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      </div>
      <div class="card">
        <h3>Custom layers</h3>
        <p class="meta">Fader layers of your own on the Console, beside Inputs 1–16, 17–32 and the DCAs: the worship leader's channels, the speech mics… Pick strips in the order they should stand.</p>
        <div class="layers">
          <div class="layerlist" role="listbox" aria-label="Custom layers">
            {#each layers as l, i (i)}
              <button type="button" role="option" class="layerbtn" class:on={layerAt === i} aria-selected={layerAt === i} onclick={() => (layerAt = i)}>
                <span>{l.name || "(no name)"}</span><span class="meta">{l.strips.length}</span>
              </button>
            {/each}
            <Button size="sm" icon={Plus} disabled={readOnly || layers.length >= 16} onclick={() => (editLayers([...layers, { name: newLayerName(layers), strips: [] }]), (layerAt = layers.length - 1))} data-testid="add-layer">Add layer</Button>
          </div>
          {#if layers[layerAt]}
            {@const l = layers[layerAt]!}
            {@const keys = l.strips.map(stripKeyOf)}
            <div class="layeredit" data-testid="layer-edit">
              <div class="addrow">
                <input
                  class="field"
                  value={l.name}
                  maxlength="32"
                  aria-label="Layer name"
                  disabled={readOnly}
                  oninput={(ev) => editLayers(layers.map((x, i) => (i === layerAt ? { ...x, name: (ev.currentTarget as HTMLInputElement).value } : x)))}
                />
                <button type="button" class="icon" aria-label={`Remove ${l.name}`} disabled={readOnly} onclick={() => (editLayers(layers.filter((_, i) => i !== layerAt)), (layerAt = Math.max(0, layerAt - 1)))}><Trash size={14} /></button>
              </div>
              <div class="picks" role="group" aria-label="Channels">
                {#each channelNames as c, i (c.key)}
                  {@const at = keys.indexOf(c.key)}
                  <button type="button" class="pick" class:on={at >= 0} aria-pressed={at >= 0} disabled={readOnly} title={c.name || c.label} onclick={() => editLayers(layers.map((x, j) => (j === layerAt ? toggleStrip(x, c.key) : x)))}>
                    <span class="pn">{i + 1}</span><span class="pl">{c.name || c.label}</span>{#if at >= 0}<span class="ord">{at + 1}</span>{/if}
                  </button>
                {/each}
              </div>
              <div class="picks dcas" role="group" aria-label="DCAs">
                {#each dcaNames as c (c.key)}
                  {@const at = keys.indexOf(c.key)}
                  <button type="button" class="pick" class:on={at >= 0} aria-pressed={at >= 0} disabled={readOnly} onclick={() => editLayers(layers.map((x, j) => (j === layerAt ? toggleStrip(x, c.key) : x)))}>
                    <span class="pn">DCA</span><span class="pl">{c.name || c.label}</span>{#if at >= 0}<span class="ord">{at + 1}</span>{/if}
                  </button>
                {/each}
              </div>
            </div>
          {:else}
            <p class="meta">No custom layers yet.</p>
          {/if}
        </div>
        <div class="addrow end">
          {#if layerProblem && layersDirty}<span class="err">{layerProblem}</span>{/if}
          {#if layersDirty}<Button size="sm" onclick={() => ((layersDirty = false), (layers = (status?.layers ?? []).map((x) => ({ ...x, strips: [...x.strips] }))))}>Discard</Button>{/if}
          <Button size="sm" variant="primary" disabled={readOnly || busy || !layersDirty || !!layerProblem} onclick={() => void saveLayers()} data-testid="save-layers">Save layers</Button>
        </div>
      </div>
    {:else if section === "monitoring"}
      <h2>Monitoring & IEM</h2>
      <div class="cols">
        <div class="card">
          <h3>Talkback</h3>
          <label class="row">
            <span>Talkback microphone's channel</span>
            <Select
              label="Talkback microphone's channel"
              value={String(tbChannel)}
              disabled={readOnly || busy}
              options={[{ value: "0", label: "None" }, ...channelNames.map((c, i) => ({ value: String(i + 1), label: `${i + 1} · ${c.name || c.label}` }))]}
              onchange={(v) => void run([{ cmd: "talkback_channel", body: { n: Number(v) } }], "The talkback channel didn't change")}
            />
          </label>
          <p class="meta">The engineer's microphone from this computer plays on it (muted on the desk: heard only while talking).</p>
          <h3>Wedges</h3>
          <p class="meta">The aux buses that feed the stage's wedges: Talk ▸ Wedges talks into these.</p>
          <div class="wedges" data-testid="config-wedges">
            {#each auxes as a, i (i)}
              {@const on = (status?.wedges ?? []).includes(i + 1)}
              <label class="wedge" class:on>
                <input type="checkbox" checked={on} disabled={readOnly || busy} onchange={(ev) => void run([{ cmd: "wedges", body: { aux: toggleWedge(status?.wedges ?? [], i + 1, (ev.currentTarget as HTMLInputElement).checked) } }], "The wedges didn't change")} />
                <span class="pn">{i + 1}</span>{a}
              </label>
            {/each}
          </div>
        </div>
        <div class="card">
          <h3>Headphones on this computer</h3>
          {#if chooseOutput}
            <label class="row">
              <span>Output</span>
              <Select label="Headphones output" value={phonesOutput} options={outputs.map((o) => ({ value: o.id, label: o.label }))} onchange={(v) => void pickOutput(v)} data-testid="phones-output" />
            </label>
            {#if outputsProblem}<p class="meta">{outputsProblem}</p>{/if}
            <p class="meta">Kept for this computer only. The desk's headphone bus (PFL/AFL, else the main mix) plays there{shellOutputs ? " as IDN media; when that falls back to web audio, on the default output" : ""}.</p>
          {:else}
            <p class="meta">This computer plays the headphones on its default output (choosing another isn't possible here).</p>
          {/if}
          <h3><Radio size={15} /> In-ear flow</h3>
          <p class="meta">Channels marked IEM (Config ▸ Routing ▸ Inputs) go to the musicians' phones and wired listeners as one flow; each musician mixes their own. {(desk as { iem?: { phones?: unknown[] } } | null)?.iem?.phones?.length ?? 0} phones listening now.</p>
        </div>
      </div>
    {:else if section === "surfaces"}
      <SurfacesCard {readOnly} />
    {:else if section === "snapshots"}
      <h2>Snapshots</h2>
      <div class="cols">
        <div class="card">
          <h3>What a recall takes</h3>
          <div class="switches">
            <Switch label="Channels" showLabel checked={scope.channels} disabled={readOnly || busy} onchange={(v) => setScope({ channels: v })} />
            <Switch label="Buses, DCAs, mute groups, talkback" showLabel checked={scope.buses} disabled={readOnly || busy} onchange={(v) => setScope({ buses: v })} />
            <Switch label="Output patch and delays" showLabel checked={scope.outputs} disabled={readOnly || busy} onchange={(v) => setScope({ outputs: v })} />
          </div>
          <p class="meta" data-testid="scope-text">Now: {scopeText(scope)}. The Console's Recall takes this; a recall safe channel or bus always stays as it is.</p>
          <h3>Default fade</h3>
          <label class="row">
            <span>Faders, sends and pans move over</span>
            <input
              class="field num"
              type="number"
              min="0"
              max="10"
              step="0.1"
              value={status?.defaultFadeS ?? 0.2}
              disabled={readOnly || busy}
              aria-label="Default recall fade, seconds"
              onchange={(ev) => void run([recallDefaultsCmd(undefined, Number((ev.currentTarget as HTMLInputElement).value))], "The fade didn't change")}
            />
            <span>s</span>
          </label>
          <p class="meta">For snapshots that keep no fade of their own (Save in the snapshot menu can set one).</p>
        </div>
        <div class="card">
          <h3>Recall safes</h3>
          {#if safes.length}
            <p>{safes.join(", ")}</p>
          {:else}
            <p class="meta">None: every channel and bus follows a recall.</p>
          {/if}
          <p class="meta">Set them on the Console (Recall safes in the header, or the channel window).</p>
          <h3>Snapshots</h3>
          <p class="meta">{session.deskInfo?.snapshots.length ?? 0} kept on the desk{session.deskInfo?.activeSnapshot ? ` · last recalled: ${session.deskInfo.activeSnapshot}` : ""}.</p>
        </div>
      </div>
    {:else}
      <h2>Engine</h2>
      <div class="cols">
        <div class="card">
          <h3>Clock</h3>
          <p data-testid="clock-now">{clock.text}</p>
          {#if clock.hint}<p class="meta">{clock.hint}</p>{/if}
        </div>
        <div class="card">
          <h3>Block size</h3>
          <label class="row">
            <span>Samples a block</span>
            <Select
              label="Block size"
              value={String(wantedBlock)}
              disabled={readOnly || busy}
              options={BLOCKS.map((b) => ({ value: String(b), label: blockText(b) }))}
              onchange={(v) => (blockChoice = v)}
              data-testid="block-size"
            />
          </label>
          <p class="meta">Smaller is quicker through the desk but harder on the computer; plugins must finish within one block.{runningBlock !== null ? ` Running now: ${runningBlock}.` : ""}</p>
          <div class="addrow end">
            <Button size="sm" variant="primary" disabled={readOnly || busy || (wantedBlock === status?.block && runningBlock === wantedBlock)} onclick={() => void applyBlock()} data-testid="apply-block">Apply & restart audio</Button>
          </div>
          <p class="meta">The desk stops for a moment while it starts again: do it outside a service.</p>
        </div>
        <div class="card" data-testid="output-limiter">
          <h3>Output limiter</h3>
          <Switch
            label="Limit the outputs"
            showLabel
            checked={limiter.on}
            disabled={readOnly || busy}
            onchange={(on) => void run([outputLimiterCmd({ on })], "The output limiter didn't change")}
            data-testid="limiter-on"
          />
          {#if limiter.on}
            <label class="row">
              <span>Never louder than</span>
              <input
                class="field num"
                type="number"
                min={LIMITER_MIN_DB}
                max="0"
                step="0.5"
                value={limiter.ceilingDb}
                disabled={readOnly || busy}
                aria-label="Output limiter ceiling, dBFS"
                data-testid="limiter-ceiling"
                onchange={(ev) => void numberChange(ev, () => limiter.ceilingDb, (ceilingDb) => outputLimiterCmd({ ceilingDb }), "The output limiter didn't change")}
              />
              <span>dBFS</span>
            </label>
          {/if}
          <p class="meta">Stops the outputs from clipping, and makes every output 1 ms later.</p>
        </div>
        <div class="card" data-testid="net-wait">
          <h3>Wait for the network</h3>
          <Segmented
            label="Wait for the network"
            size="sm"
            value={netWait.mode}
            options={[
              { value: "auto", label: "Never lose sound", disabled: readOnly || busy },
              { value: "ceiling", label: "Never later than", disabled: readOnly || busy },
              ...(netWait.mode === "fixed" ? [{ value: "fixed" as const, label: `Always ${netWait.ms} ms`, disabled: true }] : []),
            ]}
            onchange={(v) => v !== "fixed" && void run([netWaitCmd(v)], "The wait for the network didn't change")}
          />
          {#if netWait.mode === "ceiling"}
            <label class="row">
              <span>Wait at most</span>
              <input
                class="field num"
                type="number"
                min="0"
                max={NET_WAIT_MAX_MS}
                step="1"
                value={netWait.ms}
                disabled={readOnly || busy}
                aria-label="Longest wait for the network, ms"
                data-testid="net-wait-ms"
                onchange={(ev) => void numberChange(ev, () => netWait.ms, (ms) => netWaitCmd("ceiling", ms), "The wait for the network didn't change")}
              />
              <span>ms</span>
            </label>
          {/if}
          {#if tooShort}<p class="err" role="status" data-testid="net-wait-short">{tooShort}</p>{/if}
          <p class="meta">
            {#if netWait.mode === "auto"}
              The desk waits as long as each source on the network needs.
            {:else if netWait.mode === "ceiling"}
              The desk waits no longer than this, even when a source needs more: its sound may then drop out.
            {:else}
              The desk always waits this long. It was set outside Vesper.
            {/if}
          </p>
        </div>
        <div class="card" data-testid="sound-lost">
          <h3>Where sound was lost</h3>
          {#if places.length}
            <ul class="list compact" aria-label="Where sound was lost">
              {#each places as p (p.key)}
                <li class="place">
                  <span class="top"><span class="nm grow">{p.name}</span><span class="fine">{[p.lost ? "" : "nothing lost", p.wait].filter(Boolean).join(" · ")}</span></span>
                  {#if p.lost}<span class="lost">{p.lost}</span>{/if}
                </li>
              {/each}
            </ul>
            <p class="meta">Counted since the desk began to play each one. “Waits” is how long it gives the network before it plays a sound.</p>
          {:else}
            <p class="meta">Nothing from the network, and no sound card, on the desk.</p>
          {/if}
        </div>
        <div class="card" data-testid="plugins-load">
          <h3>Plugins</h3>
          {#if allPlugins === null && !heavyOnes.length}
            <p class="meta">No plugins on the desk.</p>
          {:else}
            {#if allPlugins !== null}<p data-testid="plugins-total">All plugins together: {pctText(allPlugins)}</p>{/if}
            {#if heavyOnes.length}
              <ul class="list compact" aria-label="The heaviest plugins">
                {#each heavyOnes as p (`${p.strip}/${p.index}`)}
                  <li title={loadTitle(p)}>
                    <span class="grow"><span class="nm">{p.name}</span> · {p.where}</span>
                    <span class="load" class:heavy={p.heavy}>{pctText(p.pct)}</span>
                  </li>
                {/each}
              </ul>
            {/if}
            <p class="meta">How much of the time for each block of sound they take. A bigger block size gives them more.</p>
          {/if}
        </div>
        <div class="card">
          <h3>Sound desk</h3>
          <p class="meta">The desk runs inside this Vesper server. Turned off, it stops mixing: everything that plays through it goes silent. Its channels, routing and snapshots are kept for when it is turned on again.</p>
          <div class="addrow end">
            <Button size="sm" variant="danger" disabled={readOnly || busy} onclick={() => void turnOff()} data-testid="desk-off">Turn the desk off…</Button>
          </div>
        </div>
      </div>
    {/if}
  </div>
  {/if}
</section>

{#if question}
  {#key question}<ServiceQuestionDialog q={question.q} onanswer={question.answer} />{/key}
{/if}

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .side {
    flex: none;
    width: 230px;
    border-right: 1px solid var(--line);
    background: var(--surface-panel);
    padding: 10px 8px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow: auto;
  }
  .sec {
    text-align: left;
    background: none;
    border: 0;
    border-radius: var(--r);
    padding: 8px 10px;
    color: var(--text-2);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .sec:hover {
    background: var(--surface-raised);
  }
  .sec.on {
    background: var(--accent-sel);
    color: var(--text);
  }
  .sec .l {
    font-weight: 600;
  }
  .sec .h {
    font-size: 11.5px;
    color: var(--text-meta);
  }
  .ro {
    margin: 12px 10px 0;
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .routing {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .content {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px 24px;
  }
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
  }
  h3 {
    margin: 14px 0 8px;
    font-size: 13px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  h3:first-child {
    margin-top: 0;
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
    gap: 14px;
    align-items: start;
  }
  .card {
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 14px;
    margin-bottom: 14px;
  }
  .meta {
    color: var(--text-meta);
    font-size: 12px;
    margin: 4px 0;
  }
  p {
    margin: 4px 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .list li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r);
    background: var(--surface-raised);
  }
  .list.compact li {
    padding: 3px 8px;
    font-size: 12px;
  }
  .list li.ep {
    align-items: flex-start;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .nm {
    font-weight: 600;
  }
  .num {
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
    min-width: 24px;
    font-size: 12px;
  }
  .badge {
    font-size: 11px;
    color: var(--ok-text);
    background: var(--ok-bg);
    border-radius: var(--r-xs);
    padding: 2px 6px;
  }
  .field {
    width: 100%;
    box-sizing: border-box;
  }
  .field.num {
    width: 70px;
  }
  .listeners {
    display: flex;
    flex-direction: column;
    gap: 3px;
    margin-top: 6px;
  }
  .lst {
    font-size: 12px;
    color: var(--text-2);
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .lst .k {
    font-size: 10px;
    color: var(--text-meta);
    text-transform: uppercase;
    min-width: 70px;
  }
  .mini {
    font-size: 11px;
    padding: 2px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line-strong);
    background: var(--surface-overlay);
    color: var(--text);
    cursor: pointer;
  }
  .mini:disabled,
  .icon:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .icon {
    background: none;
    border: 0;
    color: var(--text-label);
    cursor: pointer;
    padding: 4px;
    display: inline-flex;
  }
  .addrow {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 8px;
  }
  .addrow.end {
    justify-content: flex-end;
  }
  .err {
    color: var(--danger-text);
    font-size: 12px;
  }
  .list.compact li.place {
    flex-direction: column;
    align-items: stretch;
    gap: 1px;
  }
  .place .top {
    display: flex;
    gap: 8px;
  }
  .place .lost {
    color: var(--warn);
  }
  .place .fine {
    color: var(--text-dim);
  }
  .load {
    font-variant-numeric: tabular-nums;
    color: var(--text-meta);
  }
  .load.heavy {
    color: var(--danger-text);
    font-weight: 700;
  }
  .names {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 6px 14px;
    margin-top: 10px;
  }
  .namerow {
    display: flex;
    align-items: center;
    gap: 8px;
    position: relative;
  }
  .namerow .num {
    min-width: 76px;
  }
  .swatch {
    flex: none;
    width: 18px;
    height: 18px;
    border-radius: 4px;
    border: 1px solid var(--line-strong);
    cursor: pointer;
    padding: 0;
  }
  .swatch.none {
    background: repeating-linear-gradient(45deg, transparent 0 3px, var(--line-strong) 3px 4px) !important;
  }
  .swatch.sel {
    box-shadow: 0 0 0 2px var(--accent-ring);
  }
  .palette {
    position: absolute;
    top: 24px;
    left: 80px;
    z-index: 5;
    display: flex;
    gap: 4px;
    padding: 6px;
    background: var(--surface-overlay);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-card);
    box-shadow: var(--shadow-menu);
  }
  .layers {
    display: flex;
    gap: 14px;
    margin-top: 8px;
  }
  .layerlist {
    flex: none;
    width: 190px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .layerbtn {
    display: flex;
    justify-content: space-between;
    text-align: left;
    background: var(--surface-raised);
    border: 1px solid transparent;
    border-radius: var(--r);
    padding: 6px 8px;
    color: var(--text);
    cursor: pointer;
  }
  .layerbtn.on {
    border-color: var(--accent);
    background: var(--accent-sel);
  }
  .layeredit {
    flex: 1;
    min-width: 0;
  }
  .picks {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(120px, 1fr));
    gap: 4px;
    margin-top: 8px;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 6px;
    text-align: left;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    padding: 4px 6px;
    color: var(--text-2);
    cursor: pointer;
    font-size: 12px;
    min-width: 0;
  }
  .pick.on {
    background: var(--accent-sel);
    border-color: var(--accent);
    color: var(--text);
  }
  .pn {
    color: var(--text-meta);
    font-size: 10.5px;
    min-width: 18px;
  }
  .pl {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ord {
    font-size: 10px;
    font-weight: 700;
    background: var(--accent);
    color: var(--text-strong);
    border-radius: 8px;
    padding: 0 5px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 6px 0;
    font-size: 13px;
    color: var(--text-2);
  }
  .wedges {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 4px;
  }
  .wedge {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    border-radius: var(--r-sm);
    background: var(--surface-raised);
    font-size: 12.5px;
    cursor: pointer;
  }
  .wedge.on {
    background: #1f3d3b;
  }
  .switches {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
</style>
