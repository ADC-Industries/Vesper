<script lang="ts">
  // The Screens page: Screens | Displays | Channels | Looks in the toolbar and the live look's
  // name. Screens (ConfigureScreens: what this server renders and sends) stages its changes, and
  // only there the toolbar has Revert / Apply; on the other tabs a change is live or saved where
  // it is made, and the toolbar says so. The Screens tab stays mounted while another shows, so
  // switching tabs never loses unapplied changes: a line there leads back to them. Channels needs
  // the server's display boxes (`mosaic`); Displays shows this server's own without them.
  import { untrack } from "svelte";
  import type { Connection } from "@vesper/client";
  import PageFrame from "../PageFrame.svelte";
  import { Button, Segmented } from "@vesper/ui";
  import { session } from "../../state/session.svelte";
  import { screensState } from "../../state/screens.svelte";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { siteState } from "../../state/site.svelte";
  import { useLive } from "../../live";
  import { screensTab, screensTabs } from "./tabs";
  import ChannelsTab from "./ChannelsTab.svelte";
  import ConfigureScreens from "./ConfigureScreens.svelte";
  import DisplaysTab from "./DisplaysTab.svelte";
  import LooksView from "./LooksView.svelte";
  import "@vesper/ui/cards.css";

  let { conn }: { conn: Connection } = $props();

  const live = useLive();
  const activeLook = live.activeLook;

  let lookName = $derived($activeLook === null ? "Every layer" : (session.looks.find((l) => l.id === $activeLook)?.name ?? "Look"));
  let ed = $derived(screensState.editor);
  let tabs = $derived(screensTabs(siteState.has("mosaic")));
  let tab = $derived(screensTab(screensState.tab, siteState.has("mosaic")));
  let atOnce = $derived(tab === "displays" || tab === "channels");

  // The displays are read while Displays or Channels shows.
  $effect(() => {
    if (!atOnce) return;
    untrack(() => mosaicPage.open());
    return () => mosaicPage.close();
  });
</script>

<PageFrame page="screens">
  {#snippet controls()}
    <Segmented options={tabs} value={tab} label="Part of the Screens page" onchange={(v) => (screensState.tab = v)} />
    <span class="live">Live look: <b>{lookName}</b></span>
    <span class="grow"></span>
    {#if tab === "screens" && ed}
      {#if ed.dirty}<span class="unsaved" role="status" data-testid="unsaved-indicator"><span class="dot"></span>Changes not applied</span>{/if}
      <Button size="sm" onclick={() => ed.revert()} disabled={!ed.dirty || ed.busy} title={ed.dirty ? "Throw away the changes on this screen" : "No changes to revert"} data-testid="revert-btn">Revert</Button>
      <Button size="sm" variant="primary" onclick={() => void ed.apply()} disabled={!ed.dirty || ed.busy} title={ed.dirty ? "Save and apply live" : "No changes to apply"} data-testid="apply-btn">
        {ed.busy ? "Applying…" : "Apply"}
      </Button>
    {:else}
      {#if ed?.dirty}
        <button type="button" class="unsaved back" onclick={() => (screensState.tab = "screens")} data-testid="unsaved-elsewhere"><span class="dot"></span>Changes not applied on Screens</button>
      {/if}
      {#if atOnce}<span class="live" data-testid="live-at-once">Nothing here waits for Apply</span>{/if}
    {/if}
  {/snippet}
  <div class="tab" class:hidden={tab !== "screens"}><ConfigureScreens /></div>
  {#if tab === "displays"}<DisplaysTab {conn} />
  {:else if tab === "channels"}<ChannelsTab />
  {:else if tab === "looks"}<LooksView />{/if}
</PageFrame>

<style>
  .live {
    color: var(--text-label);
    white-space: nowrap;
  }
  .live b {
    color: var(--text);
    font-weight: 600;
  }
  .grow {
    flex: 1 1 20px;
  }
  .unsaved {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--accent-link);
    font-size: 12.5px;
    white-space: nowrap;
  }
  .back {
    padding: 0;
    border: 0;
    background: none;
    cursor: pointer;
  }
  .back:hover {
    text-decoration: underline;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent-ring);
  }
  .tab {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
  }
  .tab.hidden {
    display: none;
  }
</style>
