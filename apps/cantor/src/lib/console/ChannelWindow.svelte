<script lang="ts">
  // The channel window (CantorConsoleB): everything for one channel. Channel: input (mono or
  // a stereo pair and the source, admins; 48 V and the stage box's gain where it takes preamp
  // control, else trim; polarity, delay), gate (gate, expander or ducker; its key and the
  // key's filters), the 6-band EQ with low and high cut (drag a point, or a band's gain,
  // frequency and Q; double-click resets a value) and the compressor. Sends & Output: a fader
  // per aux send and the stream with its tap point and pan; Main, Stream, IEM; group, DCA and
  // mute group membership; Auto-mix & camera: in the auto-mix and its weight, the camera it
  // follows (audio follows video, a camera of this server's Transept; disabled, saying why,
  // without one). FX (ChannelFxTab): sends to the effects with their tap points, the
  // inserts (noise suppression, de-esser, limiter) and the plugin chain. The header: channel
  // presets, copy / paste / reset, recall safe (admins), previous / next.
  import Popover from "@vesper/ui/Popover.svelte";
  import type { CantorCommand } from "$protocol";
  import { channelCmd } from "./commands";
  import {
    BAND_COLORS,
    CUT_COLORS,
    EQ_SHOWN,
    HIGH_CUT,
    LOW_CUT,
    TAPS,
    type ChannelDetail,
    type Ctl,
    type SendTap,
    auxSendCmd,
    bandResetCmd,
    bandShapes,
    chControls,
    compPath,
    copyChannelCmd,
    eqBandCmd,
    freqText,
    gainText,
    gatePath,
    memberCmd,
    newPresetName,
    preampCmd,
    presetDeleteCmd,
    presetLoadCmd,
    presetSaveCmd,
    resetChannelCmd,
    sendLevel,
    sendMeterKey,
    streamSendCmd,
    thresholdX,
  } from "./channel";
  import { dbText, OFF_DB } from "./law";
  import { meterBar } from "./meters";
  import { panText } from "./commands";
  import DragValue from "./DragValue.svelte";
  import DynGraph from "./DynGraph.svelte";
  import EqGraph from "./EqGraph.svelte";
  import Fader from "./Fader.svelte";
  import Param from "./Param.svelte";
  import Tog from "./Tog.svelte";
  import ChannelFxTab from "./ChannelFxTab.svelte";
  import type { ChannelFx, FxBusView } from "./fx";
  import type { CantorSwitcher } from "$protocol";
  import { AUTOMIX_HELP, automixWeightCmd, cameraChoice, channelAutomixCmd, followsCmd } from "./live";

  let {
    ch,
    ctl,
    names,
    inputs,
    presets,
    copied,
    fxBuses = [],
    chFx = null,
    switcher = null,
    automixOn = false,
    oncopy,
    onstep,
    onclose,
  }: {
    ch: ChannelDetail;
    ctl: Ctl;
    /** The desk's names: channels (from 1), aux buses, groups, DCAs, mute groups. */
    names: { channels: string[]; aux: string[]; auxStereo: boolean[]; groups: string[]; dcas: string[]; muteGroups: string[] };
    /** The desk inputs a channel can take, with their sources in words. */
    inputs: { input: number; text: string }[];
    presets: string[];
    /** The channel whose settings were copied (Paste), if any. */
    copied: { n: number; name: string } | null;
    /** The FX buses (the FX page lists those not off). */
    fxBuses?: FxBusView[];
    /** This channel's effects (the FX page). */
    chFx?: ChannelFx | null;
    /** The switcher this server runs (audio follows video), if any. */
    switcher?: CantorSwitcher | null;
    /** The desk's auto-mix is on. */
    automixOn?: boolean;
    oncopy: () => void;
    onstep: (dir: number) => void;
    onclose: () => void;
  } = $props();

  type Tab = "channel" | "sends" | "fx";
  let tab = $state<Tab>("channel");
  let msg = $state("");
  let presetsOpen = $state(false);
  let presetName = $state("");
  let resetArmed = $state(false);
  let resetTimer: ReturnType<typeof setTimeout> | null = null;

  let c = $derived(chControls(ctl, ch.n));
  let gate = $derived({
    ...ch.gate,
    on: c.on("gate.on", ch.gate.on),
    threshold: c.num("gate.threshold", ch.gate.threshold),
    range: c.num("gate.range", ch.gate.range),
    ratio: c.num("gate.ratio", ch.gate.ratio),
  });
  let comp = $derived({
    ...ch.comp,
    on: c.on("comp.on", ch.comp.on),
    threshold: c.num("comp.threshold", ch.comp.threshold),
    ratio: c.num("comp.ratio", ch.comp.ratio),
    knee: c.num("comp.knee", ch.comp.knee),
  });
  let eqOn = $derived(c.on("eq_on", ch.eqOn));
  let sourceText = $derived(inputs.find((i) => i.input === ch.source)?.text ?? "");
  let stereoNote = $derived(ch.pairSecond ? `Stereo with Ch ${ch.n - 1}: its settings play on this channel` : ch.link ? `Stereo with Ch ${ch.n + 1}` : "");
  const adminTip = "A site admin changes this";
  const TABS: { id: Tab; label: string }[] = [
    { id: "channel", label: "Channel" },
    { id: "sends", label: "Sends & Output" },
    { id: "fx", label: "FX" },
  ];

  const dbf = (v: number) => `${Math.round(v * 10) / 10} dB`;
  const ms = (v: number) => `${Math.round(v * 10) / 10} ms`;
  const hzOff = (v: number, off: number) => (v <= off ? "off" : freqText(v));
  const sub = (what: string, field: string, desk: number, mk: (v: number) => Record<string, unknown>) => ({
    value: c.num(`${what}.${field}`, desk),
    onchange: (v: number) => c.patch(`${what}.${field}`, mk(v), v),
  });
  const gp = (field: string, desk: number) => sub("gate", field, desk, (v) => ({ gate: { [field]: v } }));
  const cp = (field: string, desk: number) => sub("comp", field, desk, (v) => ({ comp: { [field]: v } }));

  async function run(what: string, cmds: CantorCommand[], done: string) {
    msg = "";
    if (await ctl.run(what, cmds)) msg = done;
  }
  function copy() {
    oncopy();
    msg = `Copied ${ch.name}’s settings`;
  }
  function paste() {
    if (copied) void run(`Pasting ${copied.name}’s settings`, [copyChannelCmd(copied.n, ch.n)], `Pasted ${copied.name}’s settings`);
  }
  function reset() {
    if (!resetArmed) {
      resetArmed = true;
      if (resetTimer) clearTimeout(resetTimer);
      resetTimer = setTimeout(() => (resetArmed = false), 3000);
      return;
    }
    resetArmed = false;
    void run(`Resetting ${ch.name}`, [resetChannelCmd(ch.n)], `${ch.name} reset`);
  }
  function openPresets() {
    presetsOpen = !presetsOpen;
    presetName = newPresetName(ch.name, presets);
  }
  function savePreset(e: SubmitEvent) {
    e.preventDefault();
    const name = presetName.trim();
    if (!name) return;
    presetsOpen = false;
    void run(`Saving the preset “${name}”`, [presetSaveCmd(name, ch.n)], `Saved as “${name}”`);
  }
  function loadPreset(name: string) {
    presetsOpen = false;
    void run(`Loading “${name}”`, [presetLoadCmd(name, ch.n)], `Loaded “${name}”`);
  }
  function deletePreset(name: string) {
    void run(`Deleting “${name}”`, [presetDeleteCmd(name)], `Deleted “${name}”`);
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && !presetsOpen) {
      e.stopPropagation();
      onclose();
    }
  }
  function focusIn(node: HTMLElement) {
    const prev = document.activeElement as HTMLElement | null;
    node.focus();
    return { destroy: () => prev?.focus?.() };
  }

  // Auto-mix & camera.
  let cam = $derived(cameraChoice(switcher, ch.follows));

  // Sends & Output.
  let sendRows = $derived([
    ...ch.sends.map((s, i) => ({ key: `send${i + 1}`, bus: i + 1 as number | "stream", name: names.aux[i] ?? `Aux ${i + 1}`, stereo: names.auxStereo[i] ?? false, s })),
    { key: "stream", bus: "stream" as const, name: "Stream", stereo: false, s: ch.stream },
  ]);
  function sendDb(r: (typeof sendRows)[number]): number {
    return c.num(`${r.key}.level`, r.s.on ? r.s.level : OFF_DB);
  }
  function setSend(r: (typeof sendRows)[number], db: number) {
    const lv = sendLevel(db);
    const cmd = r.bus === "stream" ? streamSendCmd(ch.n, lv) : auxSendCmd(ch.n, r.bus, lv);
    c.set(`${r.key}.level`, cmd, db);
  }
  function setTap(r: (typeof sendRows)[number], tap: SendTap) {
    const cmd = r.bus === "stream" ? streamSendCmd(ch.n, { tap }) : auxSendCmd(ch.n, r.bus, { tap });
    ctl.send(`ch:${ch.n}:${r.key}.tap`, cmd);
  }
