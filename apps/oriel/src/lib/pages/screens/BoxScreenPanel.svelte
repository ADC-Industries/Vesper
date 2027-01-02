<script lang="ts">
  // The side panel of a display box's screen (Screens ▸ Displays): what it shows, identify and
  // test patterns (this screen, or its whole box), its power and TV, its mode, what it plays when
  // its feed is lost: all at once, as they are clicked. Its settings (sound, picture, rotation,
  // the fallback, "Keep in step") are a draft kept until Save settings, and say so while unsaved.
  // The box as a machine (address, program, diagnostics) is Vesper Site Manager's.
  // An Android display (`viaSite`) takes a source, identify and a test pattern: only those show.
  import type { MosaicChannel, MosaicFallback, MosaicFit, MosaicScreenSettings, MosaicWall } from "$protocol";
  import { Button, Select, StatusDot, Switch } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import {
    boxLogoNote,
    editableSettings,
    feedChoices,
    feedValue,
    hasSound,
    modeChoices,
    modeValue,
    offlineMarkNote,
    parseFeed,
    parseMode,
    sameSettings,
    screenLabel,
    screenStatus,
    settingsToSave,
    slideshowNote,
    stepInfo,
    WAITING_TEXT,
    wallPlace,
    withStepGroup,
    type DisplayTile,
  } from "./mosaic";
  import PanelHead from "./PanelHead.svelte";
  import PowerControls from "./PowerControls.svelte";
  import ScreenSound from "./ScreenSound.svelte";

  let {
    tile,
    tiles,
    channels,
    sources,
    walls,
    logo,
    onclose,
  }: { tile: DisplayTile; tiles: DisplayTile[]; channels: MosaicChannel[]; sources: string[]; walls: MosaicWall[]; logo: boolean; onclose: () => void } = $props();

  let box = $derived(tile.box);
  let screen = $derived(tile.screen);
  let status = $derived(screenStatus(screen));
  let wall = $derived(wallPlace(tile, walls));
  let step = $derived(stepInfo(tile, tiles, channels));
  // A test pattern is up on any screen of the box.
  let boxPattern = $derived(box.screens.some((s) => s.testPattern));

  /** The settings being edited, and the server's settings they were copied from (H08-1): a
   * screen selected again starts from the server's settings, and so does an unchanged draft
   * when they change (another admin, a wall made or deleted). Never the wall's tile. */
  let draft = $state<MosaicScreenSettings | null>(null);
  let draftBase = $state<MosaicScreenSettings | null>(null);
  let draftKey = $state<string | null>(null);
  $effect(() => {
    const cur = tile.screen.settings;
    const stale = draftKey !== tile.key || !draft || !draftBase;
    if (stale || (!sameSettings(cur, draftBase!) && sameSettings(draft!, draftBase!))) {
      draft = editableSettings(cur);
      draftBase = editableSettings(cur);
      draftKey = tile.key;
    }
  });
  let unsaved = $derived(!!draft && !!draftBase && !sameSettings(draft, draftBase));
  let saving = $state(false);
  async function save() {
    if (!draft || !draftBase) return;
    const key = tile.key;
    const body = settingsToSave(draftBase, draft, screen.settings);
    saving = true;
    try {
      const r = await mosaicPage.setSettings(box.machine, screen.number, body);
      // Saved: the draft is what the server has now, so its next change is picked up.
      if (r !== undefined && draftKey === key) {
        draft = { ...body };
        draftBase = { ...body };
      }
    } finally {
      saving = false;
    }
  }

  const FIT: { value: MosaicFit; label: string }[] = [
    { value: "fit", label: "Fit (black around)" },
    { value: "fill", label: "Fill (edges cut)" },
    { value: "stretch", label: "Stretch" },
  ];
  const ROTATION = [0, 90, 180, 270].map((r) => ({ value: String(r), label: `${r}°` }));
  const FALLBACK: { value: MosaicFallback; label: string }[] = [
    { value: "logo", label: "The site's logo" },
    { value: "last", label: "The last picture" },
    { value: "black", label: "Black" },
  ];
</script>

