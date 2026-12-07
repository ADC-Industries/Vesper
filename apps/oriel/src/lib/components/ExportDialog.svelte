<script lang="ts">
  // File ▸ Export ▸ Presentation as PDF… / as Images…, ▸ Playlist as Order of Service…, and
  // File ▸ Print… (shell.exportDialog says which). The server renders the slides and writes the
  // PDFs (server/exports); printing builds a page for paper and opens the OS print dialog
  // (print/printDoc). Works on the open presentation and the selected playlist.
  import type { OrderOfService, OrderOfServiceQuery, SlideExportFormat } from "$protocol";
  import Info from "lucide-svelte/icons/info";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, Dialog, Field, Segmented, Select } from "@vesper/ui";
  import { DEFAULT_EXPORT_WIDTH, EXPORT_WIDTHS, defaultPaper, exportSlides, orderKey, orderOfService, orderOfServicePdf, saveBlob, sizeLabel } from "../server/exports";
  import { SLIDES_PER_PAGE, orderHtml, printHtml, slidesHtml, type SlidesPerPage } from "../print/printDoc";
  import { errorText } from "@vesper/client";
  import { session } from "../state/session.svelte";
  import { shell, type ExportDialogKind } from "../state/shell.svelte";

  let { kind }: { kind: ExportDialogKind } = $props();

  const supported = $derived(!!session.server?.capabilities.includes("exports"));
  const open = $derived(session.open && !session.open.prop && !session.open.stageLayout && !session.open.theme ? session.open : null);
  const pres = $derived(open?.presentation ?? null);
  const slides = $derived(open?.slides.filter((s) => s.enabled) ?? []);
  const playlist = $derived(session.playlist);

  // What Print… prints: the open presentation unless only a playlist is there.
  // svelte-ignore state_referenced_locally
  let what = $state<"slides" | "order">(kind === "order" || (kind === "print" && !session.open) ? "order" : "slides");
  // svelte-ignore state_referenced_locally
  let format = $state<SlideExportFormat>(kind === "pdf" ? "pdf" : "png");
  let width = $state(String(DEFAULT_EXPORT_WIDTH));
  let perPage = $state<string>("1");
  let opts = $state<OrderOfServiceQuery>({ lyrics: false, ccli: true, notes: false, paper: defaultPaper(typeof navigator === "undefined" ? undefined : navigator.language) });
  let busy = $state<string | null>(null);
  let problem = $state<string | null>(null);
  let done = $state<string | null>(null);
  let preview = $state.raw<OrderOfService | null>(null);
  // What `preview` was asked with (orderKey): Print… uses it only while that is still what the
  // options say, else it asks again (a change not fetched yet, or a refetch that failed).
  let previewKey = $state<string | null>(null);

  const showOrder = $derived(kind === "order" || (kind === "print" && what === "order"));
  const title = $derived(
    kind === "pdf" ? "Export Presentation as PDF" : kind === "images" ? "Export Presentation as Images" : kind === "order" ? "Order of Service" : "Print",
  );

  // The order of service, again whenever an option changes.
  $effect(() => {
    const rest = session.conn?.rest;
    const id = playlist?.id;
    const q = { ...opts };
    if (!showOrder || !rest || !id || !supported) return;
    let stale = false;
    problem = null;
    const key = orderKey(id, q);
    orderOfService(rest, id, q).then(
      (o) => {
        if (stale) return;
        preview = o;
        previewKey = key;
      },
      (e) => {
        if (!stale) problem = errorText(e);
      },
    );
    return () => {
      stale = true;
    };
  });

  async function run(label: string, fn: () => Promise<string | null>) {
    busy = label;
    problem = null;
    done = null;
    try {
      done = await fn();
    } catch (e) {
      problem = errorText(e);
    } finally {
      busy = null;
    }
  }

  function exportSlidesNow() {
    const rest = session.conn?.rest;
    if (!rest || !pres) return;
    void run(`Rendering ${slides.length} slide${slides.length === 1 ? "" : "s"}…`, async () => {
      const f = await exportSlides(rest, pres.id, kind === "pdf" ? "pdf" : format, Number(width));
      saveBlob(f.blob, f.fileName);
      return `Saved ${f.fileName}`;
    });
  }

  function savePdf() {
    const rest = session.conn?.rest;
    if (!rest || !playlist) return;
    void run("Making the PDF…", async () => {
      const f = await orderOfServicePdf(rest, playlist.id, opts);
      saveBlob(f.blob, f.fileName);
      return `Saved ${f.fileName}`;
    });
  }

  function print() {
    const rest = session.conn?.rest;
    if (!rest) return;
    if (showOrder) {
      if (!playlist) return;
      void run("Preparing the page…", async () => {
        const q = { ...opts };
        const o = preview && previewKey === orderKey(playlist.id, q) ? preview : await orderOfService(rest, playlist.id, q);
        await printHtml(orderHtml(o), { title: `${o.title} - Order of Service` });
        return null;
      });
      return;
    }
    if (!pres) return;
    void run("Loading the slides…", async () => {
      const urls = slides.map((s) => rest.thumbnailUrl(pres.id, s.id, 1280));
      await printHtml(slidesHtml(pres.name ?? "", urls, Number(perPage) as SlidesPerPage), { title: pres.name ?? "Presentation" });
      return null;
    });
  }

  let canvas = $derived(pres?.canvasSize ?? null);
  let widths = $derived(EXPORT_WIDTHS.map((w) => ({ value: String(w), label: sizeLabel(w, canvas) })));
  let items = $derived(preview?.items ?? []);
  let numbered = $derived.by(() => {
    let n = 0;
    return items.map((it) => (it.kind === "header" ? null : ++n));
  });
</script>

