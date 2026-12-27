<script lang="ts">
  // A Vesper Mosaic Display screen's sound (S1) in its Screens ▸ Displays panel: off by default;
  // on, the feed's sound plays on one of the box's sound cards (listed by the box through the
  // site's server: HDMI 1 told from HDMI 2), at a volume (dB, a mark at 0 dB) and muted or not.
  // Part of the screen's settings draft: saved with "Save settings".
  import type { MosaicSound, MosaicSoundDevice } from "$protocol";
  import { Select, Slider, Switch } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { dbLabel, newSound, soundDeviceChoices, SOUND_DB } from "./mosaic";

  let { machine, name, sound = $bindable() }: { machine: string; name: string; sound: MosaicSound | undefined } = $props();

  let devices = $state.raw<MosaicSoundDevice[] | null>(null);
  let problem = $state<string | null>(null);

  async function load() {
    const c = mosaicPage.client();
    if (!c) return;
    try {
      devices = (await c.soundDevices(machine)).devices;
      problem = null;
    } catch (e) {
      problem = e instanceof Error ? e.message : String(e);
    }
  }
  $effect(() => {
    if (sound && devices === null && problem === null) void load();
  });

  /** Where 0 dB is along the slider's track (the thumb's half-width inset at each end). */
  const ZERO = (0 - SOUND_DB.min) / (SOUND_DB.max - SOUND_DB.min);
</script>

<div class="st-row sound" data-testid="mosaic-screen-sound">
  <span class="lbl">Sound</span>
  <Switch label={`${name}: play the feed's sound`} checked={!!sound} onchange={(on) => (sound = on ? newSound() : undefined)} data-testid="mosaic-sound-on" />
  {#if sound}
    <Select label={`${name}'s sound card`} options={soundDeviceChoices(devices, sound.device)} bind:value={sound.device} data-testid="mosaic-sound-device" />
    <span class="vol">
      <span class="track" style:--zero={ZERO}>
        <Slider label={`${name}'s volume`} min={SOUND_DB.min} max={SOUND_DB.max} step={0.5} width={180} bind:value={sound.volumeDb} />
        <button type="button" class="zero" title="Back to 0 dB" onclick={() => sound && (sound.volumeDb = 0)}>0 dB</button>
      </span>
      <output data-testid="mosaic-sound-volume">{dbLabel(sound.volumeDb)}</output>
    </span>
    <Switch label="Mute" showLabel checked={sound.mute} onchange={(m) => sound && (sound.mute = m)} data-testid="mosaic-sound-mute" />
  {:else}
    <span class="st-meta">Off: the feed plays without sound here.</span>
  {/if}
</div>
{#if sound && problem}<p class="st-problem" data-testid="mosaic-sound-problem">Couldn't list the box's sound cards: {problem}</p>{/if}
{#if sound && devices && devices.length === 0}<p class="st-meta" data-testid="mosaic-sound-none">The box lists no sound card: its default plays the sound, if it has one.</p>{/if}

<style>
  .sound {
    flex-wrap: wrap;
    gap: 10px 14px;
  }
  .vol {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .track {
    position: relative;
    display: inline-flex;
    padding-bottom: 14px;
  }
  /* The 0 dB mark under the track (the thumb is 14 px: its centre runs 7 px in from each end). */
  .track::before {
    content: "";
    position: absolute;
    left: calc(7px + (100% - 14px) * var(--zero));
    top: 13px;
    width: 1px;
    height: 5px;
    background: var(--text-label);
  }
  .zero {
    position: absolute;
    left: calc(7px + (100% - 14px) * var(--zero));
    top: 17px;
    transform: translateX(-50%);
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-label);
    font: inherit;
    font-size: 10px;
    line-height: 1;
    cursor: pointer;
  }
  .zero:hover {
    color: var(--text);
  }
  output {
    min-width: 6ch;
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
    color: var(--text-2);
  }
</style>