<PanelHead title={screen.name || `Screen ${screen.number}`} place={`${box.name} · screen ${screen.number}${screen.width ? ` · ${screen.width}×${screen.height}` : ""}`} {onclose} />
<div class="st-row"><StatusDot status={status.status} label={status.label} /></div>
{#if screen.waiting}<p class="st-meta waiting" data-testid="mosaic-screen-waiting">{WAITING_TEXT}.</p>{/if}
{#if screen.problem}<p class="st-problem">{screen.problem}</p>{/if}
{#if box.updateNeeded}<p class="st-problem" data-testid="mosaic-update-needed">{box.updateNeeded}</p>{/if}

<div class="field">
  <span class="lbl">Shows</span>
  <Select label="What this screen shows" options={feedChoices(sources, channels, screen.feed, box.viaSite)} value={feedValue(screen.feed)} onchange={(v) => mosaicPage.setFeed(box.machine, screen.number, parseFeed(v))} disabled={!!screen.wall} data-testid="mosaic-feed" />
  {#if wall}<span class="st-meta">Part of the video wall {wall}: it shows what the wall shows.</span>{/if}
</div>

<div class="st-row">
  <Button size="sm" onclick={() => mosaicPage.identify(box.machine, screen.number)}>Identify</Button>
  <Button size="sm" onclick={() => mosaicPage.testPattern(box.machine, screen.number, !screen.testPattern)}>{screen.testPattern ? "Test pattern off" : "Test pattern"}</Button>
</div>
{#if box.screens.length > 1}
  <div class="st-row">
    <Button size="sm" onclick={() => mosaicPage.identifyBox(box.machine)} data-testid="mosaic-box-identify">Identify box</Button>
    <Button size="sm" onclick={() => mosaicPage.testPatternBox(box.machine, !boxPattern)} data-testid="mosaic-box-test-pattern">{boxPattern ? "Box test patterns off" : "Test pattern on box"}</Button>
  </div>
{/if}

{#if !box.viaSite}
  {#if draft}
    <section class="st-card" data-testid="mosaic-settings">
      <div class="st-row">
        <h2>Settings</h2>
        <span class="st-grow"></span>
        {#if unsaved}<span class="unsaved" role="status" data-testid="mosaic-settings-unsaved">Not saved yet</span>{/if}
      </div>
      <div class="settings">
        <label>Picture<Select label="Picture" options={FIT} bind:value={draft.fit} /></label>
        <label>Rotation<Select label="Rotation" options={ROTATION} value={String(draft.rotation)} onchange={(v) => draft && (draft.rotation = Number(v))} /></label>
        <label>When the feed goes<Select label="When the feed goes" options={FALLBACK} bind:value={draft.fallback} /></label>
        <label>After (s)<input type="number" min="0" max="3600" bind:value={draft.fallbackAfterSeconds} /></label>
        <label>Overscan %<input type="number" min="0" max="20" step="0.5" bind:value={draft.overscan} /></label>
        <label title="Screens with the same group show their pictures in step (within one refresh), even with different feeds, when the feeds come from one Vesper server whose IDN outputs have the same group (Screens tab). A wall's screens keep their wall's.">Keep in step<input type="text" maxlength="48" placeholder="No group" disabled={!!screen.wall} value={draft.stepGroup ?? ""} onchange={(e) => draft && (draft = withStepGroup(draft, e.currentTarget.value))} data-testid="mosaic-step-group" /></label>
      </div>
      {#if hasSound(box)}
        {#key tile.key}<ScreenSound machine={box.machine} name={screenLabel(tile)} bind:sound={draft.sound} />{/key}
      {/if}
      <div class="st-row"><Button size="sm" variant="primary" onclick={save} disabled={!unsaved || saving}>Save settings</Button></div>
    </section>
  {/if}
  {#if step}
    <div class="field" data-testid="mosaic-step">
      <span class="lbl">In step</span>
      <StatusDot status={step.status} label={step.text} />
      <span class="st-meta">{step.others.length ? `with ${step.others.join(", ")}` : "No other screen in this group yet"}</span>
    </div>
  {/if}

  <div class="field" data-testid="mosaic-screen-mode">
    <span class="lbl">Mode</span>
    <Select label={`${screenLabel(tile)}'s display mode`} options={modeChoices(screen)} value={modeValue(screen.mode)} onchange={(v) => mosaicPage.setMode(box.machine, screen.number, parseMode(v))} disabled={!screen.modes?.length} />
    {#if screen.connected === false}<span class="st-meta">No display plugged in</span>
    {:else if screen.currentMode}<span class="st-meta">Shows {screen.currentMode.width}×{screen.currentMode.height} now</span>{/if}
  </div>
  <PowerControls {box} {screen} />
  {#if screen.slideshow}
    {@const ss = screen.slideshow}
    {@const note = slideshowNote(ss)}
    <div class="st-row" data-testid="mosaic-screen-slideshow" title="When the feed is lost beyond the hold, the box plays the signage channel's playlist as stills, then the logo, then black">
      <span class="lbl">Slideshow when the feed is lost</span>
      <Switch label={`${screenLabel(tile)}'s fallback slideshow`} checked={ss.on} disabled={!ss.supported} onchange={(v) => mosaicPage.setSlideshow(box.machine, screen.number, v)} />
      <StatusDot status={note.status} label={note.label} />
    </div>
    <div class="st-row" data-testid="mosaic-screen-offline-mark" title="A small dim note in the screen's bottom-right corner while the box plays the slideshow, so nobody takes the stills for the live feed">
      <span class="lbl">Offline mark</span>
      <Switch label={`${screenLabel(tile)}'s offline mark`} checked={ss.mark} disabled={!ss.supported || !ss.on} onchange={(v) => mosaicPage.setSlideshowMark(box.machine, screen.number, ss.on, v)} />
      <span class="st-meta">{offlineMarkNote(ss)}</span>
    </div>
  {/if}
  {#if logo}
    <div class="st-row" data-testid="mosaic-box-logo">
      <span class="lbl">Logo</span>
      <StatusDot status={box.logoState === "onBox" ? "ok" : box.logoState === "failed" ? "error" : "off"} label={boxLogoNote(box)} />
    </div>
  {/if}
{/if}

<style>
  .waiting {
    margin: 0;
    color: var(--warn);
  }
  .field {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
  }
  .lbl {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .unsaved {
    color: var(--live);
    font-size: var(--fs-sm);
  }
  .settings {
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: end;
    gap: 8px 10px;
  }
  .settings label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .settings input {
    width: 100%;
    box-sizing: border-box;
  }
</style>
