<script lang="ts">
  // The Displays tab of the Screens page: every screen the operator has in one grid, with a
  // picture, what it shows and its state: the displays plugged into this server (Vesper's own
  // outputs; displayGrid.ts) and the display boxes' screens (Vesper Mosaic, and Android displays,
  // docs/MOSAIC-DISPLAY-PLAN.md). Click one for its side panel (OwnDisplayPanel,
  // BoxScreenPanel). Identify all / test pattern on all go to every one of them. Under the grid,
  // for the display boxes: the video walls and their designer (WallsSection: the grid's screens
  // drag into a wall's cells), the power schedule and the site's logo. Nothing here waits for
  // Apply. The boxes as machines (address, program, diagnostics) are Vesper Site Manager's: one
  // never reached is only counted here.
  import { onDestroy } from "svelte";
  import { Button, StatusDot } from "@vesper/ui";
  import { jsonEqual, select, type Connection } from "@vesper/client";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { session } from "../../state/session.svelte";
  import { siteState } from "../../state/site.svelte";
  import { useLive } from "../../live";
  import { boxesWithoutScreens, displaySources, displayTiles, feedLabel, logoNote, SCREEN_DRAG, screenStatus, wallPlace, wallTiles } from "./mosaic";
  import { gridSummary, gridTiles, notReachedLine, ownPlace, ownScreens, ownShows, ownStatus, ownTiles } from "./displayGrid";
  import { powerBoxes } from "./power";
  import BoxScreenPanel from "./BoxScreenPanel.svelte";
  import OwnDisplayPanel from "./OwnDisplayPanel.svelte";
  import PowerSchedule from "./PowerSchedule.svelte";
  import WallsSection from "./WallsSection.svelte";

  let { conn }: { conn: Connection } = $props();

  const live = useLive();
  const liveDisplays = live.displays;
  const identifying = live.identify;
  // Every running screen, a signage channel's too (it can drive a display of this server).
  // svelte-ignore state_referenced_locally
  const running = select(conn.show, (st) => st?.screens ?? [], jsonEqual);

  let st = $derived(mosaicPage.state);
  let boxScreens = $derived(displayTiles(st));
  let own = $derived(ownTiles($liveDisplays.length ? $liveDisplays : mosaicPage.displays, mosaicPage.outputs, mosaicPage.screens, $running));
  let tiles = $derived(gridTiles(own, boxScreens));
  let channels = $derived(st?.channels ?? []);
  let sources = $derived(displaySources(mosaicPage.sources));
  let walls = $derived(st?.walls ?? []);
  let notReached = $derived(boxesWithoutScreens(st));
  let boxCount = $derived(new Set(boxScreens.map((t) => t.box.machine)).size);
  let ready = $derived(mosaicPage.ownLoaded && (mosaicPage.loaded || !siteState.has("mosaic")));

  let selKey = $state<string | null>(null);
  let sel = $derived(tiles.find((t) => t.key === selKey) ?? null);
  const close = () => (selKey = null);
  let broken = $state<Record<string, number>>({});

  // ---- the pictures of this server's displays: their screens' live previews, slow and small ----

  let pictures = $state.raw<Record<string, string>>({});
  let wanted = $derived([...new Set(own.filter((t) => t.display.connected).flatMap((t) => t.outputs.slice(0, 1).filter((o) => o.state).map((o) => o.screen)))].join(" "));
  $effect(() => {
    const ids = wanted.split(" ").filter(Boolean);
    for (const id of ids) conn.socket.subscribePreview(id, 2, 320);
    return () => {
      for (const id of ids) conn.socket.unsubscribePreview(id);
    };
  });
  // svelte-ignore state_referenced_locally
  onDestroy(conn.onPreview((p) => (pictures = { ...pictures, [p.screen]: p.url })));

  // ---- identify and test patterns ---------------------------------------------------------

  let anyPattern = $derived(tiles.some((t) => (t.kind === "own" ? t.outputs.some((o) => o.testPattern) : t.screen.testPattern)));

  function ownPattern(screens: string[], on: boolean) {
    for (const screen of screens) void session.run({ type: "setTestPattern", screen, pattern: on ? { type: "colorBars" } : null });
  }
  function identifyAll() {
    if (own.some((t) => t.outputs.length)) void session.run({ type: "identifyScreens", enabled: true });
    for (const t of own) if (t.display.connected && !t.outputs.length) void conn.rest.identifyDisplay(t.display.id).catch(() => {});
    if (boxScreens.length) void mosaicPage.identifyAll();
  }
  function patternAll() {
    const on = !anyPattern;
    ownPattern(ownScreens(own), on);
    if (boxScreens.length) void mosaicPage.testPatternAll(on);
  }

  let logoInput = $state<HTMLInputElement | null>(null);
  let logoUrl = $derived(st?.logo ? mosaicPage.logoUrl() : null);
