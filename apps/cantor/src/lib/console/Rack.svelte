<script lang="ts">
  // The selected channel's rack above the faders (CantorConsoleB): Input (48 V and the stage
  // box's gain where it takes preamp control, else the desk's trim; polarity; low cut; the
  // level before the fader), Gate (its curve and threshold), EQ (the graph with its points and
  // the live RTA), Dynamics (the compressor's curve, threshold and reduction), Sends (six send
  // levels) and Output (Main, Stream, IEM). Everything else is in the channel window.
  import { channelCmd } from "./commands";
  import { type ChannelDetail, type Ctl, chControls, compPath, freqText, gatePath, preampCmd, rackSends, sendMeterKey, thresholdX, streamSendCmd } from "./channel";
  import { dbText } from "./law";
  import { meterBar } from "./meters";
  import DynGraph from "./DynGraph.svelte";
  import EqGraph from "./EqGraph.svelte";
  import Param from "./Param.svelte";
  import Tog from "./Tog.svelte";

  let { ch, ctl, auxNames, rta = true }: { ch: ChannelDetail; ctl: Ctl; auxNames: string[]; rta?: boolean } = $props();

  let c = $derived(chControls(ctl, ch.n));
  let gate = $derived({ ...ch.gate, on: c.on("gate.on", ch.gate.on), threshold: c.num("gate.threshold", ch.gate.threshold) });
  let comp = $derived({ ...ch.comp, on: c.on("comp.on", ch.comp.on), threshold: c.num("comp.threshold", ch.comp.threshold) });
  let hpf = $derived(c.num("hpf", ch.hpf));
  let sends = $derived(rackSends(ch, auxNames));
  const dbf = (v: number) => `${Math.round(v)} dB`;
</script>

