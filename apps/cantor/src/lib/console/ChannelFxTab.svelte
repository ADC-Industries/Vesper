<script lang="ts">
  // The channel window's FX page (the plan's per-channel FX): the channel's sends to the effects
  // (on, level, tap point; only the FX buses that aren't off), and its inserts: noise
  // suppression, de-esser and limiter (the engine's built-ins, switchable cards with a few
  // controls each), where the plugins sit, then its plugin chain (CLAP/VST3 from the server's
  // list). A stereo pair's second channel shows its first's plugins (they play on both).
  import { onDestroy } from "svelte";
  import { TAPS, type Ctl, type SendTap, chControls, freqText, sendLevel } from "./channel";
  import { channelCmd } from "./commands";
  import { type ChannelFx, type FxBusView, activeFx, fxSendCmd, modeLabel } from "./fx";
  import { dbText, OFF_DB } from "./law";
  import { meters } from "./meters";
  import Fader from "./Fader.svelte";
  import Param from "./Param.svelte";
  import PluginChain from "./PluginChain.svelte";
  import Tog from "./Tog.svelte";

  let { name, fx, buses, ctl }: { name: string; fx: ChannelFx; buses: FxBusView[]; ctl: Ctl } = $props();

  let c = $derived(chControls(ctl, fx.n));
  let shown = $derived(activeFx(buses));
  let offCount = $derived(buses.length - shown.length);

  // Blocks the plugins didn't finish in time while the meters' running `late` count grows
  // (a linked pair's on its first), looked at twice a second.
  let late = $state(0);
  const readLate = () => (late = meters.lateNow(`late:${fx.pluginChannel}`));
  const timer = setInterval(readLate, 500);
  $effect(() => {
    void fx.pluginChannel;
    readLate();
  });
  onDestroy(() => clearInterval(timer));

  const sendDb = (k: number) => {
    const s = fx.sends[k - 1];
    return c.num(`fx${k}`, s?.on ? s.level : OFF_DB);
  };
  const sendOn = (k: number) => c.on(`fx${k}.on`, fx.sends[k - 1]?.on ?? false);
  function setSend(k: number, db: number) {
    c.set(`fx${k}`, fxSendCmd(fx.n, k, sendLevel(db)), db);
  }
  function flipSend(k: number) {
    const on = !sendOn(k);
    const s = fx.sends[k - 1];
    // Switched on at the bottom: up to −10 dB so it is heard.
    const patch = on && (!s || s.level <= OFF_DB) ? { on, level: -10 } : { on };
    c.set(`fx${k}.on`, fxSendCmd(fx.n, k, patch), on ? 1 : 0);
  }
  const setTap = (k: number, tap: SendTap) => ctl.send(`ch:${fx.n}:fx${k}.tap`, fxSendCmd(fx.n, k, { tap }));

  const dbf = (v: number) => `${Math.round(v * 10) / 10} dB`;
  const ms = (v: number) => `${Math.round(v)} ms`;
  const sub = (what: string, field: string, desk: number) => ({
    value: c.num(`${what}.${field}`, desk),
    onchange: (v: number) => c.patch(`${what}.${field}`, { [what]: { [field]: v } }, v),
  });
  let deesserOn = $derived(c.on("deesser.on", fx.deesser.on));
  let limiterOn = $derived(c.on("limiter.on", fx.limiter.on));
  let denoiseOn = $derived(c.on("denoise", fx.denoise));
</script>

