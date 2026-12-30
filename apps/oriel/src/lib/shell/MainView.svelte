<script lang="ts">
  // The main window once connected: the header, the connection banners, the current page
  // (shell.page / shell.mode, mirrored in the URL hash), dialogs and toasts. Every keydown goes
  // through the shortcut table (keyboard.ts).
  import { onMount, setContext } from "svelte";
  import type { Connection } from "@vesper/client";
  import { session } from "../state/session.svelte";
  import { shell } from "../state/shell.svelte";
  import { createLive, LIVE_KEY } from "../live";
  import { isTauri } from "../tauri";
  import { keyAction } from "./keyboard";
  import { editTargets } from "./editTargets.svelte";
  import Header from "./Header.svelte";
  import Banners from "./Banners.svelte";
  import Toasts from "./Toasts.svelte";
  import ShortcutHelp from "./ShortcutHelp.svelte";
  import LivePanel from "./LivePanel.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import DiagnosticsPanel from "../components/DiagnosticsPanel.svelte";
  import AboutDialog from "../components/AboutDialog.svelte";
  import SlidesImportDialog from "../components/SlidesImportDialog.svelte";
  import PackageDialog from "../components/PackageDialog.svelte";
  import PlaylistSettingsDialog from "../components/PlaylistSettingsDialog.svelte";
  import ReadyCheckDialog from "../components/ReadyCheckDialog.svelte";
  import SendToDialog from "../components/SendToDialog.svelte";
  import OpenFromDialog from "../components/OpenFromDialog.svelte";
  import PpImportDialog from "../components/PpImportDialog.svelte";
  import VersionHistoryDialog from "../components/VersionHistoryDialog.svelte";
  import TranscriptDialog from "@vesper/ui/TranscriptDialog.svelte";
  import { transcripts } from "../state/transcripts.svelte";
  import ExportDialog from "../components/ExportDialog.svelte";
  import UnlockDialog from "@vesper/ui/UnlockDialog.svelte";
  import { sitePage } from "../state/site.svelte";
  import ContextMenu from "../components/ContextMenu.svelte";
  import ChunkError from "../components/ChunkError.svelte";
  import PromptDialog from "../components/PromptDialog.svelte";
  import DeleteDialog from "../components/DeleteDialog.svelte";
  import MessageDialog from "../pages/show/MessageDialog.svelte";
  import ChordProDialog from "../components/ChordProDialog.svelte";
  import SongSelectDialog from "../components/SongSelectDialog.svelte";
  import SongSelectDownloadNotice from "../components/SongSelectDownloadNotice.svelte";
  import { songSelectWatch } from "../state/songselectWatch.svelte";
  import { controllers } from "../state/controllers.svelte";
  import { liveUses } from "../state/liveUses.svelte";
  import ShowPage from "../pages/show/ShowPage.svelte";
  // The slide editor (canvas, inspector panels, transitions) loads on first use too; the
  // Library's song editing shares its chunk.
  const editPage = () => import("../pages/editor/EditPage.svelte");
  import ReflowPage from "../pages/reflow/ReflowPage.svelte";
  // The Bible page loads on first use (its own chunk).
  const biblePage = () => import("../pages/bible/BiblePage.svelte");
  import LibraryPage from "../pages/library/LibraryPage.svelte";
  import TimersPage from "../pages/timers/TimersPage.svelte";
  import ScreensPage from "../pages/screens/ScreensPage.svelte";
  // The Signage page loads on first use too.
  const signagePageModule = () => import("../pages/signage/SignagePage.svelte");
  import SettingsPage from "../pages/settings/SettingsPage.svelte";

  let { conn }: { conn: Connection } = $props();

  // svelte-ignore state_referenced_locally
  const live = createLive(conn);
  setContext(LIVE_KEY, live);
  // svelte-ignore state_referenced_locally
  const status = conn.status;
  const desktop = isTauri();

  onMount(() => {
    songSelectWatch.start();
    controllers.start();
    const stopEdit = editTargets.install();
    const stopRouting = shell.initRouting();
    const stopUses = liveUses.start(conn);
    return () => {
      stopUses();
      stopEdit();
      stopRouting?.();
    };
  });

  function onKeydown(e: KeyboardEvent) {
    if (shell.menuOpen) return;
    // Cut / Copy / Paste / Duplicate / Delete / Select All on the focused view (the Edit menu's
    // dispatcher; a text field keeps these keys).
    if (!shell.dialogOpen && editTargets.key(e)) return;
    const action = keyAction(e, {
      dialogOpen: shell.dialogOpen,
      editing: shell.route === "edit" || shell.pageEditing,
      noShowKeys: shell.page === "screens",
      desktop,
    });
    if (!action) return;
    e.preventDefault();
    switch (action.kind) {
      case "closeDialog":
        shell.closeDialogs();
        break;
      case "help":
        shell.showHelp = !shell.showHelp;
        break;
      case "app":
        shell.appAction(action.id);
        break;
      case "command":
        void session.run(action.command);
        break;
    }
  }

  // After a mouse click, buttons and sliders give focus back to the page. Otherwise the
  // next Space would press the focused button again (re-triggering a slide or a clear)
  // instead of advancing, and arrows would move a slider. Keyboard users keep focus.
  function releaseFocus(e: Event) {
    const el = (e.target as HTMLElement | null)?.closest?.("button, input[type=range]");
    if (!el || !(el instanceof HTMLElement)) return;
    if (e instanceof MouseEvent && e.detail === 0) return;
    queueMicrotask(() => el.blur());
  }
