<script lang="ts">
  // The bus editor (opened from a bus strip's EQ, CantorConsoleB's style, smaller than the
  // channel window): the bus's name and colour, its fader with the meter, Mute and Listen (an
  // aux: before or after the channel faders, mono or stereo), recall safe (admins), and its
  // loudness (main and the stream bus always; an aux, group, matrix, FX return or the headphones once its
  // Loudness switch is on: momentary, short-term and integrated LUFS, with the reset of every
  // integrated reading). Tabs: EQ &
  // dynamics (the six-band EQ as the channel's, the compressor and the limiter with their gain
  // reduction), Graphic EQ (the main, aux, matrix and headphone buses: 31 bands), for a
  // matrix mix, Contents (what goes into it), and for an FX bus, Effect (its rack: FxRack).
  // Previous / Next step through every bus. Feedback (EQ & dynamics, every bus but the headphones): off,
  // detect or notch, the ring heard now ("Feedback 2.47 kHz"), the notches placed (up to six)
  // and "Clear notches", with plain help. Noise suppression (EQ & dynamics, every bus): NoiseCard.
  import type { BusKind } from "./desk";
  import { busCmd, busCode, busDest } from "./commands";
  import { BAND_COLORS, EQ_SHOWN, type Ctl, bandShapes, compPath, freqText, gainText, thresholdX } from "./channel";
  import { onDestroy } from "svelte";
  import { BUS_COLORS, type BusDetail, busDragCmd, busEqBandCmd, busEqPoints, busTogglePointCmd, canMeter, loudnessCmd, loudnessResetCmd, lufsText } from "./bus";
  import { dbText } from "./law";
  import { LUFS_PARTS, busPlace, lufsKey, meterBar, meters as deskMeters } from "./meters";
  import DragValue from "./DragValue.svelte";
  import DynGraph from "./DynGraph.svelte";
  import EqGraph from "./EqGraph.svelte";
  import Fader from "./Fader.svelte";
  import GeqPanel from "./GeqPanel.svelte";
  import MatrixContents from "./MatrixContents.svelte";
  import NoiseCard from "./NoiseCard.svelte";
  import FxRack from "./FxRack.svelte";
  import type { FxBusView, FxReturnTo } from "./fx";
  import Param from "./Param.svelte";
  import Tog from "./Tog.svelte";
  import type { CantorFeedback } from "$protocol";
  import { FEEDBACK_HELP, FEEDBACK_MODES, type FeedbackMode, feedbackClearCmd, feedbackModeCmd, feedbackWarning, hzText } from "./live";

  type Tab = "eq" | "geq" | "contents" | "fx";

  let {
    bus,
    ctl,
    meter,
    grRow,
    outputs,
    matrixNames,
    held,
    fx = null,
    fxReturn = null,
    wedges = [],
    feedback = null,
    onmatrix,
    tab = $bindable("eq"),
    onstep,
    onclose,
  }: {
    bus: BusDetail;
    ctl: Ctl;
    /** Its two meter rows (left, right) in the meters' `out` section. */
    meter: [number, number] | null;
    /** Its row in the meters' `bus_gr` section. */
    grRow: number | null;
    /** The desk outputs it is patched to. */
    outputs: number[];
    /** The desk's bus names, for a matrix's sources (and an FX return's matrix mixes). */
    matrixNames: { main: string; aux: string[]; groups: string[]; fx: string[]; matrix: string[] };
    /** A matrix: the sources the desk holds for it. */
    held: number;
    /** An FX bus: its effect (the Effect page). */
    fx?: FxBusView | null;
    /** An FX bus: where its return is heard. */
    fxReturn?: FxReturnTo | null;
    /** The aux buses (from 1) Config marks as wedges (an FX return's sends name them so). */
    wedges?: number[];
    /** Its feedback now (rings, notches), when it rings or holds notches. */
    feedback?: CantorFeedback | null;
    /** Opens the matrix contents screen. */
    onmatrix?: () => void;
    tab?: Tab;
    onstep: (dir: number) => void;
    onclose: () => void;
  } = $props();

  let keyBase = $derived(`bus:${bus.kind}:${bus.index}`);
  const k = (what: string) => `${keyBase}:${what}`;
  const on = (what: string, desk: boolean) => ctl.shownOn(k(what), desk);
  const val = (what: string, desk: number) => ctl.shown(k(what), desk);
  const patch = (what: string, p: Record<string, unknown>, v: number) => ctl.send(k(what), busCmd(bus.kind, bus.index, p), v);
  const flip = (what: string, desk: boolean, mk: (v: boolean) => Record<string, unknown>) => {
    const v = !on(what, desk);
    patch(what, mk(v), v ? 1 : 0);
  };

  let tabs = $derived(
    [
      ...(bus.kind === "fx" && fx ? [{ id: "fx" as Tab, label: "Effect" }] : []),
      { id: "eq" as Tab, label: "EQ & dynamics" },
      ...(bus.geq ? [{ id: "geq" as Tab, label: "Graphic EQ" }] : []),
      ...(bus.kind === "matrix" ? [{ id: "contents" as Tab, label: "Contents" }] : []),
    ],
  );
  // A tab this bus hasn't (stepping from a matrix to a group): EQ & dynamics.
  let shownTab = $derived(tabs.some((t) => t.id === tab) ? tab : "eq");
  let eqOn = $derived(on("eq_on", bus.eqOn));
  let comp = $derived({
    ...bus.comp,
    on: on("comp.on", bus.comp.on),
    threshold: val("comp.threshold", bus.comp.threshold),
    ratio: val("comp.ratio", bus.comp.ratio),
    knee: val("comp.knee", bus.comp.knee),
  });
  let dest = $derived(busDest(outputs));
  let meters = $derived(meter ? [`out:${meter[0]}`, `out:${meter[1]}`] : []);
  let fader = $derived(val("fader", bus.fader));
  let mute = $derived(on("mute", bus.mute));
  let nameDraft = $state("");
  let nameFor = "";
  // The name field follows the bus (a step to another, a rename elsewhere) unless being typed in.
  let typing = $state(false);
  $effect(() => {
    if (!typing || nameFor !== keyBase) {
      nameDraft = bus.name;
      nameFor = keyBase;
    }
  });
  function commitName() {
    typing = false;
    const n = nameDraft.trim().slice(0, 64);
    if (n && n !== bus.name) ctl.send(k("name"), busCmd(bus.kind, bus.index, { name: n }));
    else nameDraft = bus.name;
  }

  // Loudness: the switch (off by default, a little CPU per metered bus) and the readings, looked
  // at a few times a second.
  let loud = $derived(on("loudness", bus.loudness));
  let place = $derived(busPlace(bus.kind, bus.index));
  let tick = $state(0);
  const ticker = setInterval(() => tick++, 300);
  onDestroy(() => clearInterval(ticker));
  const lufs = (part: 0 | 1 | 2) => {
    void tick;
    // The desk's readings as they come (never a meter bar's fall-back).
    return place === null ? -Infinity : deskMeters.reading(lufsKey(place, part));
  };
  async function resetIntegrated() {
    if (await ctl.run("Resetting the integrated loudness", [loudnessResetCmd()])) deskMeters.forgetIntegrated();
  }
  const resetTip = "Starts every integrated reading again: the main mix's, the stream bus's and every metered bus's (the desk has one reset for all)";

  // Feedback: the mode (a switch held while on its way) and what the desk hears now.
  const FB_VALUES: FeedbackMode[] = ["off", "detect", "notch"];
  let fbMode = $derived(FB_VALUES[Math.round(val("feedback", FB_VALUES.indexOf(bus.feedback)))] ?? bus.feedback);
  let ring = $derived(feedbackWarning(feedback));
  async function clearNotches() {
    await ctl.run(`Clearing ${bus.name}’s notches`, [feedbackClearCmd(bus.kind, bus.index)]);
  }

  const dbf = (v: number) => `${Math.round(v * 10) / 10} dB`;
  const ms = (v: number) => `${Math.round(v * 10) / 10} ms`;
  const cp = (field: string, desk: number) => ({ value: val(`comp.${field}`, desk), onchange: (v: number) => patch(`comp.${field}`, { comp: { [field]: v } }, v) });
  const lp = (field: string, desk: number) => ({ value: val(`limiter.${field}`, desk), onchange: (v: number) => patch(`limiter.${field}`, { limiter: { [field]: v } }, v) });
  const adminTip = "A site admin changes this";
  const kindWords: Record<BusKind, string> = { main: "Main mix", stream: "Stream mix", headphones: "Headphones", aux: "Aux bus", group: "Group", matrix: "Matrix mix", fx: "FX return" };

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }
  function focusIn(node: HTMLElement) {
    const prev = document.activeElement as HTMLElement | null;
    node.focus();
    return { destroy: () => prev?.focus?.() };
  }
