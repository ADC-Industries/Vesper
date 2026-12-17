<script lang="ts">
  // An FX bus's rack (the bus editor's Effect page, opened from an FX return strip): what it
  // runs (the engine's built-in Reverb, Delay with ping-pong, or Chorus; a CLAP/VST3 plugin
  // chain where the server lists any; or Off), the effect's settings as the engine has them
  // (a delay's time also by tap tempo), where its return is heard (main unless kept out of it,
  // the aux buses it is sent into, the matrix mixes taking it), and its sends to mixes: one per
  // aux bus, on and level, after the return's fader (the engine's `aux_sends`: a reverb in the
  // wedges or an in-ear mix), each aux as the desk names it, Config's wedges marked. Its return
  // level, mute, name and colour are the editor's strip. Late plugin blocks (the meters'
  // `bus_late`, its place) warn while the count grows.
  import { onDestroy } from "svelte";
  import type { Ctl } from "./channel";
  import { AUX_SEND_FLOOR, EFFECT_PARAMS, type EffectParam, type FxBusView, type FxMode, type FxReturnTo, addTap, auxSendCmd, auxSendFlip, auxSendLevel, auxTargets, bpmText, effectCmd, fxModes, modeCmds, tapTempo, toMainCmd } from "./fx";
  import { dbText } from "./law";
  import { busPlace, meters } from "./meters";
  import { plugins } from "./plugins.svelte";
  import Param from "./Param.svelte";
  import PluginChain from "./PluginChain.svelte";
  import Tog from "./Tog.svelte";

  let {
    fx,
    ctl,
    returnTo,
    matrixNames,
    auxNames,
    wedges = [],
    onmatrix,
  }: {
    fx: FxBusView;
    ctl: Ctl;
    returnTo: FxReturnTo;
    /** The matrix mixes' names (from 1). */
    matrixNames: string[];
    /** The aux buses' names (from 1). */
    auxNames: string[];
    /** The aux buses (from 1) Config marks as wedges. */
    wedges?: number[];
    /** Opens the matrix contents (what goes into each matrix mix). */
    onmatrix?: () => void;
  } = $props();

  const key = (what: string) => `bus:fx:${fx.index}:${what}`;
  /** Plugin chosen on a bus with no plugin yet (nothing to read it from until one is added). */
  let chosen = $state<{ k: number; mode: FxMode } | null>(null);
  let mode = $derived(chosen && chosen.k === fx.index && fx.mode === "off" ? chosen.mode : fx.mode);
  let modes = $derived(fxModes(plugins.list.length > 0, mode));
  let taps = $state<number[]>([]);

  $effect(() => {
    void plugins.load();
  });

  async function pick(m: FxMode) {
    if (m === mode) return;
    chosen = m === "plugin" ? { k: fx.index, mode: m } : null;
    // A plugin chosen on a bus that has one already: its built-in goes off, the chain stays.
    await ctl.run(`Setting ${fx.name} to ${m}`, modeCmds(fx.index, m, m === "off" ? fx.inserts : []));
  }
  const val = (p: EffectParam) => ctl.shown(key(`effect.${p.field}`), fx.effect[p.field]);
  const set = (p: EffectParam, v: number) => ctl.send(key(`effect.${p.field}`), effectCmd(fx.index, { [p.field]: v }), v);
  let time = $derived(ctl.shown(key("effect.time"), fx.effect.time));
  let tempo = $derived(tapTempo(taps));

  function tap() {
    taps = addTap(taps, performance.now());
    const ms = tapTempo(taps);
    if (ms !== null) ctl.send(key("effect.time"), effectCmd(fx.index, { time: ms }), ms);
  }
  let pingpong = $derived(ctl.shownOn(key("effect.pingpong"), fx.effect.pingpong));
  let toMain = $derived(ctl.shownOn(key("to_main"), fx.toMain));
  const flipMain = () => ctl.send(key("to_main"), toMainCmd(fx.index, !toMain), toMain ? 0 : 1);

  // Sends to mixes: each aux bus, on and level (as shown while a change is on its way).
  let targets = $derived(auxTargets(auxNames, wedges));
  const sendOn = (a: number) => ctl.shownOn(key(`aux${a}.on`), fx.auxSends[a - 1]?.on ?? false);
  const sendDb = (a: number) => ctl.shown(key(`aux${a}`), fx.auxSends[a - 1]?.level ?? -144);
  function flipSend(a: number) {
    const on = !sendOn(a);
    ctl.send(key(`aux${a}.on`), auxSendCmd(fx.index, a, auxSendFlip(fx.auxSends[a - 1], on)), on ? 1 : 0);
  }
  function setSend(a: number, v: number) {
    const level = auxSendLevel(v);
    ctl.send(key(`aux${a}`), auxSendCmd(fx.index, a, { level }), level);
  }
  const sendText = (v: number) => (v <= AUX_SEND_FLOOR ? "−∞" : `${dbText(v)} dB`);
  let sentTo = $derived(targets.filter((t) => sendOn(t.index) && sendDb(t.index) > -144));
  let into = $derived([...(toMain ? ["Main"] : []), ...sentTo.map((t) => t.name), ...returnTo.matrices.map((m) => matrixNames[m - 1] ?? `Matrix ${m}`)]);

  // Blocks its plugins didn't finish in time, while the count grows (looked at twice a second).
  let late = $state(0);
  const readLate = () => (late = meters.lateNow(`buslate:${busPlace("fx", fx.index)}`));
  const timer = setInterval(readLate, 500);
  $effect(() => {
    void fx.index;
    readLate();
  });
  onDestroy(() => clearInterval(timer));