<div class="fxgrid" data-testid="cw-fx">
  <section class="card" aria-label="Inserts">
    <header><h3>Inserts</h3></header>
    {#if fx.pairSecond}<p class="note">Stereo with Ch {fx.n - 1}: its inserts and plugins play on this channel too.</p>{/if}

    <div class="ins" class:on={denoiseOn}>
      <div class="ihead">
        <span class="iname">Noise suppression</span>
        <Tog label={denoiseOn ? "On" : "Off"} color="#2f7d6b" on={denoiseOn} testid="cw-denoise" onclick={() => c.flip("denoise", fx.denoise, (v) => channelCmd(fx.n, { denoise: v }))} />
      </div>
      <p class="what">Takes steady noise (fans, hum, air conditioning) out of speech. Adds 20 ms; the other channels are delayed alike.</p>
      <Param label="Amount" min={0} max={100} value={c.num("denoise_amount", fx.denoiseAmount)} format={(v) => `${Math.round(v)} %`} reset={100} onchange={(v) => c.patch("denoise_amount", { denoise_amount: v }, v)} />
    </div>

    <div class="ins" class:on={deesserOn}>
      <div class="ihead">
        <span class="iname">De-esser</span>
        <Tog label="Split band" on={c.on("deesser.split", fx.deesser.split)} title="Only the band above the frequency is turned down (else the whole sound)" onclick={() => c.flip("deesser.split", fx.deesser.split, (v) => channelCmd(fx.n, { deesser: { split: v } }))} />
        <Tog label={deesserOn ? "On" : "Off"} color="#6a4fd0" on={deesserOn} testid="cw-deesser" onclick={() => c.flip("deesser.on", fx.deesser.on, (v) => channelCmd(fx.n, { deesser: { on: v } }))} />
      </div>
      <div class="rows">
        <Param label="Frequency" log min={2000} max={16000} {...sub("deesser", "freq", fx.deesser.freq)} format={freqText} reset={6000} />
        <Param label="Threshold" min={-60} max={0} {...sub("deesser", "threshold", fx.deesser.threshold)} format={dbf} reset={-30} />
        <Param label="Range" min={0} max={24} step={0.5} {...sub("deesser", "range", fx.deesser.range)} format={dbf} reset={6} />
      </div>
    </div>

    <div class="ins" class:on={limiterOn}>
      <div class="ihead">
        <span class="iname">Limiter</span>
        <Tog label={limiterOn ? "On" : "Off"} color="#b8364a" on={limiterOn} testid="cw-limiter" onclick={() => c.flip("limiter.on", fx.limiter.on, (v) => channelCmd(fx.n, { limiter: { on: v } }))} />
      </div>
      <div class="rows">
        <Param label="Ceiling" min={-24} max={0} step={0.5} {...sub("limiter", "ceiling", fx.limiter.ceiling)} format={(v) => `${v} dBFS`} reset={-1} />
        <Param label="Release" min={5} max={1000} {...sub("limiter", "release", fx.limiter.release)} format={ms} reset={50} />
      </div>
    </div>

    <label class="point">
      <span>Plugins sit</span>
      <select value={fx.insertPoint} onchange={(e) => ctl.send(`ch:${fx.n}:insert_point`, channelCmd(fx.n, { insert_point: (e.currentTarget as HTMLSelectElement).value }))}>
        <option value="post">After the processing (the usual)</option>
        <option value="pre">Before it, after the trim and delay</option>
      </select>
    </label>
    <PluginChain strip={{ channel: fx.pluginChannel }} inserts={fx.inserts} {ctl} {late} />
  </section>

  <section class="card" aria-label="Sends to effects">
    <header>
      <h3>Sends to effects</h3>
      {#if offCount}<span class="hint">{offCount} effect{offCount === 1 ? " is" : "s are"} off and not listed</span>{/if}
    </header>
    {#if shown.length}
      <div class="sstrips" data-testid="cw-fx-sends">
        {#each shown as b (b.index)}
          {@const s = fx.sends[b.index - 1]}
          {@const on = sendOn(b.index)}
          <div class="ss" class:off={!on}>
            <span class="sname" style:background={b.color || "#b8456b"} title={`${b.name} (FX ${b.index})`}>{b.name}</span>
            <span class="kind">{modeLabel(b.mode)}</span>
            <Tog label={on ? "On" : "Off"} color="#b8456b" {on} testid={`cw-fx-on-${b.index}`} onclick={() => flipSend(b.index)} />
            <select class="tap" aria-label={`${name} to ${b.name}: where the send is taken`} title={TAPS.find((t) => t.id === s?.tap)?.tip} value={s?.tap ?? "post_fader"} onchange={(e) => setTap(b.index, (e.currentTarget as HTMLSelectElement).value as SendTap)}>
              {#each TAPS as t (t.id)}<option value={t.id}>{t.label}</option>{/each}
            </select>
            <div class="sf"><Fader db={sendDb(b.index)} label={`${name} to ${b.name}: send level`} meters={[]} dim={!on} onchange={(db) => setSend(b.index, db)} /></div>
            <span class="sdb">{on || sendDb(b.index) > OFF_DB ? dbText(sendDb(b.index)) : "off"}</span>
          </div>
        {/each}
      </div>
    {:else}
      <p class="note">Every effect is off. Choose an effect on an FX return (the Console's Effects tab) to send this channel to it.</p>
    {/if}
  </section>
</div>

<style>
  .fxgrid {
    display: grid;
    grid-template-columns: minmax(380px, 0.9fr) minmax(0, 1.3fr);
    gap: 12px;
    align-items: start;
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
  .hint,
  .note,
  .what {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.4;
  }
  .ins {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-left: 3px solid #3a3d46;
  }
  .ins.on {
    border-left-color: #7fd67f;
  }
  .ihead {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .iname {
    flex: 1;
    font-size: 13px;
    font-weight: 700;
  }
  .rows {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
  }
  .point {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: #c5c8d1;
  }
  select {
    min-width: 0;
    padding: 4px 6px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #0f1014;
    color: var(--text);
    font-size: 12px;
  }
  .point select {
    flex: 1;
  }
  .sstrips {
    display: flex;
    gap: 6px;
    height: max(420px, calc(100vh - 260px));
    max-height: 720px;
  }
  .ss {
    flex: 0 1 110px;
    min-width: 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 0 2px 8px;
    border-radius: 6px;
    overflow: hidden;
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .ss.off {
    opacity: 0.8;
  }
  .sname {
    align-self: stretch;
    height: 36px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0 3px;
    color: #fff;
    font-size: 12px;
    font-weight: 700;
    line-height: 13px;
    text-align: center;
    overflow: hidden;
  }
  .kind {
    font-size: 11px;
    color: #c5c8d1;
  }
  .tap {
    width: calc(100% - 4px);
    padding: 2px;
    font-size: 11px;
  }
  .sf {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .sdb {
    font-size: 11px;
    color: #c5c8d1;
    font-variant-numeric: tabular-nums;
  }
</style>