<Dialog {title} onclose={() => (shell.exportDialog = null)} width={showOrder ? 620 : 520}>
  <div class="body" data-testid="export-dialog">
    {#if !supported}
      <p class="problem" role="alert"><TriangleAlert size={14} /> <span>This server can't export or print yet: update Vesper on it.</span></p>
    {:else}
      {#if kind === "print"}
        <Segmented
          label="What to print"
          bind:value={what}
          options={[
            { value: "slides", label: "Presentation", disabled: !pres, title: pres ? undefined : "Open a presentation first" },
            { value: "order", label: "Order of Service", disabled: !playlist, title: playlist ? undefined : "Select a playlist first" },
          ]}
        />
      {/if}

      {#if !showOrder}
        {#if pres}
          <p class="subject"><strong>{pres.name || "Untitled"}</strong> · {slides.length} slide{slides.length === 1 ? "" : "s"}</p>
          {#if kind === "images"}
            <Field label="Format" layout="row">
              <Segmented label="Image format" bind:value={format} options={[{ value: "png", label: "PNG" }, { value: "jpeg", label: "JPEG" }]} size="sm" />
            </Field>
          {/if}
          {#if kind === "print"}
            <Field label="Per page" for="print-per-page" layout="row">
              <Select id="print-per-page" bind:value={perPage} options={SLIDES_PER_PAGE.map((n) => ({ value: String(n), label: n === 1 ? "1 slide" : `${n} slides` }))} />
            </Field>
          {:else}
            <Field label="Size" for="export-size" layout="row">
              <Select id="export-size" bind:value={width} options={widths} />
            </Field>
            <p class="hint">
              <Info size={14} />
              <span>
                {kind === "pdf" ? "A page per slide, drawn as on the audience screens." : "A zip with a picture of each slide, drawn as on the audience screens."}
                Video backgrounds are left out; disabled slides too.
              </span>
            </p>
          {/if}
        {:else}
          <p class="problem"><TriangleAlert size={14} /> <span>Open a presentation first.</span></p>
        {/if}
      {:else if playlist}
        <p class="subject"><strong>{playlist.name}</strong> · {items.filter((i) => i.kind !== "header").length} items</p>
        <div class="ticks">
          <label><input type="checkbox" bind:checked={opts.lyrics} /> Words</label>
          <label><input type="checkbox" bind:checked={opts.ccli} /> CCLI lines</label>
          <label><input type="checkbox" bind:checked={opts.notes} /> Notes</label>
          {#if kind === "order"}
            <Segmented label="Paper" size="sm" bind:value={opts.paper} options={[{ value: "letter", label: "Letter" }, { value: "a4", label: "A4" }]} />
          {/if}
        </div>
        <ol class="preview" aria-label="Order of service">
          {#each items as it, i (i)}
            {#if it.kind === "header"}
              <li class="hdr">{it.title}</li>
            {:else}
              <li>
                <span class="n">{numbered[i]}.</span>
                <span class="t">{it.title}</span>
                {#if it.ccli}<span class="sub">{it.ccli.split("\n").join(" · ")}</span>{/if}
                {#if it.lyrics?.length}<span class="sub">{it.lyrics.length} section{it.lyrics.length === 1 ? "" : "s"} of words</span>{/if}
                {#if it.notes}<span class="sub">Notes: {it.notes}</span>{/if}
              </li>
            {/if}
          {/each}
        </ol>
        {#if preview?.license}<p class="sub">{preview.license}</p>{/if}
      {:else}
        <p class="problem"><TriangleAlert size={14} /> <span>Select a playlist first.</span></p>
      {/if}

      {#if problem}<p class="problem" role="alert"><TriangleAlert size={14} /> <span>{problem}</span></p>{/if}
    {/if}
  </div>

  {#snippet footer()}
    {#if busy}<span class="status" role="status">{busy}</span>{:else if done}<span class="status ok" role="status">{done}</span>{/if}
    <Button onclick={() => (shell.exportDialog = null)}>Close</Button>
    {#if supported}
      {#if kind === "pdf" || kind === "images"}
        <Button variant="primary" disabled={!pres || !slides.length || !!busy} onclick={exportSlidesNow}>Export…</Button>
      {:else if kind === "order"}
        <Button disabled={!playlist || !!busy} onclick={print}>Print…</Button>
        <Button variant="primary" disabled={!playlist || !!busy} onclick={savePdf}>Save PDF…</Button>
      {:else}
        <Button variant="primary" disabled={(showOrder ? !playlist : !pres || !slides.length) || !!busy} onclick={print}>Print…</Button>
      {/if}
    {/if}
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .subject {
    margin: 0;
    color: var(--text-2);
  }
  .subject strong {
    color: var(--text);
  }
  .hint,
  .problem {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .problem {
    color: var(--danger-text);
  }
  .ticks {
    display: flex;
    gap: 16px;
    align-items: center;
    flex-wrap: wrap;
  }
  .ticks label {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--text-label);
  }
  .preview {
    list-style: none;
    margin: 0;
    padding: 8px 10px;
    max-height: 300px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--surface-sunk);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .preview li {
    display: grid;
    grid-template-columns: 2em 1fr;
    column-gap: 4px;
  }
  .preview li.hdr {
    display: block;
    margin-top: 6px;
    font-weight: 600;
    color: var(--text-label);
    text-transform: uppercase;
    font-size: var(--fs-sm);
    letter-spacing: 0.04em;
  }
  .preview .n {
    color: var(--text-2);
    text-align: right;
    padding-right: 4px;
  }
  .preview .sub {
    grid-column: 2;
  }
  .sub {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .status {
    margin-right: auto;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .status.ok {
    color: var(--ok-text);
  }
</style>
