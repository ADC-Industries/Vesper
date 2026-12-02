<script lang="ts">
  // Maintenance ▸ Storage, GPU & network: what the server's existing routes say about its
  // machine: this Vesper (`GET /server/details`), its disk and the Codex's storage
  // (`GET /codex/storage`, the Launcher's health), the GPU and the outputs set up
  // (`GET /outputs`), and the site's network (ports, the IDN Node's site address).
  import { formatBytes } from "../../lib/pages/library/logic";
  import { detailsLines } from "../../lib/shell/details";
  import { healthLine } from "../../lib/pages/site/updates";
  import type { AdminState } from "../admin.svelte";

  let { admin }: { admin: AdminState } = $props();
  let d = $derived(admin.details);
  let st = $derived(admin.site.storage);
  let health = $derived(admin.machine.status?.launcher?.health ?? null);
  let s = $derived(admin.site.status);
  const transport = (t: { type: string } | undefined): string =>
    !t ? "not set" : t.type === "idn" ? "IDN Open Protocol (compatible with NDI®)" : t.type === "omt" ? "OMT" : t.type === "display" ? "a display" : t.type === "sdi" ? "SDI" : t.type;
</script>

<div class="st-head"><h1>Storage, GPU & network</h1></div>

<section class="st-card" data-testid="status-server">
  <h2>This server</h2>
  {#if d}
    {#each detailsLines(d) as line, i (i)}<span class:st-strong={i === 0}>{line}</span>{/each}
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
  {#if health}<span class="st-meta">{healthLine(health)}</span>{/if}
</section>

<section class="st-card" data-testid="status-storage">
  <h2>Storage</h2>
  {#if st}
    <span>Disk: {formatBytes(st.disk.available)} free of {formatBytes(st.disk.total)}{st.disk.keepFree ? ` (keeps ${formatBytes(st.disk.keepFree)} free)` : ""}</span>
    <span>Media library: {formatBytes(st.library.bytes)} in {st.library.items} files{st.library.trashItems ? ` · ${st.library.trashItems} in its trash` : ""}</span>
    <span class="st-meta">Thumbnails {formatBytes(st.thumbs.bytes)} · uploads {formatBytes(st.uploads.bytes)}</span>
  {:else if admin.site.problems.storage}
    <span class="st-problem">{admin.site.problems.storage}</span>
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
</section>

<section class="st-card" data-testid="status-outputs">
  <h2>GPU and outputs</h2>
  <span>GPU: {d?.gpu ?? "not rendering yet"}</span>
  {#if admin.outputs}
    {#each admin.outputs as o (o.id)}
      <span class="st-row"><span class="st-strong">{o.name || "Output"}</span><span class="st-meta">{transport(o.transport)}{o.enabled === false ? " · off" : ""}</span></span>
    {:else}
      <span class="st-empty">No outputs set up.</span>
    {/each}
    <span class="st-meta">Whether each output is running is shown in Oriel (the live status comes over its connection).</span>
  {:else}
    <span class="st-empty">The outputs can't be read here.</span>
  {/if}
</section>

<section class="st-card" data-testid="status-network">
  <h2>Network</h2>
  <span>This page reaches the server at {location.host}.</span>
  {#if s}
    <span>Site discovery on port {s.discoveryPort ?? 5959}{s.apiPort ? ` · Site Manager on port ${s.apiPort}` : ""}{s.running ? "" : " · the Site Manager isn't running here"}</span>
    {#if s.idnNode.siteAddress}<span>IDN Node: in the site at {s.idnNode.siteAddress}{s.idnNode.siteState ? ` (${s.idnNode.siteState})` : ""}</span>{/if}
  {/if}
</section>
