<script lang="ts">
  // The header from the owner's design (CantorConsoleB): the mark and the program's name
  // ("Cantor | Live"), Console / Routing / Phones / Recordings / Tracks / Config, the server's name,
  // the Marker button (while it records) and the Record button (the time running while it records), the Snapshot menu and the connection
  // badge (click: disconnect), and the window's title ("Cantor | Live — <server>").
  import Segmented from "@vesper/ui/Segmented.svelte";
  import StatusDot from "@vesper/ui/StatusDot.svelte";
  import { isTauri } from "@vesper/client";
  import { session } from "./session.svelte";
  import { APP_FULL_NAME, APP_NAME } from "./config";
  import { PAGES, connectionBadge, windowTitle, type PageId } from "./logic";
  import Mark from "./Mark.svelte";
  import SnapshotMenu from "./SnapshotMenu.svelte";
  import RecordButton from "./recordings/RecordButton.svelte";
  import MarkerButton from "./recordings/MarkerButton.svelte";

  let { showPages }: { showPages: boolean } = $props();

  const pages = PAGES.map((p) => ({ value: p.id, label: p.label, title: p.title }));
  let badge = $derived(connectionBadge(session.phase));

  // The window's title follows the server (back to the app's name when the view goes).
  $effect(() => {
    setTitle(windowTitle(APP_FULL_NAME, session.server?.name));
    return () => setTitle(APP_FULL_NAME);
  });

  function setTitle(title: string) {
    document.title = title;
    if (isTauri())
      void import("@tauri-apps/api/window")
        .then(({ getCurrentWindow }) => getCurrentWindow().setTitle(title))
        .catch(() => {});
  }
</script>

<header class="topbar">
  <span class="brand"><Mark size={20} /><span class="name">{APP_NAME}</span></span>
  {#if showPages}
    <Segmented label="Pages" options={pages} value={session.page} onchange={(p: PageId) => session.go(p)} />
  {/if}
  <span class="server" title="The Vesper server">{session.server?.name ?? ""}</span>
  <div class="spacer"></div>
  {#if showPages}
    {#if session.deskView}<MarkerButton /><RecordButton />{/if}
    <SnapshotMenu />
  {/if}
  <button
    class="badge"
    class:down={badge.status !== "ok"}
    title="Disconnect and choose another server"
    aria-label={`${session.server?.name ?? "Vesper server"}: ${badge.text}. Disconnect`}
    onclick={() => session.disconnect()}
    data-testid="connection"
  >
    <StatusDot status={badge.status} pulse={badge.status === "warn"} />{badge.text}
  </button>
</header>

<style>
  .topbar {
    position: relative;
    z-index: 50;
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    /* The same height with or without the page buttons (Cantor off, not allowed). */
    min-height: 53px;
    box-sizing: border-box;
    padding: 8px 12px;
    background: var(--surface-panel);
    border-bottom: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-right: 8px;
  }
  .name {
    font-weight: 700;
    font-size: 15px;
    letter-spacing: 0.02em;
  }
  .server {
    color: var(--text-label);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .spacer {
    flex: 1 1 20px;
  }
  .badge {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border-radius: var(--r-pill);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text-2);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .badge:hover {
    border-color: var(--line-hover);
  }
  .badge.down {
    color: var(--text);
  }
</style>
