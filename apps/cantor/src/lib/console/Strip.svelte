<script lang="ts">
  // A channel or DCA strip (CantorConsoleB): the name tile (click: select), the badges (48V,
  // Gate, Dynamics, FX) and IEM, AUTO (in the auto-mix: lit while the desk's auto-mix is on)
  // and CAM (follows a camera), the EQ thumbnail, the pan, the fader with its meter and gain
  // reduction, the level, Mute and Solo. A DCA has its tile, fader and Mute only.
  import type { ChannelView, DcaView } from "./desk";
  import { dbText } from "./law";
  import Fader from "./Fader.svelte";
  import EqThumb from "./EqThumb.svelte";
  import PanBar from "./PanBar.svelte";

  let {
    channel = null,
    dca = null,
    level,
    muted,
    selected,
    sendsTo = null,
    automixOn = false,
    readOnly = false,
    safeMode = false,
    onselect,
    onsafe,
    onlevel,
    onmute,
    onsolo,
    onpan,
  }: {
    channel?: ChannelView | null;
    dca?: DcaView | null;
    /** The fader's level: the channel's fader or its send (sends on faders), the DCA's fader. */
    level: number;
    /** Muted, by its own mute or a mute group. */
    muted: boolean;
    selected: boolean;
    /** The mix whose sends the faders show, by name (null: the main mix). */
    sendsTo?: string | null;
    /** The desk's auto-mix is on. */
    automixOn?: boolean;
    readOnly?: boolean;
    /** Choosing recall safes: the tile switches the channel's safe instead of selecting it. */
    safeMode?: boolean;
    onselect: () => void;
    onsafe?: () => void;
    onlevel: (db: number) => void;
    onmute: () => void;
    onsolo?: () => void;
    onpan?: (pan: number) => void;
  } = $props();

  const DEFAULT_COLOR = { channel: "#3a3f4b", dca: "#9a5f1a" };
  let name = $derived(channel?.name ?? dca?.name ?? "");
  let num = $derived(channel ? String(channel.n).padStart(2, "0") : `DCA ${dca?.index ?? ""}`);
  let color = $derived((channel?.color || dca?.color) || (channel ? DEFAULT_COLOR.channel : DEFAULT_COLOR.dca));
  let badges = $derived(
    channel
      ? [
          { t: "48", on: channel.phantom, col: "#b8364a", what: "Phantom power (48V)" },
          { t: "G", on: channel.gate, col: "#2f7d6b", what: "Gate" },
          { t: "D", on: channel.dyn, col: "#6a4fd0", what: "Dynamics" },
          { t: "FX", on: channel.fx, col: "#a8456b", what: "Sends to effects" },
        ]
      : [],
  );
  let autoTip = $derived(
    !channel?.automix
      ? "Not in the auto-mix"
      : `In the auto-mix${channel.automixWeight ? ` (weight ${channel.automixWeight > 0 ? "+" : ""}${channel.automixWeight} dB)` : ""}${automixOn ? "" : ": the auto-mix is off now"}`,
  );
  let camTip = $derived(channel?.follows ? `Follows ${channel.follows}: open while that camera is on air` : "Follows no camera");
  let tip = $derived(channel ? `${name}${channel.source ? ` · ${channel.source}` : ""}${channel.parked ? " · parked (not on the desk)" : ""}` : dca ? `${name}: ${dca.members.length ? `channels ${dca.members.join(", ")}` : "no channels"}` : name);
</script>

