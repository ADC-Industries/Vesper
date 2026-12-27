<script lang="ts">
  // A Vesper Mosaic Display box's display power in its screen's panel (lane D10): this screen's
  // display (on / standby / unknown, as the box says), Off / On for the screen or the whole box
  // (until the box's next scheduled change), the screen's HDMI-CEC setting (admins: off, auto or
  // one of the box's devices), and what holds the box's power now (the schedule, or a command by
  // hand). Its TV over HDMI-CEC (lane screens): its power as it says it, Turn TV on / off
  // (standby) / Switch TV to this input (operators), what it was last asked and when it changed;
  // disabled with one plain line why where it can't be (no adapter, a Windows box, CEC off). Its
  // volume (IDN Beta69): Vol − / Vol + / Mute (the remote's keys, one press each; no volume set
  // to a number), "Volume 35" / "Muted" where the TV says them, plainly when it doesn't; off
  // while the TV says standby; clicks made while one is on its way go in one next ask.
  import type { MosaicBox, MosaicScreen } from "$protocol";
  import { Button, StatusDot } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { sitePage } from "../../state/site.svelte";
  import { boxPowerNote, cecChoices, cecLocked, cecValue, powerStatus, TV_HELP, tvControls, tvNote, tvSoundText, tvStatus, tvVolumeControls } from "./power";

  let { box, screen }: { box: MosaicBox; screen: MosaicScreen } = $props();
  let p = $derived(screen.power);
  let s = $derived(p ? powerStatus(p) : null);
  let tvc = $derived(tvControls(box, p));
  let tvs = $derived(tvStatus(p?.tv));
  let tvv = $derived(tvVolumeControls(box, p));
  let volBusy = $derived(mosaicPage.tvVolumeBusy[`${box.machine}/${screen.number}`] ?? false);
  let sound = $derived(tvSoundText(p?.tv));
  let now = $state(Date.now() / 1000);
  $effect(() => {
    const t = setInterval(() => (now = Date.now() / 1000), 5000);
    return () => clearInterval(t);
  });
  let note = $derived(tvNote(p?.tv, now));
  let admin = $derived(sitePage.status?.you.role === "admin");

  /** A new HDMI-CEC setting; refused (an operator, the box didn't take it): the list shows the
   *  stored one again. */
  async function setCec(el: HTMLSelectElement) {
    const took = await mosaicPage.setScreenPower(box.machine, screen.number, { cec: el.value });
    if (took === undefined && p) el.value = cecValue(p);
  }
</script>

{#if box.power}
  <div class="st-row power" data-testid="mosaic-power">
    <span class="lbl">Power</span>
    {#if p && s}
      <span title={s.title}><StatusDot status={s.status} label={s.label} /></span>
      <Button size="sm" onclick={() => mosaicPage.setScreenPower(box.machine, screen.number, { on: !p.on })} disabled={!box.power.supported}>{p.on ? "Screen off" : "Screen on"}</Button>
      <label
        class="cec"
        title={!(p.cecPresent || p.cecDevices?.length)
          ? "No HDMI-CEC device on the box: a USB-CEC adapter adds one"
          : `Switch the TV itself over HDMI-CEC as well (off: DPMS alone). Auto: the adapter on the screen's connector, else one left over; a device: a USB adapter, or a connector its adapter doesn't name. ${admin ? "Admins only." : "Admins only: unlock admin or sign in as an admin to change it."}`}
      >
        HDMI-CEC
        <select value={cecValue(p)} disabled={cecLocked(p, sitePage.status?.you.role)} onchange={(e) => void setCec(e.currentTarget)} data-testid="mosaic-power-cec">
          {#each cecChoices(p) as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
        </select>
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
  {#if !tvc.hidden}
    <div class="st-row power" data-testid="mosaic-tv">
      <span class="lbl">TV</span>
      {#if tvc.enabled}
        <span title={tvs.title}><StatusDot status={tvs.status} label={tvs.label} /></span>
      {/if}
      <Button size="sm" disabled={!tvc.enabled} onclick={() => mosaicPage.askTv(box.machine, screen.number, { power: "on" })} data-testid="mosaic-tv-on">Turn TV on</Button>
      <Button size="sm" disabled={!tvc.enabled} onclick={() => mosaicPage.askTv(box.machine, screen.number, { power: "standby" })} data-testid="mosaic-tv-standby">Turn TV off (standby)</Button>
      <Button size="sm" disabled={!tvc.enabled} onclick={() => mosaicPage.askTv(box.machine, screen.number, { input: true })} data-testid="mosaic-tv-input">Switch TV to this input</Button>
    </div>
    <div class="st-row">
      <span class="lbl"></span>
      <span class="st-meta" data-testid="mosaic-tv-note">{tvc.why ?? (note || TV_HELP)}</span>
      {#if tvc.enabled && p?.tv?.error}<span class="st-problem">{p.tv.error}</span>{/if}
    </div>
    {#if tvc.enabled}
      <div class="st-row power" data-testid="mosaic-tv-volume">
        <span class="lbl">Volume</span>
        <Button size="sm" disabled={!tvv.enabled} aria-busy={volBusy} class={volBusy ? "busy" : ""} title="The TV remote's volume down key, once per click" onclick={() => void mosaicPage.pressTvVolume(box.machine, screen.number, -1)} data-testid="mosaic-tv-volume-down">Vol −</Button>
        <Button size="sm" disabled={!tvv.enabled} aria-busy={volBusy} class={volBusy ? "busy" : ""} title="The TV remote's volume up key, once per click" onclick={() => void mosaicPage.pressTvVolume(box.machine, screen.number, 1)} data-testid="mosaic-tv-volume-up">Vol +</Button>
        <Button size="sm" disabled={!tvv.enabled} pressed={tvv.enabled ? (p?.tv?.muted ?? undefined) : undefined} title="The TV remote's mute key: mutes or unmutes" onclick={() => mosaicPage.askTv(box.machine, screen.number, { mute: "toggle" })} data-testid="mosaic-tv-mute">Mute</Button>
        {#if tvv.why}<span class="st-meta">{tvv.why}</span>{:else if sound}<span class="st-meta" data-testid="mosaic-tv-sound">{sound}</span>{/if}
      </div>
    {/if}
    {#if tvc.enabled && note}<div class="st-row"><span class="lbl"></span><span class="st-meta">{TV_HELP}</span></div>{/if}
  {/if}
{/if}

<style>
  .lbl {
    color: var(--text-label);
    min-width: 48px;
  }
  .cec select {
    font-size: var(--fs-sm);
  }
  .power :global(.ui-btn.busy) {
    cursor: progress;
    opacity: 0.75;
  }
  .cec {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
</style>
