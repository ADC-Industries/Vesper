<script lang="ts">
  // Settings ▸ Audio ▸ Audio inputs: the box's live audio inputs (a microphone, a desk feed on a
  // sound card's inputs), each with its capture device, the channels it takes, its level, the
  // device's state and a meter (what the device gives, before the level), its mode (On: it
  // starts with the server) and an On / Off button. Slides and macros turn them on and off
  // with Audio Input actions; the inputs' fader below sets them all. Logic: ./audioInputs.
  import { onDestroy } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Trash from "lucide-svelte/icons/trash-2";
  import type { AudioInputEntry, AudioInputMode, AudioInputState } from "$protocol";
  import Button from "@vesper/ui/Button.svelte";
  import { session } from "../../state/session.svelte";
  import { audioInputsState } from "../../state/audioInputs.svelte";
  import { useLive } from "../../live";
  import { FADER_MAX_DB, FADER_MIN_DB, formatDb, meterFraction, meterZone } from "../show/audio";
  import { channelKey, channelOptions, deviceStatus, modeOptions } from "./audioInputs";

  const audio = useLive().audio;
  audioInputsState.ensure();
  void audioInputsState.loadDevices();

  let list = $derived(audioInputsState.list);
  let devices = $derived(audioInputsState.devices);
  let states = $derived(new Map(($audio?.inputs ?? []).map((s) => [s.id, s])));
  let fader = $derived($audio?.layers.audioInputs ?? { db: 0, muted: false });

  /** Peak of each input's channels, dBFS, from `audioLevels`. */
  let meters = $state<Record<string, number>>({});
  const conn = session.conn;
  const off = conn?.onAudioLevels((l) => {
    const next: Record<string, number> = {};
    for (const i of l.inputs ?? []) next[i.id] = Math.max(-60, ...i.levels);
    meters = next;
  });
  onDestroy(() => off?.());

  const r1 = (v: number) => Math.round(v * 10) / 10;
  const clampDb = (v: number) => r1(Math.min(FADER_MAX_DB, Math.max(FADER_MIN_DB, v)));

  function deviceOf(v: AudioInputEntry): string {
    return v.source?.type === "device" ? v.source.name : "";
  }

  function toggle(v: AudioInputEntry, st: AudioInputState | undefined) {
    void session.run({ type: "audioInput", input: v.id, on: !st?.on });
  }

  function setFader(db: number | null, muted: boolean | null) {
    if (db !== null) void session.run({ type: "setVolume", target: "audioInputs", db: clampDb(db) });
    if (muted !== null) void session.run({ type: "setMute", target: "audioInputs", muted });
  }
</script>