<div class="strip" class:muted class:selected class:dca={!!dca} data-testid={channel ? `strip-ch-${channel.n}` : `strip-dca-${dca?.index}`}>
  {#if safeMode && channel}
    <button type="button" class="tile safemode" style:background={color} aria-pressed={channel.safe} aria-label={`${name}: recall safe`} title={`${name}: ${channel.safe ? "recall safe (click: not safe)" : "not safe (click: recall safe)"}`} onclick={() => onsafe?.()}>
      <span class="num">{num}{#if channel.safe}<span class="safe">SAFE</span>{/if}</span>
      <span class="name">{name}</span>
    </button>
  {:else}
    <button type="button" class="tile" style:background={color} aria-pressed={selected} title={channel?.safe ? `${tip} · recall safe` : tip} onclick={onselect}>
      <span class="num">{num}{#if channel?.safe}<span class="safe" title="Recall safe: a snapshot's recall leaves this channel as it is">SAFE</span>{/if}</span>
      <span class="name">{name}</span>
    </button>
  {/if}
  <div class="badges" class:hidden={!channel}>
    {#each badges as b (b.t)}
      <span class="badge" class:on={b.on} style:--c={b.col} title={`${b.what} is ${b.on ? "on" : "off"}`}>{b.t}</span>
    {/each}
  </div>
  <span class="iem" class:on={channel?.iem} class:hidden={!channel} title={channel?.iem ? "In the in-ear mixes" : "Not in the in-ear mixes"}>IEM</span>
  <div class="assist" class:hidden={!channel}>
    <span class="auto" class:on={channel?.automix && automixOn} class:idle={channel?.automix && !automixOn} title={autoTip} data-testid={channel ? `strip-auto-${channel.n}` : undefined}>AUTO</span>
    <span class="cam" class:on={!!channel?.follows} title={camTip} data-testid={channel ? `strip-cam-${channel.n}` : undefined}>CAM</span>
  </div>
  <button type="button" class="eqbtn" class:hidden={!channel} onclick={onselect} title={channel ? `EQ ${channel.eq.on ? "on" : "off"} · low cut ${channel.eq.hpf > 0 ? `${Math.round(channel.eq.hpf)} Hz` : "off"}` : ""} aria-label={`${name}: EQ`} tabindex={channel ? 0 : -1}>
    {#if channel}<EqThumb eq={channel.eq} hp />{/if}
  </button>
  {#if channel && onpan}
    <PanBar pan={channel.pan} {name} disabled={readOnly} onchange={onpan} />
  {:else}
    <span class="pan-space" aria-hidden="true"></span>
  {/if}
  <Fader
    db={level}
    label={sendsTo ? `${name} send to ${sendsTo}` : `${name} level`}
    meters={channel ? [`ch:${channel.n}`] : []}
    grKey={channel ? `chgr:${channel.n}` : null}
    dim={muted}
    sends={!!sendsTo && !!channel}
    disabled={readOnly}
    onchange={onlevel}
  />
  <span class="db">{dbText(level)}</span>
  <button type="button" class="mute" class:on={muted} aria-pressed={muted} aria-label={`${muted ? "Unmute" : "Mute"} ${name}`} disabled={readOnly} onclick={onmute}>{muted ? "MUTED" : "Mute"}</button>
  <button type="button" class="solo" class:on={channel?.solo} class:hidden={!channel} aria-pressed={!!channel?.solo} aria-label={`Solo ${name} in your headphones`} disabled={readOnly || !channel} onclick={() => onsolo?.()}>Solo</button>
</div>

<style>
  .strip {
    flex: none;
    width: 69px;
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
  .strip.selected {
    background: #24223a;
    border-color: var(--accent);
  }
  .strip.muted {
    background: #241416;
    border-color: #7a2a30;
  }
  .hidden {
    visibility: hidden;
  }
  .tile {
    align-self: stretch;
    flex: none;
    margin: 0 -2px;
    height: 40px;
    box-sizing: border-box;
    padding: 3px 2px 4px;
    border: 0;
    border-radius: 0;
    color: #fff;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
    cursor: pointer;
  }
  .safe {
    margin-left: 4px;
    padding: 0 3px;
    border-radius: 3px;
    background: #9a5f1a;
    color: #fff;
    font-size: 9px;
    font-weight: 800;
    line-height: 12px;
    vertical-align: 1px;
  }
  .tile.safemode {
    border: 2px dashed #e4a23a;
  }
  .selected .tile {
    box-shadow: inset 0 0 0 2px #fff;
  }
  .tile .num {
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .tile .name {
    max-width: 100%;
    font-size: 12.5px;
    font-weight: 800;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badges {
    flex: none;
    display: grid;
    grid-template-columns: repeat(4, 14px);
    gap: 2px;
    min-height: 14px;
  }
  .badge {
    height: 14px;
    border-radius: 3px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 9.5px;
    font-weight: 800;
    line-height: 1;
    color: #8a8e9a;
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .badge.on {
    background: var(--c);
    color: #fff;
    box-shadow: inset 0 0 0 1px var(--c);
  }
  .iem {
    flex: none;
    width: 62px;
    height: 14px;
    border-radius: 3px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 11px;
    font-weight: 800;
    line-height: 1;
    letter-spacing: 0.06em;
    color: #8a8e9a;
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .iem.on {
    background: #9a5f1a;
    color: #fff;
    box-shadow: inset 0 0 0 1px #9a5f1a;
  }
  .assist {
    flex: none;
    display: grid;
    grid-template-columns: 34px 26px;
    gap: 2px;
  }
  .auto,
  .cam {
    height: 14px;
    border-radius: 3px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 9.5px;
    font-weight: 800;
    line-height: 1;
    letter-spacing: 0.04em;
    color: #8a8e9a;
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .auto.on {
    background: #2f7d6b;
    color: #fff;
    box-shadow: inset 0 0 0 1px #2f7d6b;
  }
  .auto.idle {
    color: #6fc2ad;
    box-shadow: inset 0 0 0 1px #2f7d6b;
  }
  .cam.on {
    background: #b8364a;
    color: #fff;
    box-shadow: inset 0 0 0 1px #b8364a;
  }
  .eqbtn {
    flex: none;
    width: 62px;
    height: 52px;
    padding: 0;
    border: 0;
    background: transparent;
    cursor: pointer;
  }
  .pan-space {
    flex: none;
    height: 16px;
  }
  .db {
    flex: none;
    font-size: 11px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .mute,
  .solo {
    flex: none;
    width: 60px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text-2);
    cursor: pointer;
    font-size: 11px;
    font-weight: 800;
  }
  .mute {
    height: 32px;
    letter-spacing: 0.04em;
  }
  .mute.on {
    background: #e5484d;
    border-color: #ff7a80;
    color: #fff;
  }
  .solo {
    height: 26px;
    background: transparent;
    color: var(--text-label);
    font-weight: 700;
  }
  .solo.on {
    background: #e4d27a;
    border-color: #e4d27a;
    color: #1a1300;
  }
  button:disabled {
    cursor: default;
  }
</style>
