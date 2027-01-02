<script lang="ts">
  // The Signage page (docs/SIGNAGE-PLAN.md): the site's signage channels, rendered by the site's
  // server, each a screen of it with an IDN output named after it (the display boxes' screens
  // follow it like any source). Channels | Playlists | Feeds & weather in the toolbar. Channels:
  // the list with a live thumbnail and health, and beside it the selected channel: its picture
  // large with what plays now and next, its layout, default playlist, ticker and week calendar (SignageCalendar). The playlists
  // (SignagePlaylists) and the feeds and settings (SignageFeeds) stay mounted while another tab
  // shows, so an unsaved draft isn't lost. Override, on every tab: an urgent message on all or
  // chosen channels at once, confirmed first, cleared here.
  import { onDestroy, onMount, untrack } from "svelte";
  import Siren from "lucide-svelte/icons/siren";
  import type { SignageChannel, SignageLayout, SignageOverrideStyle } from "$protocol";
  import { Button, Dialog, Segmented, Select, StatusDot, ICON_SIZE, ICON_STROKE } from "@vesper/ui";
  import PageFrame from "../PageFrame.svelte";
  import "@vesper/ui/cards.css";
  import { signagePage } from "../../state/signage.svelte";
  import { LAYOUTS, channelStatus, layoutZones, nowLabel, playlistColor } from "./signage";
  import SignageCalendar from "./SignageCalendar.svelte";
  import SignagePlaylists from "./SignagePlaylists.svelte";
  import SignageFeeds from "./SignageFeeds.svelte";

  onMount(() => signagePage.open());
  onDestroy(() => signagePage.close());

  let st = $derived(signagePage.state);
  let channels = $derived(st?.channels ?? []);
  let playlists = $derived(st?.playlists ?? []);
  let feeds = $derived(st?.feeds ?? []);
  type Tab = "channels" | "playlists" | "feeds";
  const TABS: { value: Tab; label: string }[] = [
    { value: "channels", label: "Channels" },
    { value: "playlists", label: "Playlists" },
    { value: "feeds", label: "Feeds & weather" },
  ];
  let tab = $state<Tab>("channels");
  let selId = $state<string | null>(null);
  let sel = $derived(channels.find((c) => c.id === selId) ?? channels[0] ?? null);
  let broken = $state<Record<string, number>>({});

  let newName = $state("");
  async function create() {
    if (!newName.trim()) return;
    const c = await signagePage.createChannel(newName.trim());
    if (c) {
      newName = "";
      selId = c.id;
    }
  }

  let rename = $state("");
  let ticker = $state("");
  // The drafts start from the selected channel and follow the server's value only while not
  // being edited: the 4 s poll never wipes what the admin is typing (H10-2).
  let draftFor: string | null = null;
  let seenName = "";
  let seenTicker = "";
  $effect(() => {
    const id = sel?.id ?? null;
    const name = sel?.name ?? "";
    const tick = sel?.ticker ?? "";
    untrack(() => {
      if (id !== draftFor) {
        draftFor = id;
        rename = name;
        ticker = tick;
      } else {
        if (name !== seenName && rename === seenName) rename = name;
        if (tick !== seenTicker && ticker === seenTicker) ticker = tick;
      }
      seenName = name;
      seenTicker = tick;
    });
  });
  let confirmDelete = $state(false);

  // The override dialog.
  let overOpen = $state(false);
  let overText = $state("");
  let overStyle = $state<SignageOverrideStyle>("urgent");
  let overAll = $state(true);
  let overChosen = $state<string[]>([]);
  let overFor = $state("0");
  let overConfirm = $state(false);
  const DURATIONS = [
    { value: "0", label: "Until cleared" },
    { value: "300", label: "5 minutes" },
    { value: "900", label: "15 minutes" },
    { value: "3600", label: "1 hour" },
  ];
  function openOverride() {
    overText = "";
    overStyle = "urgent";
    overAll = true;
    overChosen = [];
    overFor = "0";
    overConfirm = false;
    overOpen = true;
  }
  async function pushOverride() {
    const seconds = Number(overFor);
    const r = await signagePage.pushOverride({ text: overText.trim(), style: overStyle, channels: overAll ? [] : overChosen, ...(seconds ? { seconds } : {}) });
    if (r) overOpen = false;
  }
  let over = $derived(st?.override ?? null);
  let overNames = $derived(over ? (over.channels.length ? over.channels.map((id) => channels.find((c) => c.id === id)?.name ?? "a deleted channel").join(", ") : "every channel") : "");
  const playlistChoices = $derived([{ value: "", label: "Nothing (zones only)" }, ...playlists.map((p) => ({ value: p.id, label: p.name }))]);
  const feedChoices = $derived([{ value: "", label: "No feed" }, ...feeds.map((f) => ({ value: f.id, label: f.name }))]);