</script>

<div class="wrap">
  <button type="button" class="scrim" aria-label="Close the channel window" tabindex="-1" onclick={onclose}></button>
  <div class="win" role="dialog" aria-modal="true" aria-label={`Ch ${ch.n} · ${ch.name}`} tabindex="-1" style:border-top-color={ch.color || "#3a3f4b"} onkeydown={keys} use:focusIn data-testid="channel-window">
    <div class="head">
      <span class="title">Ch {ch.n} · {ch.name}</span>
      <span class="src">{sourceText || (ch.source ? `Desk input ${ch.source}` : "No input")}</span>
      {#if ch.safe}<span class="safe-badge" title="Recall safe: a snapshot's recall leaves this channel as it is">SAFE</span>{/if}
      <div class="tabs" role="tablist" aria-label="Channel window page">
        {#each TABS as t (t.id)}
          <button type="button" role="tab" aria-selected={tab === t.id} class:on={tab === t.id} onclick={() => (tab = t.id)} data-testid={`cw-tab-${t.id}`}>{t.label}</button>
        {/each}
      </div>
      <span class="msg" role="status">{msg}</span>
      <div class="grow"></div>
      <div class="anchor">
        <button type="button" class="btn" aria-haspopup="dialog" aria-expanded={presetsOpen} onclick={openPresets} data-testid="presets-button">Presets</button>
        {#if presetsOpen}
          <Popover onclose={() => (presetsOpen = false)} align="right" width={300} label="Channel presets">
            <div class="presets" data-testid="presets-menu">
              <span class="ph">Load onto {ch.name}</span>
              {#each presets as p (p)}
                <div class="prow">
                  <button type="button" class="pload" onclick={() => loadPreset(p)} title={`Load “${p}” onto ${ch.name}: its processing (not its name, input, fader or sends)`}>{p}</button>
                  <button type="button" class="pdel" aria-label={`Delete the preset ${p}`} title="Delete" onclick={() => deletePreset(p)}>×</button>
                </div>
              {:else}
                <p class="none">No presets yet.</p>
              {/each}
              <form class="psave" onsubmit={savePreset}>
                <label class="ph" for="preset-name">Save {ch.name}’s processing as</label>
                <div class="prow">
                  <input id="preset-name" type="text" maxlength="64" bind:value={presetName} />
                  <button type="submit" class="btn" disabled={!presetName.trim()}>Save</button>
                </div>
              </form>
            </div>
          </Popover>
        {/if}
      </div>
      <button type="button" class="btn" onclick={copy}>Copy settings</button>
      <button type="button" class="btn" onclick={paste} disabled={!copied || copied.n === ch.n} title={copied ? `Paste ${copied.name}’s settings onto ${ch.name}` : "Copy a channel’s settings first"}>Paste</button>
      <button type="button" class="btn" class:armed={resetArmed} onclick={reset} title="Put this channel back as on a new desk (its name, colour and input stay)">{resetArmed ? "Reset? Click again" : "Reset channel"}</button>
      <Tog label="Safe" color="#9a5f1a" on={c.on("safe", ch.safe)} disabled={!ctl.admin} title={ctl.admin ? "Recall safe: a snapshot's recall leaves this channel as it is" : adminTip} testid="cw-safe" onclick={() => c.flip("safe", ch.safe, (v) => channelCmd(ch.n, { safe: v }))} />
      <span class="sep" aria-hidden="true"></span>
      <button type="button" class="btn" onclick={() => onstep(-1)}>Previous</button>
      <button type="button" class="btn" onclick={() => onstep(1)}>Next</button>
      <button type="button" class="btn" onclick={onclose}>Close</button>
    </div>

    <div class="body">
      {#if tab === "channel"}
        <div class="chgrid">
          <section class="card" aria-label="Input">
            <header>
              <h3>Input</h3>
              {#if ch.preamp}
                <Tog label="48V" color="#b8364a" on={c.on("phantom", ch.preamp.phantom)} onclick={() => c.flip("phantom", ch.preamp!.phantom, (v) => preampCmd(ch.n, { phantom: v }))} />
              {/if}
              <Tog label="Ø" on={c.on("polarity", ch.polarity)} title="Polarity (phase) inverted" onclick={() => c.flip("polarity", ch.polarity, (v) => channelCmd(ch.n, { polarity: v }))} />
              <Tog
                label="Link to next"
                on={c.on("link", ch.link)}
                disabled={!ctl.admin || ch.n % 2 === 0}
                title={!ctl.admin ? adminTip : ch.n % 2 === 0 ? "Only an odd-numbered channel links with the next" : `A stereo pair with Ch ${ch.n + 1}`}
                onclick={() => c.flip("link", ch.link, (v) => channelCmd(ch.n, { link: v }))}
              />
            </header>
            <div class="sel2">
              <label>
                <span>Mono / stereo</span>
                <select
                  value={c.on("link", ch.link) || ch.pairSecond ? "stereo" : "mono"}
                  disabled={!ctl.admin || ch.n % 2 === 0}
                  title={!ctl.admin ? adminTip : ch.n % 2 === 0 ? "Set on the pair's first channel" : ""}
                  onchange={(e) => {
                    const on = (e.currentTarget as HTMLSelectElement).value === "stereo";
                    c.patch("link", { link: on }, on ? 1 : 0);
                  }}
                >
                  <option value="mono">Mono</option>
                  <option value="stereo">Stereo (with the next)</option>
                </select>
              </label>
              <label>
                <span>Source</span>
                <select value={String(ch.source)} disabled={!ctl.admin} title={ctl.admin ? "The desk input this channel takes" : adminTip} data-testid="cw-source" onchange={(e) => ctl.send(`ch:${ch.n}:source`, channelCmd(ch.n, { source: Number((e.currentTarget as HTMLSelectElement).value) }))}>
                  <option value="0">Nothing</option>
                  {#each inputs as i (i.input)}<option value={String(i.input)}>{i.input}{i.text ? ` · ${i.text}` : ""}</option>{/each}
                </select>
              </label>
            </div>
            {#if stereoNote}<p class="note">{stereoNote}</p>{/if}
            <div class="rows">
              {#if ch.preamp}
                <Param label="Gain (stage box)" min={-12} max={60} step={0.5} value={c.num("pgain", ch.preamp.gainDb)} format={(v) => `${v > 0 ? "+" : ""}${v} dB`} reset={0} onchange={(v) => c.set("pgain", preampCmd(ch.n, { gain_db: v }), v)} />
              {:else}
                <Param label="Trim" min={-20} max={40} step={0.5} value={c.num("trim", ch.trim)} format={(v) => `${v > 0 ? "+" : ""}${v} dB`} reset={0} onchange={(v) => c.patch("trim", { trim: v }, v)} />
              {/if}
              <Param label="Delay" min={0} max={250} step={0.5} value={c.num("delay", ch.delay)} format={ms} reset={0} onchange={(v) => c.patch("delay", { delay: v }, v)} />
            </div>
          </section>

          <section class="card" aria-label="Gate">
            <header>
              <h3>Gate</h3>
              <Tog label="Gate" color="#2f7d6b" on={gate.on} onclick={() => c.flip("gate.on", ch.gate.on, (v) => channelCmd(ch.n, { gate: { on: v } }))} />
            </header>
            <div class="dynrow">
              <div class="graph"><DynGraph path={gatePath(gate)} thresholdX={thresholdX(gate.threshold, -80)} on={gate.on} color="#4fc4be" label={`Gate curve: ${gate.mode}, threshold ${Math.round(gate.threshold)} dB`} /></div>
              <div class="side">
                <div class="sel3">
                  <label>
                    <span>Mode</span>
                    <select value={gate.mode} data-testid="cw-gate-mode" onchange={(e) => ctl.send(`ch:${ch.n}:gate.mode`, channelCmd(ch.n, { gate: { mode: (e.currentTarget as HTMLSelectElement).value } }))}>
                      <option value="gate">Gate</option>
                      <option value="expander">Expander</option>
                      <option value="ducker">Ducker</option>
                    </select>
                  </label>
                  <label>
                    <span>Key source</span>
                    <select value={String(gate.key)} onchange={(e) => ctl.send(`ch:${ch.n}:gate.key`, channelCmd(ch.n, { gate: { key: Number((e.currentTarget as HTMLSelectElement).value) } }))}>
                      <option value="0">Self</option>
                      {#each names.channels as nm, i (i)}{#if i + 1 !== ch.n}<option value={String(i + 1)}>{i + 1} · {nm}</option>{/if}{/each}
                    </select>
                  </label>
                </div>
                <div class="rows3">
                  <Param label="Threshold" min={-80} max={0} {...gp("threshold", ch.gate.threshold)} format={dbf} reset={-50} />
                  <Param label="Range" min={3} max={80} {...gp("range", ch.gate.range)} format={dbf} reset={40} />
                  {#if gate.mode === "expander"}<Param label="Ratio" min={1} max={10} step={0.5} {...gp("ratio", ch.gate.ratio)} format={(v) => `${v} : 1`} reset={2} />{/if}
                  <Param label="Attack" min={0} max={120} step={0.5} {...gp("attack", ch.gate.attack)} format={ms} reset={1} />
                  <Param label="Hold" min={0} max={2000} {...gp("hold", ch.gate.hold)} format={ms} reset={50} />
                  <Param label="Release" min={5} max={4000} {...gp("release", ch.gate.release)} format={ms} reset={200} />
                  <Param label="Key filter: low cut" log min={20} max={2000} value={c.num("gate.key_hpf", ch.gate.keyHpf) || 20} format={(v) => hzOff(c.num("gate.key_hpf", ch.gate.keyHpf) > 0 ? v : 0, 20)} onchange={(v) => c.patch("gate.key_hpf", { gate: { key_hpf: v <= 20 ? 0 : v } }, v <= 20 ? 0 : v)} />
                  <Param label="Key filter: high cut" log min={500} max={20000} value={c.num("gate.key_lpf", ch.gate.keyLpf) || 20000} format={(v) => (c.num("gate.key_lpf", ch.gate.keyLpf) <= 0 || v >= 20000 ? "off" : freqText(v))} onchange={(v) => c.patch("gate.key_lpf", { gate: { key_lpf: v >= 20000 ? 0 : v } }, v >= 20000 ? 0 : v)} />
                </div>
              </div>
            </div>
          </section>

          <section class="card" aria-label="Dynamics">
            <header>
              <h3>Dynamics</h3>
              <Tog label="Dyn" color="#6a4fd0" on={comp.on} onclick={() => c.flip("comp.on", ch.comp.on, (v) => channelCmd(ch.n, { comp: { on: v } }))} />
              <Tog label="Auto release" on={c.on("comp.auto_release", ch.comp.autoRelease)} title="The release follows the sound" onclick={() => c.flip("comp.auto_release", ch.comp.autoRelease, (v) => channelCmd(ch.n, { comp: { auto_release: v } }))} />
            </header>
            <div class="dynrow">
              <div class="graph">
                <DynGraph path={compPath(comp)} thresholdX={thresholdX(comp.threshold, -60)} on={comp.on} color="#a99bff" label={`Compressor curve: threshold ${Math.round(comp.threshold)} dB, ratio ${comp.ratio} to 1`} />
                <div class="gr" title="Gain reduction"><span>Reduction</span><span class="grtrack" aria-hidden="true"><span class="grbar" use:meterBar={{ key: `chgr:${ch.n}`, look: "grWidth" }}></span></span></div>
              </div>
              <div class="side">
                <div class="sel3">
                  <label>
                    <span>Detector</span>
                    <select value={comp.detect} onchange={(e) => ctl.send(`ch:${ch.n}:comp.detect`, channelCmd(ch.n, { comp: { detect: (e.currentTarget as HTMLSelectElement).value } }))}>
                      <option value="peak">Peak</option>
                      <option value="rms">RMS</option>
                    </select>
                  </label>
                  <label>
                    <span>Key source</span>
                    <select value={String(comp.key)} onchange={(e) => ctl.send(`ch:${ch.n}:comp.key`, channelCmd(ch.n, { comp: { key: Number((e.currentTarget as HTMLSelectElement).value) } }))}>
                      <option value="0">Self</option>
                      {#each names.channels as nm, i (i)}{#if i + 1 !== ch.n}<option value={String(i + 1)}>{i + 1} · {nm}</option>{/if}{/each}
                    </select>
                  </label>
                </div>
                <div class="rows3">
                  <Param label="Threshold" min={-60} max={0} {...cp("threshold", ch.comp.threshold)} format={dbf} reset={-20} />
                  <Param label="Ratio" min={1} max={20} step={0.5} {...cp("ratio", ch.comp.ratio)} format={(v) => `${v} : 1`} reset={3} />
                  <Param label="Knee" min={0} max={10} step={0.5} {...cp("knee", ch.comp.knee)} format={dbf} reset={2} />
                  <Param label="Attack" min={0} max={120} step={0.5} {...cp("attack", ch.comp.attack)} format={ms} reset={10} />
                  <Param label="Release" min={5} max={4000} {...cp("release", ch.comp.release)} format={ms} reset={100} />
                  <Param label="Make-up" min={0} max={24} step={0.5} {...cp("makeup", ch.comp.makeup)} format={(v) => `+${v} dB`} reset={0} />
                  <Param label="Mix" min={0} max={100} {...cp("mix", ch.comp.mix)} format={(v) => `${Math.round(v)} %`} reset={100} />
                  <Param label="Key filter: low cut" log min={20} max={2000} value={c.num("comp.key_hpf", ch.comp.keyHpf) || 20} format={(v) => hzOff(c.num("comp.key_hpf", ch.comp.keyHpf) > 0 ? v : 0, 20)} onchange={(v) => c.patch("comp.key_hpf", { comp: { key_hpf: v <= 20 ? 0 : v } }, v <= 20 ? 0 : v)} />
                </div>
              </div>
            </div>
          </section>

          <section class="card eqcard" aria-label="EQ">
            <header>
              <h3>EQ</h3>
              <Tog label="EQ" color="#1f7f7b" on={eqOn} onclick={() => c.flip("eq_on", ch.eqOn, (v) => channelCmd(ch.n, { eq_on: v }))} />
            </header>
            <div class="eqgraph"><EqGraph ch={{ ...ch, eqOn }} {ctl} /></div>
            <div class="bands">
              <div class="band" style:--c={CUT_COLORS.low}>
                <div class="bhead"><span class="bn">LC</span><Tog label={ch.hpf > 0 ? "On" : "Off"} color="#1f7f7b" on={ch.hpf > 0} onclick={() => ctl.send(`ch:${ch.n}:hpf_on`, channelCmd(ch.n, { hpf_on: !(ch.hpf > 0) }))} /></div>
                <DragValue label="Low cut frequency" log value={ch.hpf > 0 ? ch.hpf : ch.hpfLast} min={LOW_CUT.min} max={LOW_CUT.max} step={1.03} format={freqText} onchange={(v) => ctl.send(`ch:${ch.n}:eqpt:lc`, channelCmd(ch.n, { hpf: Math.round(v) }))} onreset={() => ctl.send(`ch:${ch.n}:eqpt:lc`, channelCmd(ch.n, { hpf: 80 }))} />
              </div>
              {#each ch.eq.slice(0, EQ_SHOWN) as b, i (i)}
                <div class="band" style:--c={BAND_COLORS[i]}>
                  <div class="bhead"><span class="bn">{i + 1}</span><Tog label={b.on ? "On" : "Off"} color="#1f7f7b" on={b.on} onclick={() => ctl.send(`ch:${ch.n}:eqtog:b${i + 1}`, eqBandCmd(ch.n, i, { on: !b.on }))} /></div>
                  <select aria-label={`Band ${i + 1} shape`} value={b.shape} onchange={(e) => ctl.send(`ch:${ch.n}:eq${i}.shape`, eqBandCmd(ch.n, i, { shape: (e.currentTarget as HTMLSelectElement).value }))}>
                    {#each bandShapes(b.shape) as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
                  </select>
                  <DragValue label={`Band ${i + 1} gain`} value={b.gain} min={-15} max={15} step={0.5} per={4} format={gainText} onchange={(v) => ctl.send(`ch:${ch.n}:eq${i}.gain`, eqBandCmd(ch.n, i, { gain: v }))} onreset={() => ctl.send(`ch:${ch.n}:eq${i}.gain`, bandResetCmd(ch.n, i, "gain"))} />
                  <DragValue label={`Band ${i + 1} frequency`} log value={b.freq} min={20} max={20000} step={1.03} format={freqText} onchange={(v) => ctl.send(`ch:${ch.n}:eq${i}.freq`, eqBandCmd(ch.n, i, { freq: Math.round(v) }))} onreset={() => ctl.send(`ch:${ch.n}:eq${i}.freq`, bandResetCmd(ch.n, i, "freq"))} />
                  <DragValue label={`Band ${i + 1} width (Q)`} log value={b.q} min={0.3} max={10} step={1.05} format={(v) => `Q ${v.toFixed(1)}`} onchange={(v) => ctl.send(`ch:${ch.n}:eq${i}.q`, eqBandCmd(ch.n, i, { q: Math.round(v * 100) / 100 }))} onreset={() => ctl.send(`ch:${ch.n}:eq${i}.q`, bandResetCmd(ch.n, i, "q"))} />
                </div>
              {/each}
              <div class="band" style:--c={CUT_COLORS.high}>
                <div class="bhead"><span class="bn">HC</span><Tog label={ch.lpf > 0 ? "On" : "Off"} color="#1f7f7b" on={ch.lpf > 0} onclick={() => ctl.send(`ch:${ch.n}:lpf_on`, channelCmd(ch.n, { lpf_on: !(ch.lpf > 0) }))} /></div>
                <DragValue label="High cut frequency" log value={ch.lpf > 0 ? ch.lpf : ch.lpfLast} min={HIGH_CUT.min} max={HIGH_CUT.max} step={1.03} format={freqText} onchange={(v) => ctl.send(`ch:${ch.n}:eqpt:hc`, channelCmd(ch.n, { lpf: Math.round(v) }))} onreset={() => ctl.send(`ch:${ch.n}:eqpt:hc`, channelCmd(ch.n, { lpf: 12000 }))} />
              </div>
            </div>
            <p class="hint">Drag a point on the graph, or drag a band’s gain, frequency or Q up and down. Double-click a value to reset it, or a point to switch it off or on.</p>
          </section>
        </div>
      {:else if tab === "sends"}
        <div class="sogrid">
          <div class="socol">
            <section class="card" aria-label="Output">
              <header>
                <h3>Output</h3>
                <Tog label="Main" on={c.on("main", ch.main)} onclick={() => c.flip("main", ch.main, (v) => channelCmd(ch.n, { main: v }))} />
                <Tog label="Stream" on={c.on("stream.on", ch.stream.on)} onclick={() => c.flip("stream.on", ch.stream.on, (v) => streamSendCmd(ch.n, { on: v }))} />
                <Tog label="IEM" color="#9a5f1a" on={c.on("iem", ch.iem)} onclick={() => c.flip("iem", ch.iem, (v) => channelCmd(ch.n, { iem: v }))} />
              </header>
              <Param label={ch.link || ch.pairSecond ? "Balance" : "Pan"} min={-1} max={1} step={0.02} value={c.num("pan", ch.pan)} format={(v) => panText(v).long} reset={0} onchange={(v) => c.patch("pan", { pan: v }, v)} />
              {#each [{ what: "groups" as const, title: "Group buses", list: names.groups, flags: ch.groups }, { what: "dca" as const, title: "DCAs", list: names.dcas, flags: ch.dca }, { what: "mute_groups" as const, title: "Mute groups", list: names.muteGroups, flags: ch.muteGroups }] as m (m.what)}
                <div class="member">
                  <span class="mh">{m.title}</span>
                  <div class="mlist">
                    {#each m.list as nm, i (i)}
                      {@const on = c.on(`${m.what}${i + 1}`, m.flags[i] ?? false)}
                      <Tog label={nm} {on} onclick={() => c.flip(`${m.what}${i + 1}`, m.flags[i] ?? false, (v) => memberCmd(ch.n, m.what, i + 1, v))} />
                    {/each}
                  </div>
                </div>
              {/each}
            </section>
            <section class="card" aria-label="Auto-mix and camera" data-testid="cw-assist">
              <header>
                <h3>Auto-mix & camera</h3>
                <Tog label="In the auto-mix" color="#2f7d6b" on={c.on("automix", ch.automix)} testid="cw-automix" onclick={() => c.flip("automix", ch.automix, (v) => channelAutomixCmd(ch.n, v))} />
              </header>
              <Param label="Auto-mix weight" min={-12} max={12} step={1} value={c.num("automix_weight", ch.automixWeight)} format={(v) => `${v > 0 ? "+" : ""}${Math.round(v)} dB`} reset={0} onchange={(v) => c.set("automix_weight", automixWeightCmd(ch.n, v), Math.round(v))} />
              <p class="hint">{AUTOMIX_HELP} A higher weight wins more of the share.{automixOn ? "" : " The desk’s auto-mix is off now (Auto-mix, beside the faders)."}</p>
              <label>
                <span>Follows a camera</span>
                <select value={ch.follows} disabled={cam.disabled} data-testid="cw-follows" onchange={(e) => ctl.send(`ch:${ch.n}:follows`, followsCmd(ch.n, (e.currentTarget as HTMLSelectElement).value))}>
                  <option value="">No camera</option>
                  {#each cam.cameras as name (name)}<option value={name}>{name}</option>{/each}
                </select>
              </label>
              <p class="hint" data-testid="cw-follows-note">{cam.note}</p>
            </section>
          </div>
          <section class="card" aria-label="Sends to every mix">
            <header><h3>Sends to every mix</h3></header>
            <div class="sstrips" data-testid="cw-sends">
              {#each sendRows as r (r.key)}
                {@const mk = sendMeterKey(ch.n, r.s)}
                <div class="ss">
                  <span class="sname" class:stream={r.bus === "stream"} title={r.name}>{r.name}</span>
                  <select class="tap" aria-label={`${r.name} send: where it is taken`} title={TAPS.find((t) => t.id === r.s.tap)?.tip} value={r.s.tap} onchange={(e) => setTap(r, (e.currentTarget as HTMLSelectElement).value as SendTap)}>
                    {#each TAPS as t (t.id)}<option value={t.id}>{t.label}</option>{/each}
                  </select>
                  <div class="sf"><Fader db={sendDb(r)} label={`${r.name} send level`} meters={mk ? [mk] : []} dim={!r.s.on} onchange={(db) => setSend(r, db)} /></div>
                  <span class="sdb">{r.s.on || sendDb(r) > OFF_DB ? dbText(sendDb(r)) : "off"}</span>
                  {#if r.bus !== "stream" && r.stereo}
                    <input class="span" type="range" min="-1" max="1" step="0.05" aria-label={`${r.name} send pan`} title={`Pan in ${r.name}: ${r.s.pan === null ? "as the channel" : panText(r.s.pan).long}`} value={r.s.pan ?? ch.pan} oninput={(e) => ctl.send(`ch:${ch.n}:${r.key}.pan`, auxSendCmd(ch.n, r.bus as number, { pan: Number((e.currentTarget as HTMLInputElement).value) }))} />
                  {:else}
                    <span class="span-space" aria-hidden="true"></span>
                  {/if}
                </div>
              {/each}
            </div>
          </section>
        </div>
      {:else if chFx}
        <ChannelFxTab name={ch.name} fx={chFx} buses={fxBuses} {ctl} />
      {/if}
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
    width: min(1808px, calc(100vw - 32px));
    height: min(968px, calc(100vh - 32px));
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
  .title {
    font-size: 18px;
    font-weight: 800;
    white-space: nowrap;
  }
  .src {
    color: var(--text-label);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 240px;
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
  .msg {
    color: #7fd39a;
    font-size: 12.5px;
    white-space: nowrap;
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
  .btn:hover:not(:disabled) {
    background: #2a2d35;
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .btn.armed {
    background: #5a1f24;
    border-color: #e5484d;
  }
  .anchor {
    position: relative;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px 16px 16px;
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
  .chgrid {
    display: grid;
    grid-template-columns: minmax(420px, 0.9fr) minmax(0, 1.4fr);
    grid-template-rows: auto auto auto;
    gap: 12px;
    align-items: start;
  }
  .chgrid > .card:not(.eqcard) {
    grid-column: 1;
  }
  .eqcard {
    grid-column: 2;
    grid-row: 1 / span 3;
    align-self: stretch;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    font-size: 12px;
    color: #c5c8d1;
  }
  select,
  input[type="text"] {
    min-width: 0;
    width: 100%;
    padding: 4px 6px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #0f1014;
    color: var(--text);
    font-size: 12px;
  }
  .sel2 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 2fr);
    gap: 8px;
  }
  .sel3 {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 8px;
  }
  .rows {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
  }
  .rows3 {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
  }
  .note {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
  }
  .dynrow {
    display: grid;
    grid-template-columns: 190px minmax(0, 1fr);
    gap: 14px;
  }
  .graph {
    display: flex;
    flex-direction: column;
    gap: 6px;
    height: 170px;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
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
  .eqgraph {
    flex: 1;
    min-height: 300px;
  }
  .bands {
    display: grid;
    grid-template-columns: repeat(8, minmax(0, 1fr));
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
  .hint {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.4;
  }
  .sogrid {
    display: grid;
    grid-template-columns: minmax(300px, 0.55fr) minmax(0, 2fr);
    gap: 12px;
    align-items: start;
  }
  .socol {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .member {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .mh {
    font-size: 12px;
    color: #c5c8d1;
  }
  .mlist {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .sstrips {
    display: flex;
    gap: 6px;
    height: max(420px, calc(100vh - 230px));
    max-height: 760px;
  }
  .ss {
    flex: 1 1 0;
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
  .sname {
    align-self: stretch;
    height: 36px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0 3px;
    background: #247a76;
    color: #fff;
    font-size: 12px;
    font-weight: 700;
    line-height: 13px;
    text-align: center;
    overflow: hidden;
  }
  .sname.stream {
    background: #6e5ce6;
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
  .span {
    width: calc(100% - 8px);
    margin: 0;
    accent-color: #6e5ce6;
  }
  .span-space {
    height: 16px;
  }
  .presets {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
  }
  .ph {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-label);
  }
  .prow {
    display: flex;
    gap: 4px;
  }
  .pload {
    flex: 1;
    min-width: 0;
    padding: 6px 8px;
    border-radius: 5px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pload:hover {
    background: #24223a;
    border-color: #6e5ce6;
  }
  .pdel {
    flex: none;
    width: 28px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text-label);
    cursor: pointer;
  }
  .none {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
  }
  .psave {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
</style>
