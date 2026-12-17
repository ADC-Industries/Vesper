<script lang="ts">
  // A bus or master strip (CantorConsoleB): the name tile, where it goes (its code and the desk
  // outputs it is patched to), its EQ curve, the fader with its stereo meter, the level, Mute,
  // and (auxes, FX, the stream) "Sends": every channel's send to it on the channel faders. The
  // EQ curve opens the bus editor (`oneditor`). Feedback: while the bus rings, its destination
  // box is a red warning with the frequency ("Feedback 2.47 kHz", cleared when the desk says it
  // is over); notches still placed show in amber.
  import type { BusView } from "./desk";
  import { busCode, busDest, takesSends } from "./commands";
  import { dbText } from "./law";
  import type { CantorFeedback } from "$protocol";
  import { feedbackWarning, hzText } from "./live";
  import Fader from "./Fader.svelte";
  import EqThumb from "./EqThumb.svelte";

  let {
    bus,
    color,
    wide = false,
    onFaders = false,
    readOnly = false,
    safeMode = false,
    feedback = null,
    onlevel,
    onmute,
    onsends,
    onsafe,
    oneditor,
  }: {
    bus: BusView;
    /** Its colour when it has none of its own. */
    color: string;
    /** The masters are a little wider. */
    wide?: boolean;
    /** Its sends are on the channel faders now. */
    onFaders?: boolean;
    readOnly?: boolean;
    /** Choosing recall safes: the tile switches the bus's safe. */
    safeMode?: boolean;
    /** Its feedback (rings, notches) when it rings or holds notches. */
    feedback?: CantorFeedback | null;
    onlevel: (db: number) => void;
    onmute: () => void;
    onsends?: () => void;
    onsafe?: () => void;
    /** Opens the bus editor (EQ, dynamics, graphic EQ, a matrix's contents). */
    oneditor?: () => void;
  } = $props();

  let dest = $derived(busDest(bus.outputs));
  let meters = $derived(bus.meter ? [`out:${bus.meter[0]}`, `out:${bus.meter[1]}`] : []);
  let canSends = $derived(takesSends(bus.kind) && !!onsends);
  let ring = $derived(feedbackWarning(feedback));
  let notched = $derived(feedback?.notches.length ?? 0);
  let fbTip = $derived(
    feedback
      ? `${bus.name}: ${ring ? `${ring}${feedback.rings.length > 1 ? ` (and ${feedback.rings.slice(1).map(hzText).join(", ")})` : ""}` : "no ring now"}${notched ? `; ${notched} notch${notched === 1 ? "" : "es"} placed (${feedback.notches.map((n) => hzText(n.hz)).join(", ")})` : ""}. Open the editor to see or clear them.`
      : "",
  );
  let what = $derived(bus.kind === "fx" && bus.effect && bus.effect !== "none" ? bus.effect[0]!.toUpperCase() + bus.effect.slice(1) : null);
</script>

