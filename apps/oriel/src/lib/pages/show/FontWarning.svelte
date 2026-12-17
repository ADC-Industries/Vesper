<script lang="ts">
  // A warning mark next to a playlist's or presentation's title when a box lacks a font it
  // uses ("Lobby box: Made-up Serif Bold missing"), from `GET /fonts/missing`; the list opens
  // on a click. Asked again when the document changes, every 30 s, and after a font is added.
  // Nothing when every box has every font.
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import type { Connection } from "@vesper/client";
  import type { MissingFonts } from "$protocol";
  import { Popover } from "@vesper/ui";
  import { missingFontLines, missingFontsSummary, onFontAdded } from "../../edit/fonts";

  let { conn, kind, id }: { conn: Connection; kind: "playlistNode" | "presentation"; id: string } = $props();

  let report = $state.raw<MissingFonts | null>(null);
  let open = $state(false);
  let lines = $derived(missingFontLines(report));
  let summary = $derived(missingFontsSummary(report));

  $effect(() => {
    const param = kind === "playlistNode" ? "playlist" : "presentation";
    const target = id;
    let alive = true;
    const load = () =>
      conn.rest
        .get<MissingFonts>("/fonts/missing", { [param]: target })
        .then((r) => {
          if (alive) report = r;
        })
        .catch(() => {
          if (alive) report = null;
        });
    report = null;
    void load();
    const every = setInterval(load, 30_000);
    const timers: ReturnType<typeof setTimeout>[] = [];
    const offFont = onFontAdded(() => timers.push(setTimeout(load, 2000)));
    // (Edits come in bursts: asked once a second at most.)
    let soon: ReturnType<typeof setTimeout> | null = null;
    const offDoc = conn.onDocumentChanged(() => {
      soon ??= setTimeout(() => {
        soon = null;
        void load();
      }, 1000);
    });
    return () => {
      alive = false;
      clearInterval(every);
      timers.forEach(clearTimeout);
      if (soon) clearTimeout(soon);
      offFont();
      offDoc();
    };
  });
</script>

{#if lines.length}
  <span class="anchor">
    <button type="button" class="mark" title={lines.join("\n")} aria-label={`${summary}: ${lines.join("; ")}`} aria-expanded={open} onclick={() => (open = !open)} data-font-warning>
      <TriangleAlert size={13} strokeWidth={2} aria-hidden="true" />
      {summary}
    </button>
    {#if open}
      <Popover label={summary} width={300} align="right" onclose={() => (open = false)}>
        <div class="list">
          <p class="cap">Text in these fonts renders in a substitute there. Add the fonts to the media library (the editor's font list: Add font…).</p>
          {#each lines as l (l)}<p class="row">{l}</p>{/each}
        </div>
      </Popover>
    {/if}
  </span>
{/if}

<style>
  .anchor {
    position: relative;
    display: inline-flex;
    flex: none;
  }
  .mark {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    padding: 0 9px;
    border: 1px solid color-mix(in srgb, var(--warn) 55%, transparent);
    border-radius: var(--r-pill);
    background: var(--surface-sunk);
    color: var(--warn);
    font: inherit;
    font-size: var(--fs-xs);
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
  }
  .mark:hover {
    border-color: var(--warn);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
  }
  .cap {
    margin: 0 0 2px;
    color: var(--text-label);
    font-size: var(--fs-xs);
  }
  .row {
    margin: 0;
    font-size: var(--fs-sm);
  }
</style>
