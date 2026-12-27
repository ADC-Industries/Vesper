<script lang="ts">
  // A Vesper Mosaic Display box's display power in its screen's panel (lane D10): this screen's
  // display (on / standby / unknown, as the box says), Off / On for the screen or the whole box
  // (until the box's next scheduled change), HDMI-CEC for the screen where the box has a CEC
  // device for it, and what holds the box's power now (the schedule, or a command by hand).
  import type { MosaicBox, MosaicScreen } from "$protocol";
  import { Button, StatusDot } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { boxPowerNote, powerStatus } from "./power";

  let { box, screen }: { box: MosaicBox; screen: MosaicScreen } = $props();
  let p = $derived(screen.power);
  let s = $derived(p ? powerStatus(p) : null);
</script>

{#if box.power}
  <div class="st-row power" data-testid="mosaic-power">
    <span class="lbl">Power</span>
    {#if p && s}
      <span title={s.title}><StatusDot status={s.status} label={s.label} /></span>
      <Button size="sm" onclick={() => mosaicPage.setScreenPower(box.machine, screen.number, { on: !p.on })} disabled={!box.power.supported}>{p.on ? "Screen off" : "Screen on"}</Button>
      <label class="cec" title={p.cecPresent ? "Switch the TV itself to standby and back over HDMI-CEC (off: DPMS alone)" : "No HDMI-CEC device for this screen on the box: a USB-CEC adapter adds one"}>
        <input type="checkbox" checked={!!p.cec} disabled={!p.cecPresent && !p.cec} onchange={(e) => mosaicPage.setScreenPower(box.machine, screen.number, { cec: e.currentTarget.checked })} data-testid="mosaic-power-cec" />
        HDMI-CEC{p.cecPresent ? "" : " (none)"}
      </label>
    {:else}
      <span class="st-meta">{screen.connected === false ? "No display plugged in" : "Not reported by the box"}</span>
    {/if}
    <span class="st-grow"></span>
    <Button size="sm" onclick={() => box.power && mosaicPage.setBoxPower(box.machine, !box.power.on)} disabled={!box.power.supported}>{box.power.on ? "All screens off" : "All screens on"}</Button>
  </div>
  <div class="st-row">
    <span class="lbl"></span>
    <span class="st-meta" data-testid="mosaic-power-note">{boxPowerNote(box.power)}{p?.manual ? " · this screen set by hand" : ""}</span>
    {#if p?.problem}<span class="st-problem">{p.problem}</span>{/if}
  </div>
{/if}

<style>
  .lbl {
    color: var(--text-label);
    min-width: 48px;
  }
  .cec {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
</style>