<div class="inputs" data-testid="audio-inputs">
  <div class="head">
    <h2>Audio inputs</h2>
    <span class="grow"></span>
    <button class="ibtn" onclick={() => audioInputsState.loadDevices()} title="Look for capture devices again" aria-label="Refresh capture devices"><RefreshCw size={14} /></button>
    <Button size="sm" icon={Plus} onclick={() => audioInputsState.create(devices.find((d) => d.default)?.name ?? null)} data-testid="audio-input-add">Add input</Button>
  </div>

  {#if !list.length}
    <p class="note">No audio inputs. Add one to mix a microphone or a sound card's inputs into the program audio, then turn it on and off from slides and macros (Audio Input actions).</p>
  {/if}

  {#each list as v (v.id)}
    {@const st = states.get(v.id)}
    {@const status = deviceStatus(st?.device, st?.detail)}
    {@const dev = deviceOf(v)}
    {@const known = devices.find((d) => d.name === dev)}
    {@const key = channelKey(v.audio?.channels)}
    {@const level = meters[v.id] ?? -60}
    <div class="row" data-testid="audio-input-row">
      <div class="line">
        <span class="dot {status.cls}" title={status.text}></span>
        <input
          class="name"
          type="text"
          value={v.name ?? ""}
          aria-label="Input name"
          onchange={(e) => {
            const n = e.currentTarget.value.trim();
            if (n && n !== v.name) void audioInputsState.update(v, { name: n });
          }}
          onkeydown={(e) => e.stopPropagation()}
        />
        <select
          class="mode"
          value={v.mode ?? "off"}
          onchange={(e) => audioInputsState.update(v, { mode: e.currentTarget.value as AudioInputMode })}
          aria-label="Mode"
          title="Mode. On: turned on when the server starts and when set to On. Off: only actions and the On / Off button turn it on."
          data-testid="audio-input-mode"
        >
          {#each modeOptions(v.mode) as o (o.value)}
            <option value={o.value} disabled={o.disabled}>Mode: {o.label}</option>
          {/each}
        </select>
        <Button size="sm" variant={st?.on ? "live" : "secondary"} pressed={!!st?.on} onclick={() => toggle(v, st)} disabled={!dev} title={st?.on ? "Turn it off (out of the program audio)" : "Turn it on (into the program audio)"}>
          {st?.on ? "On" : "Off"}
        </Button>
        <Button size="sm" variant="ghost" iconOnly icon={Trash} aria-label="Delete input" title="Delete input" onclick={() => audioInputsState.remove(v)} />
      </div>
      <div class="grid">
        <label>
          <span>Device</span>
          <select value={dev} onchange={(e) => audioInputsState.update(v, { device: e.currentTarget.value || null })} aria-label="Capture device">
            <option value="">None</option>
            {#if dev && !known}<option value={dev}>{dev} (not found)</option>{/if}
            {#each devices as d (d.name)}
              <option value={d.name} title={d.name}>{d.description}{d.busy ? " (in use)" : ""}</option>
            {/each}
          </select>
        </label>
        <label>
          <span>Channels</span>
          <select value={key} onchange={(e) => audioInputsState.update(v, { channels: e.currentTarget.value })} aria-label="Channels">
            {#each channelOptions(known?.channels, key) as o (o.value)}
              <option value={o.value} disabled={o.value === "custom"}>{o.label}</option>
            {/each}
          </select>
        </label>
        <label>
          <span>Level</span>
          <span class="lvl">
            <input
              type="range"
              min={FADER_MIN_DB}
              max={FADER_MAX_DB}
              step="0.5"
              value={v.audio?.volumeDb ?? 0}
              onchange={(e) => audioInputsState.update(v, { levelDb: clampDb(Number(e.currentTarget.value)) })}
              aria-label="Input level"
            />
            <span class="num">{formatDb(v.audio?.volumeDb ?? 0)} dB</span>
          </span>
        </label>
      </div>
      <div class="meter" title="What the device gives (before the level): {level <= -60 ? 'silence' : `${level} dBFS`}">
        <span class="fill" data-zone={meterZone(level)} style:width="{meterFraction(level) * 100}%"></span>
      </div>
      <div class="status {status.cls}">
        {status.text}{st?.on && st.levelDb !== (v.audio?.volumeDb ?? 0) ? ` · live level ${formatDb(st.levelDb)} dB (set by an action)` : ""}
      </div>
    </div>
  {/each}

  <label class="fader">
    <span>Inputs fader</span>
    <span class="lvl">
      <input type="range" min={FADER_MIN_DB} max={FADER_MAX_DB} step="0.5" value={fader.db} oninput={(e) => setFader(Number(e.currentTarget.value), null)} aria-label="Audio inputs fader" />
      <span class="num">{formatDb(fader.db)} dB</span>
      <Button size="sm" pressed={fader.muted} variant={fader.muted ? "danger" : "secondary"} onclick={() => setFader(null, !fader.muted)}>{fader.muted ? "Muted" : "Mute"}</Button>
    </span>
  </label>

  <p class="note">
    An input that is on stays on until an action turns it off, or the audio layer is cleared (Clear All too).
    One whose mode is On is turned on when the server starts, and clears leave it on: only an Off action or its button turns it off.
    Its sound reaches the speakers about 40 ms after the microphone: right for a stream or recording, not for the room.
  </p>
</div>

<style>
  .inputs {
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 640px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  h2 {
    margin: 0;
    font-size: 14px;
  }
  .grow {
    flex: 1;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name {
    flex: 1;
    min-width: 0;
  }
  .mode {
    flex: none;
    max-width: 260px;
  }
  .dot {
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--line-hover);
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.bad {
    background: var(--danger);
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) minmax(0, 1.4fr);
    gap: 8px;
  }
  .grid label,
  .fader {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .grid label > span:first-child,
  .fader > span:first-child {
    color: var(--text-2);
  }
  select {
    min-height: 28px;
    min-width: 0;
  }
  .lvl {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .lvl input {
    flex: 1;
    min-width: 0;
  }
  .num {
    flex: none;
    width: 60px;
    color: var(--text-label);
    font-variant-numeric: tabular-nums;
  }
  .meter {
    position: relative;
    height: 6px;
    border-radius: 3px;
    overflow: hidden;
    background: var(--line);
  }
  .fill {
    position: absolute;
    inset: 0 auto 0 0;
    background: #3fc75e;
    transition: width 80ms linear;
  }
  .fill[data-zone="yellow"] {
    background: #e3c234;
  }
  .fill[data-zone="red"] {
    background: #e5413b;
  }
  .status {
    color: var(--text-label);
    font-size: 12px;
    user-select: text;
  }
  .status.bad {
    color: var(--danger-text);
  }
  .note {
    margin: 0;
    color: var(--text-label);
    font-size: 12.5px;
    line-height: 1.45;
  }
</style>