</script>

<div class="rack" data-testid={`fx-rack-${fx.index}`}>
  <section class="card" aria-label="Effect">
    <header>
      <h3>Effect</h3>
    </header>
    <div class="modes" role="radiogroup" aria-label={`${fx.name}: what it runs`}>
      {#each modes as m (m.id)}
        <button type="button" role="radio" aria-checked={mode === m.id} class:on={mode === m.id} onclick={() => pick(m.id)} data-testid={`fx-mode-${m.id}`}>{m.label}</button>
      {/each}
    </div>

    {#if mode === "off"}
      <p class="note">Off: {fx.name} runs nothing, and the channels' FX tabs don't list it. Choose an effect to use it.</p>
    {:else if mode === "plugin"}
      <p class="note">A plugin chain runs on {fx.name} in place of a built-in effect: its return is what the plugins make of the channels' sends. Set each plugin fully wet (its mix or dry/wet control): the desk doesn't, and the dry sound is already in the mix.</p>
      <PluginChain strip={{ fx: fx.index }} inserts={fx.inserts} {ctl} {late} label="Plugins on this effect" />
    {:else}
      <div class="params">
        {#each EFFECT_PARAMS[mode] as p (p.field)}
          <Param label={p.label} min={p.min} max={p.max} step={p.step} log={p.log ?? false} value={val(p)} format={p.format} reset={p.reset} testid={`fx-param-${p.field}`} onchange={(v) => set(p, v)} />
        {/each}
      </div>
      {#if mode === "delay"}
        <div class="delayrow">
          <Tog label="Ping-pong" on={pingpong} title="The repeats alternate left and right" testid="fx-pingpong" onclick={() => ctl.send(key("effect.pingpong"), effectCmd(fx.index, { pingpong: !pingpong }), pingpong ? 0 : 1)} />
          <button type="button" class="tap" onclick={tap} title="Tap the beat (two taps or more set the delay's time)" data-testid="fx-tap">Tap tempo</button>
          <span class="bpm">{tempo !== null ? `${bpmText(tempo)} (tapped)` : bpmText(time)}</span>
        </div>
      {/if}
      {#if fx.inserts.length}
        <PluginChain strip={{ fx: fx.index }} inserts={fx.inserts} {ctl} {late} label="Plugins after the effect" />
      {/if}
    {/if}
  </section>

  <section class="card" aria-label="Return">
    <header><h3>Return</h3></header>
    <p class="into">Heard in: <strong>{into.length ? into.join(", ") : "nowhere yet"}</strong></p>
    <div class="mainrow">
      <Tog label={toMain ? "Into main" : "Kept out of main"} color="#b8456b" on={toMain} title="The return goes into the main mix (off: only the matrix mixes taking it hear it)" testid="fx-to-main" onclick={flipMain} />
    </div>
    <p class="note">{toMain ? "Its return goes into the main mix" : "Its return is kept out of the main mix"}; its level and mute are the fader on the left. The sends to mixes below and the matrix mixes take it after that fader, into main or not{#if onmatrix}&nbsp;<button type="button" class="link" onclick={onmatrix}>(matrix contents)</button>{/if}.</p>
    <p class="note">To set what goes into {fx.name}, use its strip's <strong>Sends</strong>: every channel's send to it on the faders; or each channel's FX tab.</p>
  </section>

  <section class="card sends" aria-label="Sends to mixes" data-testid="fx-aux-sends">
    <header>
      <h3>Sends to mixes</h3>
      <span class="hint">{fx.name} into the aux buses, after its fader: reverb in the wedges or the in-ears</span>
    </header>
    <div class="agrid">
      {#each targets as t (t.index)}
        {@const on = sendOn(t.index)}
        <div class="asend" class:off={!on} data-testid={`fx-aux-${t.index}`}>
          <Tog label={on ? "On" : "Off"} color="#b8456b" {on} title={`${fx.name} into ${t.name}: on or off`} testid={`fx-aux-on-${t.index}`} onclick={() => flipSend(t.index)} />
          <Param label={t.name} min={AUX_SEND_FLOOR} max={10} step={0.5} value={Math.max(AUX_SEND_FLOOR, sendDb(t.index))} format={sendText} reset={0} onchange={(v) => setSend(t.index, v)} />
          {#if t.wedge}<span class="wedge" title="A wedge (Config ▸ Monitoring)">Wedge</span>{:else}<span></span>{/if}
        </div>
      {/each}
    </div>
  </section>
</div>

<style>
  .rack {
    display: grid;
    grid-template-columns: minmax(0, 1.6fr) minmax(260px, 1fr);
    gap: 12px;
    align-items: start;
  }
  .card {
    min-width: 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 8px;
    background: #15161a;
    border: 1px solid var(--line);
  }
  header {
    display: flex;
    align-items: center;
    gap: 6px;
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
  }
  .modes {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 2px;
    border-radius: 8px;
    background: #121317;
    border: 1px solid var(--line);
    align-self: flex-start;
  }
  .modes button {
    padding: 7px 16px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-label);
    cursor: pointer;
    font-size: 13px;
    font-weight: 600;
  }
  .modes button.on {
    background: #b8456b;
    color: #fff;
  }
  .params {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px 16px;
  }
  .delayrow {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .tap {
    padding: 6px 14px;
    min-height: 30px;
    border-radius: 6px;
    border: 1px solid #b8456b;
    background: #2a1620;
    color: #fff;
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 700;
  }
  .tap:active {
    background: #b8456b;
  }
  .bpm {
    color: #c5c8d1;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .note,
  .into {
    margin: 0;
    color: var(--text-label);
    font-size: 12.5px;
    line-height: 1.45;
  }
  .into {
    color: #c5c8d1;
  }
  .mainrow {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .sends {
    grid-column: 1 / -1;
  }
  .hint {
    color: #8a8e9a;
    font-size: 11.5px;
  }
  .agrid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(330px, 1fr));
    gap: 6px 18px;
  }
  .asend {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 52px;
    align-items: center;
    gap: 8px;
  }
  .asend.off {
    opacity: 0.6;
  }
  .wedge {
    justify-self: start;
    padding: 1px 5px;
    border-radius: 3px;
    background: #12292a;
    border: 1px solid #2e8a86;
    color: #9fe0cf;
    font-size: 10px;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: #a99bff;
    cursor: pointer;
    font: inherit;
    text-decoration: underline;
  }
</style>