<div class="bus" class:wide class:muted={bus.mute} class:on={onFaders} data-testid={`bus-${bus.kind}-${bus.index}`}>
  {#if safeMode}
    <button type="button" class="tile safemode" class:safe-on={bus.safe} style:background={bus.color || color} aria-pressed={bus.safe} aria-label={`${bus.name}: recall safe`} title={`${bus.name}: ${bus.safe ? "recall safe (click: not safe)" : "not safe (click: recall safe)"}`} onclick={() => onsafe?.()}>{bus.name}</button>
  {:else}
    <span class="tile" class:safe-on={bus.safe} style:background={bus.color || color} title={bus.safe ? `${bus.name} · recall safe` : bus.name}>{bus.name}</span>
  {/if}
  {#if bus.safe}<span class="safe" title="Recall safe: a snapshot's recall leaves this bus as it is">SAFE</span>{/if}
  {#if ring}
    <div class="dest fb" role="alert" title={fbTip} data-testid={`bus-feedback-${bus.kind}-${bus.index}`}>
      <span class="fbw">Feedback</span>
      <span class="fbhz">{ring.slice("Feedback ".length)}</span>
    </div>
  {:else if notched}
    <div class="dest notched" title={fbTip} data-testid={`bus-notches-${bus.kind}-${bus.index}`}>
      <span class="code">Notches</span>
      <span class="out">{notched}</span>
    </div>
  {:else}
    <div class="dest" title={`${bus.name}: ${dest.tip}`}>
      <span class="code">{busCode(bus.kind, bus.index)}</span>
      <span class="out">{what ?? dest.code}</span>
    </div>
  {/if}
  {#if oneditor}
    <button type="button" class="eq open" title={`${bus.name}: ${bus.kind === "fx" ? "effect, " : ""}EQ, dynamics${bus.kind === "matrix" ? ", contents" : ""} (open the editor)`} aria-label={`Open ${bus.name}'s editor`} onclick={oneditor} data-testid={`bus-edit-${bus.kind}-${bus.index}`}><EqThumb eq={bus.eq} height={62} /></button>
  {:else}
    <span class="eq" title={`${bus.name} EQ`}><EqThumb eq={bus.eq} height={62} /></span>
  {/if}
  <Fader db={bus.fader} label={`${bus.name} level`} {meters} dim={bus.mute} disabled={readOnly} onchange={onlevel} />
  <span class="db">{dbText(bus.fader)}</span>
  <button type="button" class="mute" class:on={bus.mute} aria-pressed={bus.mute} aria-label={`${bus.mute ? "Unmute" : "Mute"} ${bus.name}`} disabled={readOnly} onclick={onmute}>{bus.mute ? "MUTED" : "Mute"}</button>
  <button
    type="button"
    class="sends"
    class:on={onFaders}
    class:hidden={!canSends}
    aria-pressed={onFaders}
    title="Put every channel’s send to this mix on the channel faders"
    tabindex={canSends ? 0 : -1}
    onclick={() => onsends?.()}
  >{onFaders ? "On faders" : "Sends"}</button>
</div>

<style>
  .bus {
    flex: none;
    width: 58px;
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
  .bus {
    position: relative;
  }
  .tile.safe-on {
    box-shadow: inset 0 0 0 2px #e4a23a;
  }
  .safe {
    position: absolute;
    top: 33px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 1;
    padding: 0 3px;
    border-radius: 3px;
    background: #9a5f1a;
    color: #fff;
    font-size: 9px;
    font-weight: 800;
    line-height: 12px;
    pointer-events: none;
  }
  .tile.safemode {
    border: 2px dashed #e4a23a;
    cursor: pointer;
    font-family: inherit;
  }
  .bus.wide {
    width: 62px;
  }
  .bus.on {
    background: #12292a;
    border-color: #2e8a86;
  }
  .bus.muted {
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
    padding: 3px 3px 4px;
    color: #fff;
    display: flex;
    align-items: center;
    justify-content: center;
    text-align: center;
    font-size: 11px;
    line-height: 13px;
    font-weight: 800;
    overflow: hidden;
  }
  .dest {
    flex: none;
    width: calc(100% - 4px);
    height: 40px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
    padding: 2px;
    border-radius: 4px;
    background: #0f1014;
    border: 1px solid var(--line);
    font-size: 11px;
    line-height: 1.3;
    text-align: center;
    overflow: hidden;
  }
  .dest.fb {
    background: #c5343a;
    border-color: #ff7a80;
    color: #fff;
    animation: ring 1s ease-in-out infinite alternate;
  }
  @keyframes ring {
    from {
      background: #c5343a;
    }
    to {
      background: #8e2126;
    }
  }
  .fbw {
    font-size: 10px;
    font-weight: 800;
    letter-spacing: -0.02em;
  }
  .fbhz {
    font-size: 10px;
    font-weight: 800;
    letter-spacing: -0.03em;
    white-space: nowrap;
  }
  .dest.notched {
    border-color: #b07a1f;
    background: #2a2210;
  }
  .dest.notched .code {
    color: #e4b56a;
  }
  .dest .code {
    color: #8a8e9a;
  }
  .dest .out {
    color: var(--text);
    font-size: 11.5px;
    font-weight: 700;
    white-space: nowrap;
  }
  .eq {
    flex: none;
    width: calc(100% - 4px);
  }
  .eq.open {
    display: block;
    padding: 0;
    border: 0;
    border-radius: 4px;
    background: none;
    cursor: pointer;
  }
  .eq.open:hover :global(.eq),
  .eq.open:focus-visible :global(.eq) {
    border-color: #a99bff;
  }
  .eq.open:focus-visible {
    outline: none;
  }
  .db {
    flex: none;
    font-size: 11px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .mute,
  .sends {
    flex: none;
    width: calc(100% - 4px);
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
  .sends {
    height: 26px;
    white-space: nowrap;
    letter-spacing: -0.02em;
    background: transparent;
    color: var(--text-label);
    font-weight: 700;
  }
  .sends.on {
    background: #12292a;
    border-color: #2e8a86;
    color: #7fd6d2;
  }
  button:disabled {
    cursor: default;
  }
</style>