<div class="cards" data-testid="rack">
  <section class="card input" aria-label="Input">
    <header>
      <h3>Input</h3>
      {#if ch.preamp}
        <Tog label="48V" color="#b8364a" on={c.on("phantom", ch.preamp.phantom)} title="Phantom power on the stage box input" onclick={() => c.flip("phantom", ch.preamp!.phantom, (v) => preampCmd(ch.n, { phantom: v }))} />
      {/if}
      <Tog label="Ø" on={c.on("polarity", ch.polarity)} title="Polarity (phase) inverted" onclick={() => c.flip("polarity", ch.polarity, (v) => channelCmd(ch.n, { polarity: v }))} />
    </header>
    <div class="vbody">
      {#if ch.preamp}
        <Param vertical label="Gain" min={-12} max={60} step={0.5} value={c.num("pgain", ch.preamp.gainDb)} format={(v) => `${v > 0 ? "+" : ""}${v} dB`} reset={0} onchange={(v) => c.set("pgain", preampCmd(ch.n, { gain_db: v }), v)} />
      {:else}
        <Param vertical label="Trim" min={-20} max={40} step={0.5} value={c.num("trim", ch.trim)} format={(v) => `${v > 0 ? "+" : ""}${v} dB`} reset={0} onchange={(v) => c.patch("trim", { trim: v }, v)} />
      {/if}
      <Param vertical log label="Low cut" min={20} max={400} value={hpf > 0 ? hpf : 20} format={(v) => (hpf <= 0 || v <= 20 ? "off" : freqText(v))} onchange={(v) => c.patch("hpf", { hpf: v <= 20 ? 0 : v }, v <= 20 ? 0 : v)} />
      <div class="pfl" title="Level before the fader (PFL)">
        <span class="mtrack" role="img" aria-label={`${ch.name}: level before the fader`}><span class="mbar" use:meterBar={`chin:${ch.n}`}></span></span>
        <span class="mname">PFL</span>
      </div>
    </div>
  </section>

  <section class="card dyn" aria-label="Gate">
    <header>
      <h3>Gate</h3>
      <Tog label="Gate" color="#2f7d6b" on={gate.on} onclick={() => c.flip("gate.on", ch.gate.on, (v) => channelCmd(ch.n, { gate: { on: v } }))} />
    </header>
    <div class="vbody">
      <DynGraph path={gatePath(gate)} thresholdX={thresholdX(gate.threshold, -80)} on={gate.on} color="#4fc4be" label={`Gate curve: opens at ${Math.round(gate.threshold)} dB`} />
      <span class="vp"><Param vertical label="Thresh" min={-80} max={0} value={gate.threshold} format={dbf} onchange={(v) => c.patch("gate.threshold", { gate: { threshold: v } }, v)} /></span>
    </div>
  </section>

  <section class="card eq" aria-label="EQ">
    <header>
      <h3>EQ</h3>
      <Tog label="EQ" color="#1f7f7b" on={c.on("eq_on", ch.eqOn)} onclick={() => c.flip("eq_on", ch.eqOn, (v) => channelCmd(ch.n, { eq_on: v }))} />
    </header>
    <div class="eqbox"><EqGraph ch={{ ...ch, eqOn: c.on("eq_on", ch.eqOn) }} {ctl} {rta} compact /></div>
  </section>

  <section class="card dyn" aria-label="Dynamics">
    <header>
      <h3>Dynamics</h3>
      <Tog label="Dyn" color="#6a4fd0" on={comp.on} onclick={() => c.flip("comp.on", ch.comp.on, (v) => channelCmd(ch.n, { comp: { on: v } }))} />
    </header>
    <div class="vbody">
      <DynGraph path={compPath(comp)} thresholdX={thresholdX(comp.threshold, -60)} on={comp.on} color="#a99bff" label={`Compressor curve: threshold ${Math.round(comp.threshold)} dB, ratio ${comp.ratio} to 1`} />
      <span class="vp"><Param vertical label="Thresh" min={-60} max={0} value={comp.threshold} format={dbf} onchange={(v) => c.patch("comp.threshold", { comp: { threshold: v } }, v)} /></span>
    </div>
    <div class="gr" title="Gain reduction">
      <span>Reduction</span>
      <span class="grtrack" aria-hidden="true"><span class="grbar" use:meterBar={{ key: `chgr:${ch.n}`, look: "grWidth" }}></span></span>
    </div>
  </section>

  <section class="card sends" aria-label="Sends">
    <header><h3>Sends</h3></header>
    <div class="vbody smeters">
      {#each sends as s (s.key)}
        {@const mk = sendMeterKey(ch.n, s.send)}
        <div class="sm" title={`${s.name} send: ${s.send.on ? dbText(s.send.level) : "off"}`}>
          <span class="mtrack" role="img" aria-label={`${s.name} send`}>{#if mk}<span class="mbar" use:meterBar={mk}></span>{/if}</span>
          <span class="mname" class:off={!s.send.on}>{s.code}</span>
        </div>
      {/each}
    </div>
  </section>

  <section class="card out" aria-label="Output">
    <header><h3>Output</h3></header>
    <div class="outs">
      <Tog label="Main" on={c.on("main", ch.main)} title="To the main mix" onclick={() => c.flip("main", ch.main, (v) => channelCmd(ch.n, { main: v }))} />
      <Tog label="Stream" on={c.on("stream.on", ch.stream.on)} title="To the stream mix" onclick={() => c.flip("stream.on", ch.stream.on, (v) => streamSendCmd(ch.n, { on: v }))} />
      <Tog label="IEM" color="#9a5f1a" on={c.on("iem", ch.iem)} title="In the musicians' in-ear mixes" onclick={() => c.flip("iem", ch.iem, (v) => channelCmd(ch.n, { iem: v }))} />
    </div>
  </section>
</div>

<style>
  .cards {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 8px;
  }
  .card {
    min-width: 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  header {
    display: flex;
    align-items: center;
    gap: 4px;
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
  .input {
    flex: none;
    width: clamp(140px, 10vw, 170px);
  }
  .dyn {
    flex: none;
    width: clamp(160px, 11vw, 210px);
  }
  .eq {
    flex: 1 1 0;
  }
  .sends {
    flex: none;
    width: clamp(150px, 10.5vw, 200px);
  }
  .out {
    flex: none;
    width: 96px;
  }
  .vbody {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 6px;
  }
  .vp {
    flex: none;
    width: 46px;
  }
  .eqbox {
    flex: 1;
    min-height: 0;
  }
  .pfl,
  .sm {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
  }
  .pfl {
    flex: none;
    width: 24px;
  }
  .mtrack {
    flex: 1;
    min-height: 0;
    width: 12px;
    box-sizing: border-box;
    padding: 2px;
    border-radius: 3px;
    background: #0b0c0f;
    box-shadow: inset 0 0 0 1px #2c2f37;
    display: flex;
    align-items: flex-end;
  }
  .mbar {
    width: 100%;
    height: 0;
    border-radius: 1px;
    background: linear-gradient(to top, #5fcb82 0%, #5fcb82 72%, #e4d27a 72%, #e4d27a 88%, #e5484d 88%) bottom / 100% 140px no-repeat;
  }
  .mname {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    line-height: 13px;
    color: #c5c8d1;
  }
  .mname.off {
    color: #6b6f7a;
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
  .outs {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .outs :global(.tog) {
    min-height: 34px;
    font-size: 12px;
  }
</style>