</script>

<div class="displays st-page">
  <div class="main">
    <div class="st-head">
      <h1>Displays</h1>
      <span class="sub">{gridSummary(own.length, boxScreens.length, boxCount)}</span>
      <span class="st-grow"></span>
      <Button size="sm" onclick={identifyAll} disabled={!tiles.length}>Identify all</Button>
      <Button size="sm" onclick={patternAll} disabled={!tiles.length} title="On every display here; this server's screens show it on their other outputs too">{anyPattern ? "Clear test patterns" : "Test pattern on all"}</Button>
    </div>

    {#if mosaicPage.problem}<p class="st-problem">Couldn't read the display boxes: {mosaicPage.problem}</p>{/if}
    {#if st && !st.managed}
      <p class="st-note" data-testid="mosaic-elsewhere">The site's display boxes are run by the site's server. Connect Oriel to that server to change what they show.</p>
    {/if}
    {#if ready && !tiles.length}
      <p class="st-note" data-testid="displays-empty">No display yet. Plug one into this server, or put a display box (a small computer running Vesper Mosaic) behind a projector or TV and add it to the site.</p>
    {/if}

    {#if tiles.length}
      <div class="grid" data-testid="display-grid">
        {#each tiles as t (t.key)}
          {@const isBox = t.kind === "box"}
          {@const s = isBox ? screenStatus(t.screen) : ownStatus(t)}
          {@const pattern = isBox ? t.screen.testPattern : t.outputs.some((o) => o.testPattern)}
          {@const first = isBox ? null : t.outputs[0]}
          {@const url = isBox
            ? t.screen.showing && t.box.reachable
              ? mosaicPage.thumbnail(t.box.machine, t.screen.number)
              : null
            : t.display.connected && first?.state
              ? (pictures[first.screen] ?? null)
              : null}
          {@const inWall = isBox ? wallPlace(t, walls) : null}
          {@const shows = isBox ? feedLabel(t.screen.feed, channels, t.box.viaSite) : ownShows(t)}
          <button
            type="button"
            class="tile"
            class:cur={selKey === t.key}
            aria-pressed={selKey === t.key}
            onclick={() => (selKey = selKey === t.key ? null : t.key)}
            draggable={isBox && !t.box.viaSite}
            ondragstart={(e) => {
              e.dataTransfer?.setData(SCREEN_DRAG, t.key);
              e.dataTransfer?.setData("text/plain", t.key);
            }}
            data-testid={isBox ? "mosaic-tile" : "own-tile"}
          >
            <span class="thumb">
              {#if url && (!isBox || broken[t.key] !== mosaicPage.tick)}
                <img src={url} alt="" onerror={() => isBox && (broken = { ...broken, [t.key]: mosaicPage.tick })} />
              {:else if isBox}
                <span class="none">{t.screen.status === "offline" ? "Offline" : t.screen.showing ? "No picture" : "Nothing shown"}</span>
              {:else}
                <span class="none">{!t.display.connected ? "Nothing plugged in" : first?.state ? "Waiting for picture…" : "Nothing shown"}</span>
              {/if}
              {#if pattern}<span class="tp">TEST</span>{/if}
            </span>
            <span class="info">
              <span class="nm">{isBox ? t.screen.name || `Screen ${t.screen.number}` : t.name}</span>
              <span class="st-meta">{isBox ? `${t.box.name} · screen ${t.screen.number}${t.screen.width ? ` · ${t.screen.width}×${t.screen.height}` : ""}` : ownPlace(t)}</span>
              <span class="feed" title={shows}>{shows}</span>
              {#if inWall}<span class="wall-of" data-testid="mosaic-tile-wall">Wall {inWall}</span>{/if}
              {#if isBox && t.screen.power && !t.screen.power.on}<span class="st-meta" data-testid="mosaic-tile-power">Display off</span>{/if}
              <span title={s.title}><StatusDot status={s.status} label={s.label} /></span>
            </span>
          </button>
        {/each}
      </div>
    {/if}
    {#if notReached.length}
      <p class="st-note" data-testid="mosaic-not-reached" title={notReached.map((b) => b.name).join(", ")}>{notReachedLine(notReached.length)}</p>
    {/if}

    {#if st?.managed}
      <WallsSection tiles={wallTiles(boxScreens)} {channels} {sources} {walls} />
      <PowerSchedule boxes={powerBoxes(st)} />
      <h2 class="st-section">Site logo</h2>
      <div class="st-card" data-testid="mosaic-logo"><div class="logo">
        <span class="logo-preview">
          {#if logoUrl}<img src={logoUrl} alt="The site's logo" />{:else}<span class="none">No logo</span>{/if}
        </span>
        <span class="st-two logo-text">
          <span>What every display box shows when its feed goes (after the fallback delay). Each box keeps a copy, so it shows while this server is down too.</span>
          <span class="st-meta" data-testid="mosaic-logo-note">{logoNote(st)}</span>
          {#if st.logoProblem}<span class="st-problem">{st.logoProblem}</span>{/if}
        </span>
        <input bind:this={logoInput} type="file" accept="image/png,image/jpeg" class="hidden-file" onchange={(e) => { const f = e.currentTarget.files?.[0]; if (f) void mosaicPage.setLogo(f); e.currentTarget.value = ""; }} />
        <Button size="sm" onclick={() => logoInput?.click()}>{st.logo ? "Change…" : "Choose a logo…"}</Button>
        {#if st.logo}<Button size="sm" onclick={() => mosaicPage.removeLogo()}>Remove</Button>{/if}
      </div></div>
    {/if}
  </div>

  {#if sel}
    <aside aria-label="The picked display" data-testid="display-panel">
      {#if sel.kind === "own"}
        <OwnDisplayPanel tile={sel} identifying={$identifying} onpattern={ownPattern} onclose={close} />
      {:else}
        <BoxScreenPanel tile={sel} tiles={boxScreens} {channels} {sources} {walls} logo={!!st?.logo} onclose={close} />
      {/if}
    </aside>
  {/if}
</div>

<style>
  .displays {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
  }
  .main {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 16px 20px 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .main > :global(*),
  aside > :global(*) {
    flex-shrink: 0;
  }
  aside {
    flex: 0 0 380px;
    box-sizing: border-box;
    overflow-y: auto;
    padding: 14px 16px 24px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    border-left: 1px solid var(--line);
    background: var(--surface-panel);
  }
  @media (max-width: 1100px) {
    aside {
      flex-basis: 320px;
    }
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 10px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-panel);
    color: var(--text);
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    font: inherit;
  }
  .tile:hover {
    border-color: var(--line-strong);
  }
  .tile.cur {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
    background: var(--surface-well);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .none {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .tp {
    position: absolute;
    top: 6px;
    left: 6px;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--info, var(--accent));
    color: var(--text-strong);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.06em;
  }
  .info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 10px 10px;
    min-width: 0;
  }
  .nm {
    font-weight: 600;
  }
  .feed {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--text-2);
  }
  .wall-of {
    color: var(--accent);
    font-size: var(--fs-sm);
  }
  .logo {
    display: flex;
    flex-direction: row;
    align-items: center;
    text-align: left;
    gap: 14px;
    flex-wrap: wrap;
  }
  .logo-text {
    flex: 1 1 320px;
    min-width: 0;
  }
  .logo-preview {
    width: 160px;
    aspect-ratio: 16 / 9;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--surface-well);
    border-radius: var(--r);
    overflow: hidden;
  }
  .logo-preview img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
  .hidden-file {
    display: none;
  }
</style>
