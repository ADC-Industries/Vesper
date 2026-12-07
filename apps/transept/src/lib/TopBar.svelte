<script lang="ts">
  // The top bar from the owner's canvas (TranseptMain), in Oriel's header style: the Transept
  // mark, Switcher / Library / Config, the program's format, the server's name and the
  // connection badge (with Disconnect). The format opens the format dialog (TranseptFormat):
  // admins change it there, operators read it. ON AIR / REC chips while live or recording
  // (from the streams status; click: Config ▸ Streaming / Recording), and the window's title
  // ("Vesper Transept — <server>", "· ON AIR" while live).
  import Monitor from "lucide-svelte/icons/monitor";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import StatusDot from "@vesper/ui/StatusDot.svelte";
  import { isTauri } from "@vesper/client";
  import { session } from "./session.svelte";
  import { streams } from "./streams.svelte";
  import { unsaved } from "./unsaved.svelte";
  import { APP_FULL_NAME } from "./config";
  import { airChip, recChip, windowTitle } from "./topbar";
  import { PAGES, connectionBadge, formatChip, type PageId } from "./logic";
  import Mark from "./Mark.svelte";
  import FormatDialog from "./FormatDialog.svelte";

  let { showPages }: { showPages: boolean } = $props();

  const pages = PAGES.map((p) => ({ value: p.id, label: p.label, title: p.title }));
  let badge = $derived(connectionBadge(session.phase));
  let format = $derived(formatChip(session.transept));
  let formatOpen = $state(false);
  let air = $derived(airChip(streams.status));
  let rec = $derived(recChip(streams.status));
  let onAir = $derived(air !== null);

  // The window's title follows the server and whether it's on air (back to the app's name when the view goes).
  $effect(() => {
    setTitle(windowTitle(session.server?.name, onAir));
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
  <span class="brand"><Mark size={20} /><span class="name">Transept</span></span>
  {#if showPages}
    <Segmented label="Pages" options={pages} value={session.page} onchange={(p: PageId) => session.go(p)} />
    {#if format}
      <button class="format" title={session.role === "admin" ? format.title : "The program's format (a site admin changes it)"} aria-haspopup="dialog" onclick={() => (formatOpen = true)} data-testid="format-chip">
        <Monitor size={16} strokeWidth={1.8} aria-hidden="true" />{format.text}
      </button>
    {/if}
  {/if}
  <span class="server" title="The Vesper server">{session.server?.name ?? ""}</span>
  <div class="spacer"></div>
  {#if showPages && air}
    <button class="chip air" class:warn={air.tone === "warn"} title={air.title} onclick={() => session.openConfig("streaming")} data-testid="air-chip">
      <span class="dot" aria-hidden="true"></span>{air.text}
    </button>
  {/if}
  {#if showPages && rec}
    <button class="chip rec" class:warn={rec.tone === "warn"} title={rec.title} onclick={() => session.openConfig("recording")} data-testid="rec-chip">
      <span class="dot" aria-hidden="true"></span>{rec.text}
    </button>
  {/if}
  <button
    class="badge"
    class:down={badge.status !== "ok"}
    title="Disconnect and choose another server"
    aria-label={`${session.server?.name ?? "Vesper server"}: ${badge.text}. Disconnect`}
    onclick={() => unsaved.leave(() => session.disconnect())}
  >
    <StatusDot status={badge.status} pulse={badge.status === "warn"} />{badge.text}
  </button>
</header>

{#if formatOpen && session.transept}
  <FormatDialog onclose={() => (formatOpen = false)} />
{/if}

<style>
  .topbar {
    position: relative;
    z-index: 50;
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    /* The same height with or without the page buttons (Transept off, not allowed). */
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
  .format {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text-2);
    font-size: var(--fs);
  }
  .format:hover {
    background: var(--surface-raised);
    color: var(--text);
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
  .chip {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 5px 10px;
    border: 0;
    border-radius: var(--r-pill);
    font-size: var(--fs-sm);
    font-weight: 700;
    letter-spacing: 0.04em;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .chip .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }
  .chip.air {
    background: #b8323a;
    color: #fff;
  }
  .chip.rec {
    background: #5a1f24;
    color: #ffd9db;
  }
  .chip.rec .dot {
    background: #e5484d;
  }
  .chip.warn,
  .chip.rec.warn {
    background: var(--live);
    color: var(--live-ink);
  }
  .chip.rec.warn .dot {
    background: currentColor;
  }
  .chip:hover {
    filter: brightness(1.12);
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