</script>

<svelte:window onkeydown={onKeydown} onclickcapture={releaseFocus} />

<div class="shell" class:offline={$status.phase !== "online"}>
  <Header {conn} />
  <Banners {conn} />
  <main class="workspace">
    {#if shell.page === "show"}
      {#if shell.mode === "edit"}
        {#await editPage() then m}<m.default {conn} />{:catch e}<ChunkError error={e} what="The editor" />{/await}
      {:else if shell.mode === "reflow"}
        <ReflowPage {conn} />
      {:else}
        <ShowPage {conn} />
      {/if}
    {:else if shell.page === "bible"}
      {#await biblePage() then m}<m.default />{:catch e}<ChunkError error={e} what="The Bible page" />{/await}
    {:else if shell.page === "library"}
      <LibraryPage {conn} />
    {:else if shell.page === "timers"}
      <TimersPage {conn} />
    {:else if shell.page === "screens"}
      <ScreensPage {conn} />
    {:else if shell.page === "signage"}
      {#await signagePageModule() then m}<m.default />{:catch e}<ChunkError error={e} what="The Signage page" />{/await}
    {:else if shell.page === "settings"}
      <SettingsPage />
    {/if}
  </main>
  <Toasts {conn} />
  <SongSelectDownloadNotice />
  {#if shell.showHelp}<ShortcutHelp />{/if}
  {#if shell.showDiagnostics}<DiagnosticsPanel {conn} />{/if}
  {#if shell.showLive}
    <Dialog title="Live output" onclose={() => (shell.showLive = false)} width={500}><LivePanel {conn} /></Dialog>
  {/if}
  {#if shell.showAbout}<AboutDialog />{/if}
  {#if shell.showSlidesImport}<SlidesImportDialog />{/if}
  {#if shell.showPackages}<PackageDialog />{/if}
  {#if shell.playlistSettings}<PlaylistSettingsDialog />{/if}
  {#if shell.readyCheck}{#key shell.readyCheck}<ReadyCheckDialog {conn} playlist={shell.readyCheck} />{/key}{/if}
  {#if shell.showSendTo}<SendToDialog />{/if}
  {#if shell.showOpenFrom}<OpenFromDialog />{/if}
  {#if shell.showPpImport}<PpImportDialog />{/if}
  {#if shell.showVersions}<VersionHistoryDialog />{/if}
  {#if shell.showTranscript && transcripts.sound}
    {@const s = transcripts.sound}
    <TranscriptDialog item={s.item} title={s.name} src={s.src} watch={transcripts.watch} onclose={() => (shell.showTranscript = false)} />
  {/if}
  {#if shell.exportDialog}{#key shell.exportDialog}<ExportDialog kind={shell.exportDialog} />{/key}{/if}
  {#if sitePage.ask}<UnlockDialog ask={sitePage.ask} onreply={(v) => sitePage.reply(v)} />{/if}
  {#if shell.messageEditor}{#key shell.messageEditor}<MessageDialog />{/key}{/if}
  {#if shell.chordPro}{#key shell.chordPro}<ChordProDialog />{/key}{/if}
  {#if shell.songSelect}{#key shell.songSelect}<SongSelectDialog />{/key}{/if}
  {#if shell.prompt}{#key shell.prompt}<PromptDialog />{/key}{/if}
  {#if shell.deleteAsk}{#key shell.deleteAsk}<DeleteDialog />{/key}{/if}
  {#if shell.contextMenu}{#key shell.contextMenu}<ContextMenu x={shell.contextMenu.x} y={shell.contextMenu.y} items={shell.contextMenu.items} />{/key}{/if}
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-width: 1180px;
    min-height: 600px;
    background: var(--surface-app);
  }
  /* While offline the live controls can't do anything: dim them so nobody trusts them. */
  .shell.offline :global(.strip),
  .shell.offline :global(.clear-all),
  .shell.offline :global(.slides .scroll),
  .shell.offline :global(.bin .scroll) {
    opacity: 0.45;
    pointer-events: none;
    filter: grayscale(0.6);
  }
  .workspace {
    flex: 1;
    min-height: 0;
    position: relative;
  }
</style>