</script>

{#snippet picture(c: SignageChannel)}
  {@const url = signagePage.thumbnail(c.source)}
  {#if url && broken[c.id] !== signagePage.tick}
    <img src={url} alt="" loading="lazy" onerror={() => (broken = { ...broken, [c.id]: signagePage.tick })} />
  {:else}
    <span class="none">No picture yet</span>
  {/if}
  {#if c.now?.overridden}<span class="ov">OVERRIDE</span>{/if}
{/snippet}

<PageFrame page="signage">
  {#snippet controls()}
    <Segmented options={TABS} value={tab} label="Part of the Signage page" onchange={(v) => (tab = v)} />
    <span class="counts">{channels.length} channel{channels.length === 1 ? "" : "s"} · {playlists.length} playlist{playlists.length === 1 ? "" : "s"} · {feeds.length} feed{feeds.length === 1 ? "" : "s"}</span>
    <span class="grow"></span>
    <Button size="sm" variant="danger" icon={Siren} onclick={openOverride} disabled={!channels.length || !st?.managed} data-testid="signage-override">Override…</Button>
  {/snippet}
  <div class="signage st-page">
    {#if signagePage.problem || (st && !st.managed) || over}
      <div class="notes">
        {#if signagePage.problem}<p class="st-problem">Couldn't read the signage: {signagePage.problem}</p>{/if}
        {#if st && !st.managed}
          <p class="st-note" data-testid="signage-elsewhere">The site's signage runs on the site's server. Connect Oriel to that server to change it.</p>
        {/if}
        {#if over}
          <div class="override" role="status" data-testid="signage-override-on">
            <Siren size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
            <span class="st-grow"><b>Override showing</b> on {overNames}: “{over.text}”{over.until ? ` · until ${new Date(over.until).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : ""}</span>
            <Button size="sm" onclick={() => signagePage.clearOverride()} data-testid="signage-override-clear">Clear override</Button>
          </div>
        {/if}
      </div>
    {/if}

    <div class="channels-tab" class:hidden={tab !== "channels"}>
      <div class="list">
        {#if st?.managed}
          <div class="st-row newch">
            <input type="text" placeholder="New channel name" bind:value={newName} onkeydown={(e) => e.key === "Enter" && create()} aria-label="New channel name" data-testid="signage-new-name" />
            <Button size="sm" variant="primary" onclick={create} disabled={!newName.trim()}>New channel</Button>
          </div>
        {/if}
        {#if signagePage.loaded && st?.managed && channels.length === 0}
          <p class="st-note" data-testid="signage-empty">
            No signage channel yet. A channel ("Lobby") is a picture this server makes from a schedule of playlists, with a clock, a countdown, the weather and a ticker around it, sent on the network as an IDN source named after it. Then choose it for a display in Screens ▸ Displays.
          </p>
        {/if}
        {#if channels.length}
          <div class="channels" data-testid="signage-channels">
            {#each channels as c (c.id)}
              {@const s = channelStatus(c.now)}
              <button type="button" class="chan" class:cur={sel?.id === c.id} aria-pressed={sel?.id === c.id} onclick={() => (selId = c.id)} data-testid="signage-channel">
                <span class="thumb">
                  {@render picture(c)}
                </span>
                <span class="info">
                  <span class="nm">{c.name}</span>
                  <span class="line">Now: {c.now?.item ?? "—"}</span>
                  <span title={s.label}><StatusDot status={s.status} label={s.label} /></span>
                </span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
      <div class="detail">
        {#if sel}
          {@const s = channelStatus(sel.now)}
          <div class="st-card hero" data-testid="signage-detail">
            <span class="thumb">{@render picture(sel)}</span>
            <div class="about">
              <div class="st-row top">
                <h2>{sel.name}</h2>
                <span class="st-grow"></span>
                {#if confirmDelete}
                  <span>Delete {sel.name}, its screen and output?</span>
                  <Button size="sm" variant="danger" onclick={async () => { confirmDelete = false; if (sel) await signagePage.deleteChannel(sel.id); }}>Delete</Button>
                  <Button size="sm" onclick={() => (confirmDelete = false)}>Keep</Button>
                {:else}
                  <Button size="sm" onclick={() => (confirmDelete = true)}>Delete…</Button>
                {/if}
              </div>
              <StatusDot status={s.status} label={s.label} />
              <div class="turns">
                <div class="turn on">
                  <span class="k">Now</span>
                  <span class="v">{sel.now?.item ?? "—"}</span>
                  <span class="st-meta pl"><i style:background={playlistColor(sel.now?.playlist ?? undefined, playlists)}></i>{nowLabel(sel, playlists)}</span>
                </div>
                <div class="turn">
                  <span class="k">Next</span>
                  <span class="v">{sel.now?.next ?? "—"}</span>
                </div>
              </div>
              <span class="st-meta src">screen “Signage: {sel.name}” · IDN source {sel.source || "starting"}</span>
            </div>
          </div>
          <div class="st-card">
            <div class="look">
              <div class="fields">
                <label>Name<input type="text" bind:value={rename} onchange={() => sel && rename.trim() && rename.trim() !== sel.name && signagePage.putChannel(sel.id, { name: rename.trim() })} /></label>
                <label>Default playlist<Select label="Default playlist" options={playlistChoices} value={sel.defaultPlaylist ?? ""} onchange={(v) => sel && signagePage.putChannel(sel.id, { defaultPlaylist: v })} data-testid="signage-default" /></label>
                <label>Ticker<input type="text" bind:value={ticker} placeholder="Text that scrolls along the bottom" onchange={() => sel && signagePage.putChannel(sel.id, { ticker })} /></label>
                <label>Ticker feed<Select label="Ticker feed" options={feedChoices} value={sel.tickerFeed ?? ""} onchange={(v) => sel && signagePage.putChannel(sel.id, { tickerFeed: v })} /></label>
              </div>
              <div class="layouts" role="radiogroup" aria-label="Zone layout" data-testid="signage-layouts">
                {#each LAYOUTS as l (l.value)}
                  {@const z = layoutZones(l.value)}
                  <button type="button" role="radio" aria-checked={sel.layout === l.value} class="layout" class:cur={sel.layout === l.value} onclick={() => sel && signagePage.putChannel(sel.id, { layout: l.value as SignageLayout })}>
                    <span class="pic">
                      <span class="z main" style:left="{z.main[0]}%" style:top="{z.main[1]}%" style:width="{z.main[2]}%" style:height="{z.main[3]}%"></span>
                      {#if z.sidebar}<span class="z side" style:left="{z.sidebar[0]}%" style:top="{z.sidebar[1]}%" style:width="{z.sidebar[2]}%" style:height="{z.sidebar[3]}%"></span>{/if}
                      {#if z.ticker}<span class="z tick" style:left="{z.ticker[0]}%" style:top="{z.ticker[1]}%" style:width="{z.ticker[2]}%" style:height="{z.ticker[3]}%"></span>{/if}
                    </span>
                    <span class="st-meta">{l.label}</span>
                  </button>
                {/each}
              </div>
            </div>
          </div>
          <div class="st-card"><SignageCalendar channel={sel} {playlists} /></div>
        {/if}
      </div>
    </div>
    {#if st?.managed}
      <div class="scroll" class:hidden={tab !== "playlists"}><SignagePlaylists {playlists} {feeds} /></div>
      <div class="scroll" class:hidden={tab !== "feeds"}><SignageFeeds {feeds} settings={st.settings} weather={st.weather ?? null} status={st.weatherStatus} /></div>
    {/if}
  </div>
</PageFrame>

{#if overOpen}
  <Dialog title="Override signage" onclose={() => (overOpen = false)} width={520}>
    <div class="ovform" data-testid="signage-override-dialog">
      <label>Message<textarea rows="3" bind:value={overText} placeholder="Please leave the building by the nearest exit" maxlength="500"></textarea></label>
      <div class="st-row"><span class="lbl">Look</span><Segmented label="Look" options={[{ value: "urgent", label: "Urgent (red)" }, { value: "info", label: "Notice (blue)" }]} value={overStyle} onchange={(v) => (overStyle = v as SignageOverrideStyle)} /></div>
      <div class="st-row">
        <span class="lbl">Channels</span>
        <label class="chk"><input type="checkbox" bind:checked={overAll} /> All channels</label>
        {#if !overAll}
          {#each channels as c (c.id)}
            <label class="chk"><input type="checkbox" checked={overChosen.includes(c.id)} onchange={(e) => (overChosen = e.currentTarget.checked ? [...overChosen, c.id] : overChosen.filter((x) => x !== c.id))} /> {c.name}</label>
          {/each}
        {/if}
      </div>
      <div class="st-row"><span class="lbl">For</span><Select label="How long" options={DURATIONS} bind:value={overFor} /></div>
      {#if overConfirm}
        <p class="st-problem">This replaces what {overAll ? "every channel" : "the chosen channels"} show{overAll ? "s" : ""} at once. Show it?</p>
      {/if}
    </div>
    {#snippet footer()}
      <Button onclick={() => (overOpen = false)}>Cancel</Button>
      {#if overConfirm}
        <Button variant="danger" onclick={pushOverride} data-testid="signage-override-go">Show it now</Button>
      {:else}
        <Button variant="danger" onclick={() => (overConfirm = true)} disabled={!overText.trim() || (!overAll && !overChosen.length)}>Override…</Button>
      {/if}
    {/snippet}
  </Dialog>
{/if}

<style>
  .counts {
    color: var(--text-label);
    white-space: nowrap;
  }
  .grow {
    flex: 1 1 20px;
  }
  .signage {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .notes {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 20px 0;
  }
  .channels-tab {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .list {
    flex: 0 0 300px;
    box-sizing: border-box;
    overflow-y: auto;
    padding: 16px 12px 24px 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .detail,
  .scroll {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 16px 20px 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .detail {
    padding-left: 8px;
  }
  .list > :global(*),
  .detail > :global(*),
  .scroll > :global(*) {
    flex-shrink: 0;
  }
  .channels-tab.hidden,
  .scroll.hidden {
    display: none;
  }
  @media (max-width: 1100px) {
    .list {
      flex-basis: 240px;
    }
  }
  .override {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--danger-bg);
    color: var(--text-strong);
  }
  .channels {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .chan {
    display: flex;
    flex-direction: column;
    flex: none;
    gap: 0;
    padding: 0;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-popover);
    background: var(--surface-card);
    box-shadow: var(--shadow-card);
    color: inherit;
    text-align: left;
    cursor: pointer;
    min-width: 0;
    overflow: hidden;
  }
  .chan:hover {
    border-color: var(--line-hover);
  }
  /* The page's cards stand off its darker ground. */
  .signage {
    background: var(--surface-backdrop);
  }
  .signage :global(.st-card) {
    gap: 12px;
    padding: 16px 18px;
    border-color: var(--line-strong);
    border-radius: var(--r-dialog);
    background: var(--surface-card);
    box-shadow: var(--shadow-card);
  }
  .signage :global(.st-card h2) {
    font-size: 15px;
  }
  .signage :global(.st-card input:not([type="checkbox"])),
  .signage :global(.st-card select) {
    background-color: var(--surface-app);
    box-shadow: var(--shadow-well);
  }
  .signage :global(.st-table-wrap) {
    background: var(--surface-app);
    border-color: var(--line-strong);
  }
  .signage :global(table.st th) {
    background: transparent;
  }
  .chan.cur {
    border-color: var(--accent-ring);
    box-shadow:
      0 0 0 1px var(--accent-ring),
      0 0 22px -4px var(--accent),
      var(--shadow-card);
  }
  .hero.hero {
    flex-direction: row;
    gap: 20px;
    padding: 14px;
  }
  .hero > .thumb {
    flex: 0 1 40%;
    max-width: 420px;
    align-self: flex-start;
    border-radius: var(--r-card);
    box-shadow:
      0 0 0 1px var(--line-strong),
      0 14px 34px -6px rgba(0, 0, 0, 0.8);
  }
  .about {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .about .top :global(h2) {
    font-size: 24px;
    line-height: 1.15;
  }
  .turns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 10px;
  }
  .turn {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-app);
    box-shadow: var(--shadow-well);
  }
  .turn.on {
    box-shadow:
      inset 3px 0 0 var(--ok),
      var(--shadow-well);
  }
  .k {
    color: var(--text-label);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .v {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .pl {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .pl i {
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: 3px;
  }
  .src {
    margin-top: auto;
  }
  @media (max-width: 1100px) {
    .hero.hero {
      flex-direction: column;
    }
    .hero > .thumb {
      flex: none;
      width: 100%;
    }
  }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
    background: #000;
    overflow: hidden;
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
  .ov {
    position: absolute;
    top: 6px;
    left: 6px;
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--danger-bg);
    color: #fff;
    font-size: 10.5px;
    font-weight: 800;
    letter-spacing: 0.06em;
  }
  .info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 9px 10px 10px;
  }
  .nm {
    font-size: 15px;
    font-weight: 700;
  }
  .info > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .newch input {
    flex: 1;
    min-width: 0;
  }
  .newch {
    flex-wrap: nowrap;
  }
  /* The fields beside the layouts, so the schedule starts high on the page. */
  .look {
    display: flex;
    flex-wrap: wrap;
    gap: 14px 24px;
  }
  .fields {
    flex: 1 1 380px;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(150px, 0.6fr);
    align-content: space-between;
    gap: 10px 14px;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .fields label :global(input),
  .fields label :global(select) {
    width: 100%;
    box-sizing: border-box;
  }
  .layouts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .layout {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 9px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-card);
    background: var(--surface-app);
    color: inherit;
    cursor: pointer;
  }
  .layout:hover {
    border-color: var(--line-hover);
  }
  .layout.cur {
    border-color: var(--accent);
    background: var(--accent-sel);
  }
  .pic {
    position: relative;
    width: 96px;
    height: 54px;
    border-radius: 4px;
    overflow: hidden;
    background: #000;
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.5);
  }
  .z {
    position: absolute;
    box-sizing: border-box;
    border: 1px solid var(--surface-panel);
  }
  .z.main {
    background: linear-gradient(135deg, #8a79f2, #5243b4);
  }
  .z.side {
    background: #5b6070;
  }
  .z.tick {
    background: #e0a43a;
  }
  .ovform {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .ovform label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ovform label.chk {
    flex-direction: row;
    align-items: center;
    gap: 6px;
  }
  .ovform textarea {
    font: inherit;
    font-size: 15px;
  }
  .lbl {
    min-width: 70px;
    color: var(--text-label);
  }
</style>
