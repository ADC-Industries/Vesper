<script lang="ts">
  // Site ▸ Codex: the Codex box, its collections (managed in the Library's all-collections
  // view), storage, and "Protect the Codex": a manual export, nightly exports and importing an
  // export. The canvas's per-library "Back up now" and "Last backup" are this one export
  // (plan question 11). On a show box these go to the Codex box over the side connection.
  // Reusable (Oriel's Site page, the web admin panel): the Library's parts come as props.
  import type { Snippet } from "svelte";
  import { Button, StatusDot } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { formatBytes, storageParts } from "../library/logic";
  import { boxName } from "../../server/codexBox";
  import { formatWhen } from "./logic";
  import ExportCard from "./ExportCard.svelte";
  import NightlyCard from "./NightlyCard.svelte";
  import ImportCard from "./ImportCard.svelte";
  import LinkLibraryCard from "./LinkLibraryCard.svelte";
  import { codexViaText } from "../../site/codexVia";

  const { page: sitePage } = useSite();

  let codex = $derived(sitePage.codex);
  let host = $derived(codex?.role === "host");
  let st = $derived(sitePage.storage);
  let canExport = $derived(sitePage.has("codexExport"));
  let elsewhere = $derived(sitePage.elsewhere("export") && !sitePage.managedOn);
  let boxLabel = $derived(host ? (sitePage.serverName ?? "this server") : boxName(sitePage.managedOn ?? null, codex?.sync?.name));

  let {
    onmanage,
    boxes,
  }: {
    /** "Manage collections…" (Oriel: the Library's all-collections view); absent: not offered. */
    onmanage?: () => void;
    /** The boxes the Codex's collections are on (Oriel's, from its library state). */
    boxes?: Snippet;
  } = $props();
</script>

<div class="st-head">
  <h1>Codex</h1>
  <span class="sub">{codex ? `${codex.collections} collection${codex.collections === 1 ? "" : "s"} · ${codex.documents} documents` : ""}</span>
  <span class="st-grow"></span>
  {#if onmanage}<Button size="sm" onclick={onmanage}>Manage collections…</Button>{/if}
</div>

<div class="box" data-testid="codex-box">
  <span class="st-two"><span class="st-strong">Codex on {boxLabel}</span><span class="st-meta">{host ? "This server holds the site's Codex" : "This box shows a copy of one collection"}</span></span>
  {#if codex?.sync}
    <StatusDot status={codex.sync.reachable ? "ok" : "error"} label={codex.sync.reachable ? (codex.sync.behind ? `${codex.sync.behind} changes behind` : "In sync") : "Can't be reached"} />
  {:else}
    <StatusDot status={codex ? "ok" : "off"} label={codex ? "Online" : "Unknown"} />
  {/if}
  <span class="fig"><span class="st-meta">Shown here</span><span>{codex?.collectionName ?? "–"}</span></span>
  <span class="fig"><span class="st-meta">Collections</span><span>{codex?.collections ?? "–"}</span></span>
  {#if st}
    {#each storageParts(st) as part (part.label)}<span class="fig" data-testid="codex-storage-part"><span class="st-meta">{part.label}</span><span>{part.text}</span></span>{/each}
    <span class="fig"><span class="st-meta">Disk free</span><span>{formatBytes(st.disk.available)} of {formatBytes(st.disk.total)}</span></span>
  {/if}
  <span class="fig"><span class="st-meta">Last export</span><span>{formatWhen(sitePage.exportStatus?.last?.createdAt)}</span></span>
</div>
{#if codex?.sync?.problem}<p class="st-problem">{codex.sync.problem}</p>{/if}
{#if codex?.sync && codexViaText(codex.sync)}<p class="st-meta" data-testid="codex-via">{codexViaText(codex.sync)}</p>{/if}
<p class="st-note">This site has one Codex, and every collection lives on it. Other buildings reach it over the site VPN.</p>
{#if host && boxes}{@render boxes()}{/if}
{#if host && sitePage.status?.running}<LinkLibraryCard />{/if}

<h2 class="st-section">Protect the Codex</h2>
{#if !canExport}
  <p class="st-empty">This server can't export its Codex (update the server).</p>
{:else if elsewhere}
  <div class="st-card">
    <span>Exports are kept on {boxName(null, codex?.sync?.name)}, the box that holds the site's Codex.</span>
    <div class="st-row"><Button size="sm" variant="primary" onclick={() => sitePage.useCodexBox()}>Use the Codex box</Button></div>
  </div>
{:else}
  {#if sitePage.managedOn}<p class="st-meta">Managed on {boxName(sitePage.managedOn, codex?.sync?.name)}</p>{/if}
  <div class="protect">
    <ExportCard siteOption={host && !!sitePage.status?.running && !sitePage.managedOn} />
    <NightlyCard />
  </div>
  <ImportCard siteOption={host && !!sitePage.status?.running && !sitePage.managedOn} />
{/if}

<style>
  .box {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 22px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .fig {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-variant-numeric: tabular-nums;
  }
  .protect {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
    gap: 14px;
    align-items: start;
  }
</style>