</script>

<div class="wrap">
  <button type="button" class="scrim" aria-label="Close the bus editor" tabindex="-1" onclick={onclose}></button>
  <div class="win" role="dialog" aria-modal="true" aria-label={`${bus.name} editor`} tabindex="-1" style:border-top-color={bus.color || "#3a3f4b"} onkeydown={keys} use:focusIn data-testid="bus-window">
    <div class="head">
      <span class="code">{busCode(bus.kind, bus.index)}</span>
      <span class="title">{bus.name}</span>
      <span class="sub" title={dest.tip}>{kindWords[bus.kind]} · {dest.code === "—" ? "not patched to an output" : `outputs ${dest.code}`}</span>
      {#if bus.safe}<span class="safe-badge" title="Recall safe: a snapshot's recall leaves this bus as it is">SAFE</span>{/if}
      <div class="tabs" role="tablist" aria-label="Bus editor page">
        {#each tabs as t (t.id)}
          <button type="button" role="tab" aria-selected={shownTab === t.id} class:on={shownTab === t.id} onclick={() => (tab = t.id)} data-testid={`bw-tab-${t.id}`}>{t.label}</button>
        {/each}
      </div>
      <div class="grow"></div>
      <Tog label="Safe" color="#9a5f1a" on={on("safe", bus.safe)} disabled={!ctl.admin} title={ctl.admin ? "Recall safe: a snapshot's recall leaves this bus as it is" : adminTip} testid="bw-safe" onclick={() => flip("safe", bus.safe, (v) => ({ safe: v }))} />
      <span class="sep" aria-hidden="true"></span>
      <button type="button" class="btn" onclick={() => onstep(-1)}>Previous</button>
      <button type="button" class="btn" onclick={() => onstep(1)}>Next</button>
      <button type="button" class="btn" onclick={onclose}>Close</button>
    </div>

    <div class="body">
      <section class="strip" aria-label="Bus">
        <label class="namef">
          <span>Name</span>
          <input
            type="text"
            maxlength="64"
            bind:value={nameDraft}
            data-testid="bw-name"
            oninput={() => (typing = true)}
            onblur={commitName}
            onkeydown={(e) => {
              if (e.key === "Enter") (e.currentTarget as HTMLInputElement).blur();
              if (e.key === "Escape") {
                typing = false;
                nameDraft = bus.name;
              }
            }}
          />
        </label>
        <div class="colors" role="radiogroup" aria-label="Colour">
          {#each BUS_COLORS as c (c)}
            <button type="button" role="radio" class="sw" class:none={!c} aria-checked={bus.color === c} aria-label={c ? `Colour ${c}` : "No colour"} title={c || "No colour"} style:background={c || "transparent"} onclick={() => ctl.send(k("color"), busCmd(bus.kind, bus.index, { color: c }))}></button>
          {/each}
        </div>
        <div class="fader">
          <Fader db={fader} label={`${bus.name} level`} {meters} dim={mute} onchange={(db) => patch("fader", { fader: db }, db)} />
        </div>
        <span class="db">{dbText(fader)} dB</span>
        <button type="button" class="mute" class:on={mute} aria-pressed={mute} onclick={() => flip("mute", bus.mute, (v) => ({ mute: v }))}>{mute ? "MUTED" : "Mute"}</button>
        <div class="togs">
          {#if bus.kind !== "headphones"}
            <Tog label="Listen" color="#b07a1f" on={on("listen", bus.listen)} title="Hear this bus in the headphones" onclick={() => flip("listen", bus.listen, (v) => ({ listen: v }))} />
          {/if}
          {#if bus.kind === "aux"}
            <Tog label={on("pre", bus.pre) ? "Pre fader" : "Post fader"} on={on("pre", bus.pre)} title="The channels' sends taken before their faders (monitor mixes) or after" onclick={() => flip("pre", bus.pre, (v) => ({ pre: v }))} />
            <Tog label={on("stereo", bus.stereo) ? "Stereo" : "Mono"} on={on("stereo", bus.stereo)} title="A stereo or a mono mix" onclick={() => flip("stereo", bus.stereo, (v) => ({ stereo: v }))} />
          {/if}
        </div>
        {#if canMeter(bus.kind) || loud}
          <div class="loud" data-testid="bw-loudness-box">
            <div class="loudhead">
              <span>Loudness</span>
              {#if canMeter(bus.kind)}
                <Tog label={loud ? "On" : "Off"} color="#2f7d6b" on={loud} title="Meter this bus's loudness (LUFS, EBU R128). Off by default: each metered bus costs the server a little CPU" testid="bw-loudness" onclick={() => ctl.send(k("loudness"), loudnessCmd(bus.kind, bus.index, !loud), loud ? 0 : 1)} />
              {:else}
                <span class="always" title="The desk always meters the main mix and the stream bus">always</span>
              {/if}
            </div>
            {#if loud}
              <div class="lufs" role="group" aria-label={`${bus.name} loudness, LUFS`}>
                {#each LUFS_PARTS as part, i (part)}
                  <span class="lpart" title={`${part[0]!.toUpperCase()}${part.slice(1)} loudness, LUFS`}><span class="lk">{part === "short-term" ? "S" : part[0]!.toUpperCase()}</span><span class="lv" data-testid={`bw-lufs-${i}`}>{lufsText(lufs(i as 0 | 1 | 2))}</span></span>
                {/each}
              </div>
              <button type="button" class="btn lreset" title={resetTip} onclick={() => void resetIntegrated()} data-testid="bw-loudness-reset">Reset integrated</button>
              <p class="lnote">Resets every integrated reading on the desk, not only this bus's.</p>
            {:else}
              <p class="lnote">Off: switch on to see its LUFS here and on Config ▸ Routing's outputs.</p>
            {/if}
          </div>
        {/if}
      </section>

      <div class="page">
        {#if shownTab === "eq"}
          <div class="eqdyn">
            <section class="card eqcard" aria-label="EQ">
              <header>
                <h3>EQ</h3>
                <Tog label="EQ" color="#1f7f7b" on={eqOn} testid="bw-eq-on" onclick={() => flip("eq_on", bus.eqOn, (v) => ({ eq_on: v }))} />
              </header>
              <div class="eqgraph">
                <EqGraph
                  ch={{ n: 0, name: bus.name, eq: bus.eq, eqOn, hpf: 0, lpf: 0, hpfLast: 80, lpfLast: 12000 }}
                  {ctl}
                  rta={false}
                  target={{
                    key: keyBase,
                    points: (v) => busEqPoints({ eq: v.bands, eqOn }),
                    drag: (p, x, y) => busDragCmd(bus.kind, bus.index, p, x, y),
                    toggle: (p) => busTogglePointCmd(bus.kind, bus.index, bus.eq, p),
                  }}
                />
              </div>
              <div class="bands">
                {#each bus.eq.slice(0, EQ_SHOWN) as b, i (i)}
                  <div class="band" style:--c={BAND_COLORS[i]}>
                    <div class="bhead"><span class="bn">{i + 1}</span><Tog label={b.on ? "On" : "Off"} color="#1f7f7b" on={b.on} onclick={() => ctl.send(k(`eqtog:b${i + 1}`), busEqBandCmd(bus.kind, bus.index, i, { on: !b.on }))} /></div>
                    <select aria-label={`Band ${i + 1} shape`} value={b.shape} onchange={(e) => ctl.send(k(`eq${i}.shape`), busEqBandCmd(bus.kind, bus.index, i, { shape: (e.currentTarget as HTMLSelectElement).value }))}>
                      {#each bandShapes(b.shape) as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
                    </select>
                    <DragValue label={`Band ${i + 1} gain`} value={b.gain} min={-15} max={15} step={0.5} per={4} format={gainText} onchange={(v) => ctl.send(k(`eq${i}.gain`), busEqBandCmd(bus.kind, bus.index, i, { gain: v }))} onreset={() => ctl.send(k(`eq${i}.gain`), busEqBandCmd(bus.kind, bus.index, i, { gain: 0 }))} />
                    <DragValue label={`Band ${i + 1} frequency`} log value={b.freq} min={20} max={20000} step={1.03} format={freqText} onchange={(v) => ctl.send(k(`eq${i}.freq`), busEqBandCmd(bus.kind, bus.index, i, { freq: Math.round(v) }))} onreset={() => ctl.send(k(`eq${i}.freq`), busEqBandCmd(bus.kind, bus.index, i, { freq: [100, 250, 500, 1000, 2500, 4000][i] ?? 1000 }))} />
                    <DragValue label={`Band ${i + 1} width (Q)`} log value={b.q} min={0.3} max={10} step={1.05} format={(v) => `Q ${v.toFixed(1)}`} onchange={(v) => ctl.send(k(`eq${i}.q`), busEqBandCmd(bus.kind, bus.index, i, { q: Math.round(v * 100) / 100 }))} onreset={() => ctl.send(k(`eq${i}.q`), busEqBandCmd(bus.kind, bus.index, i, { q: 0.707 }))} />
                  </div>
                {/each}
              </div>
            </section>
            <div class="dyncol">
              <section class="card" aria-label="Compressor">
                <header>
                  <h3>Compressor</h3>
                  <Tog label="Comp" color="#6a4fd0" on={comp.on} testid="bw-comp-on" onclick={() => flip("comp.on", bus.comp.on, (v) => ({ comp: { on: v } }))} />
                  <Tog label="Auto release" on={on("comp.auto_release", bus.comp.autoRelease)} title="The release follows the sound" onclick={() => flip("comp.auto_release", bus.comp.autoRelease, (v) => ({ comp: { auto_release: v } }))} />
                </header>
                <div class="dynrow">
                  <div class="graph">
                    <DynGraph path={compPath(comp)} thresholdX={thresholdX(comp.threshold, -60)} on={comp.on} color="#a99bff" label={`Compressor curve: threshold ${Math.round(comp.threshold)} dB, ratio ${comp.ratio} to 1`} />
                  </div>
                  <div class="rows">
                    <Param label="Threshold" min={-60} max={0} {...cp("threshold", bus.comp.threshold)} format={dbf} reset={-20} />
                    <Param label="Ratio" min={1} max={20} step={0.5} {...cp("ratio", bus.comp.ratio)} format={(v) => `${v} : 1`} reset={3} />
                    <Param label="Knee" min={0} max={10} step={0.5} {...cp("knee", bus.comp.knee)} format={dbf} reset={6} />
                    <Param label="Attack" min={0} max={120} step={0.5} {...cp("attack", bus.comp.attack)} format={ms} reset={10} />
                    <Param label="Release" min={5} max={4000} {...cp("release", bus.comp.release)} format={ms} reset={150} />
                    <Param label="Make-up" min={0} max={24} step={0.5} {...cp("makeup", bus.comp.makeup)} format={(v) => `+${v} dB`} reset={0} />
                  </div>
                </div>
              </section>
              <section class="card" aria-label="Limiter">
                <header>
                  <h3>Limiter</h3>
                  <Tog label="Limit" color="#b8364a" on={on("limiter.on", bus.limiter.on)} testid="bw-lim-on" onclick={() => flip("limiter.on", bus.limiter.on, (v) => ({ limiter: { on: v } }))} />
                </header>
                <div class="rows">
                  <Param label="Ceiling" min={-24} max={0} step={0.5} {...lp("ceiling", bus.limiter.ceiling)} format={(v) => `${v} dBFS`} reset={-1} />
                  <Param label="Release" min={5} max={1000} {...lp("release", bus.limiter.release)} format={ms} reset={50} />
                </div>
                <div class="gr" title="Gain reduction: the compressor's and limiter's, the larger">
                  <span>Reduction</span>
                  <span class="grtrack" aria-hidden="true">{#if grRow !== null}<span class="grbar" use:meterBar={{ key: `busgr:${grRow}`, look: "grWidth" }}></span>{/if}</span>
                </div>
              </section>
              {#if bus.kind !== "headphones"}
                <section class="card fbbox" aria-label="Feedback" data-testid="bw-feedback">
                  <header><h3>Feedback</h3></header>
                  <div class="fbmodes" role="radiogroup" aria-label={`${bus.name}: feedback`}>
                    {#each FEEDBACK_MODES as m (m.id)}
                      <button type="button" role="radio" class:on={fbMode === m.id} aria-checked={fbMode === m.id} onclick={() => ctl.send(k("feedback"), feedbackModeCmd(bus.kind, bus.index, m.id), FB_VALUES.indexOf(m.id))}>{m.label}</button>
                    {/each}
                  </div>
                  {#if ring}
                    <p class="fbring" role="alert" data-testid="bw-feedback-ring">{ring}{feedback && feedback.rings.length > 1 ? ` (and ${feedback.rings.slice(1).map(hzText).join(", ")})` : ""}</p>
                  {/if}
                  {#if feedback?.notches.length}
                    <ul class="notches" aria-label="Notches placed" data-testid="bw-notches">
                      {#each feedback.notches as n, i (i)}
                        <li><span>{hzText(n.hz)}</span><span class="nd">−{n.depthDb} dB</span></li>
                      {/each}
                    </ul>
                    <button type="button" class="btn lreset" onclick={() => void clearNotches()} data-testid="bw-clear-notches">Clear notches</button>
                  {:else if fbMode === "notch"}
                    <p class="lnote">No notches placed.</p>
                  {/if}
                  <p class="lnote">{FEEDBACK_HELP[fbMode]}</p>
                </section>
              {/if}
              <NoiseCard strip={{ kind: bus.kind, index: bus.index }} name={bus.name} noise={bus.noise} {ctl} testid="bw-denoise" />
            </div>
          </div>
        {:else if shownTab === "fx" && fx && fxReturn}
          <FxRack {fx} {ctl} returnTo={fxReturn} matrixNames={matrixNames.matrix} auxNames={matrixNames.aux} {wedges} {onmatrix} />
        {:else if shownTab === "geq" && bus.geq}
          <GeqPanel kind={bus.kind} index={bus.index} name={bus.name} geq={bus.geq} {ctl} {keyBase} />
        {:else if shownTab === "contents"}
          <div class="contents">
            <p class="lead">What goes into {bus.name}: switch a source on and set its level.</p>
            <MatrixContents matrices={[{ index: bus.index, name: bus.name, color: bus.color, sources: bus.sources, held }]} names={matrixNames} {ctl} />
          </div>
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .wrap {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .scrim {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgba(5, 6, 8, 0.7);
    cursor: default;
  }
  .win {
    position: relative;
    width: min(1500px, calc(100vw - 32px));
    height: min(900px, calc(100vh - 32px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--surface-panel);
    border: 1px solid #3a3d46;
    border-top: 4px solid;
    box-shadow: 0 30px 90px rgba(0, 0, 0, 0.6);
    outline: none;
  }
  .head {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .code {
    padding: 2px 6px;
    border-radius: 4px;
    background: #0f1014;
    border: 1px solid var(--line);
    color: #8a8e9a;
    font-size: 12px;
    font-weight: 800;
  }
  .title {
    font-size: 18px;
    font-weight: 800;
    white-space: nowrap;
  }
  .sub {
    color: var(--text-label);
    white-space: nowrap;
  }
  .safe-badge {
    padding: 2px 6px;
    border-radius: 4px;
    background: #9a5f1a;
    color: #fff;
    font-size: 11px;
    font-weight: 800;
  }
  .tabs {
    display: flex;
    gap: 2px;
    margin-left: 6px;
    padding: 2px;
    border-radius: 8px;
    background: #121317;
    border: 1px solid var(--line);
  }
  .tabs button {
    padding: 6px 14px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-label);
    cursor: pointer;
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
  }
  .tabs button.on {
    background: #2f2a55;
    color: #fff;
  }
  .grow {
    flex: 1;
  }
  .sep {
    width: 1px;
    height: 22px;
    background: #3a3d46;
  }
  .btn {
    padding: 6px 12px;
    min-height: 30px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
  }
  .btn:hover {
    background: #2a2d35;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 170px minmax(0, 1fr);
    gap: 12px;
    padding: 12px 16px 16px;
  }
  .strip {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    border-radius: 8px;
    background: #15161a;
    border: 1px solid var(--line);
  }
  .namef {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    color: #c5c8d1;
  }
  input[type="text"],
  select {
    min-width: 0;
    width: 100%;
    box-sizing: border-box;
    padding: 4px 6px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #0f1014;
    color: var(--text);
    font-size: 12px;
  }
  .colors {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    gap: 4px;
  }
  .sw {
    aspect-ratio: 1;
    padding: 0;
    border-radius: 4px;
    border: 1px solid #3a3d46;
    cursor: pointer;
  }
  .sw.none {
    background: repeating-linear-gradient(135deg, #22252b 0 4px, #15161a 4px 8px) !important;
  }
  .sw[aria-checked="true"] {
    outline: 2px solid #fff;
    outline-offset: 1px;
  }
  .fader {
    flex: 1;
    min-height: 0;
    display: flex;
    justify-content: center;
  }
  .db {
    text-align: center;
    font-size: 12px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .mute {
    height: 32px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text-2);
    cursor: pointer;
    font-size: 12px;
    font-weight: 800;
    letter-spacing: 0.04em;
  }
  .mute.on {
    background: #e5484d;
    border-color: #ff7a80;
    color: #fff;
  }
  .togs {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .loud {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .loudhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-label);
  }
  .always {
    text-transform: none;
    letter-spacing: 0;
    font-weight: 500;
    color: #8a8e9a;
  }
  .lufs {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 3px;
  }
  .lpart {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 3px 0;
    border-radius: 4px;
    background: #0f1014;
    border: 1px solid var(--line);
  }
  .lk {
    font-size: 9.5px;
    font-weight: 800;
    color: #8a8e9a;
  }
  .lv {
    font-size: 12.5px;
    font-weight: 700;
    color: #9fe0cf;
    font-variant-numeric: tabular-nums;
  }
  .lreset {
    font-size: 11.5px;
  }
  .lnote {
    margin: 0;
    font-size: 11px;
    line-height: 1.35;
    color: #8a8e9a;
  }
  .page {
    min-height: 0;
    min-width: 0;
    overflow-y: auto;
  }
  .eqdyn {
    display: grid;
    grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr);
    gap: 12px;
    align-items: start;
  }
  .dyncol {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .card {
    min-width: 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 8px;
    background: #15161a;
    border: 1px solid var(--line);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    min-height: 24px;
  }
  h3 {
    flex: 1;
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-label);
    white-space: nowrap;
  }
  .eqgraph {
    height: clamp(200px, 38vh, 380px);
  }
  .bands {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: 8px;
  }
  .band {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
    padding: 6px;
    border-radius: 6px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-top: 3px solid var(--c);
  }
  .bhead {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .bn {
    flex: 1;
    font-size: 13px;
    font-weight: 800;
    color: var(--c);
  }
  .dynrow {
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr);
    gap: 12px;
  }
  .graph {
    height: 150px;
    display: flex;
  }
  .rows {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
  }
  .gr {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: #c5c8d1;
  }
  .grtrack {
    flex: 1;
    height: 6px;
    border-radius: 3px;
    background: #0b0c0f;
    overflow: hidden;
    display: flex;
    justify-content: flex-end;
  }
  .grbar {
    width: 0;
    height: 100%;
    background: #e4a23a;
  }
  .contents {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .lead {
    margin: 0;
    color: var(--text-label);
    font-size: 13px;
  }
  .fbmodes {
    max-width: 320px;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 2px;
    padding: 2px;
    border-radius: 6px;
    background: #0f1014;
    border: 1px solid var(--line);
  }
  .fbmodes button {
    padding: 4px 0;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--text-label);
    cursor: pointer;
    font-size: 12px;
    font-weight: 700;
  }
  .fbmodes button.on {
    background: #2f2a55;
    color: #fff;
  }
  .fbring {
    margin: 0;
    padding: 4px 8px;
    border-radius: 5px;
    background: #c5343a;
    color: #fff;
    font-size: 12.5px;
    font-weight: 800;
  }
  .notches {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 12px;
    color: #e4b56a;
    font-variant-numeric: tabular-nums;
  }
  .notches li {
    display: flex;
    justify-content: space-between;
  }
  .nd {
    color: #8a8e9a;
  }
</style>
