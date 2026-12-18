<script lang="ts">
  // Maintenance ▸ Storage, GPU & network: this Vesper (`GET /server/details`, the Launcher's
  // health), its machine as the server reports it (`GET /server/machine`, admins): the GPU it
  // renders on and video decoding, each volume holding its folders, the interfaces and the
  // ports; and the Codex's storage (`GET /codex/storage`).
  import { formatBytes, storageParts } from "../../lib/pages/library/logic";
  import { detailsLines } from "../../lib/shell/details";
  import { healthLine } from "../../lib/pages/site/updates";
  import { StatusDot } from "@vesper/ui";
  import type { AdminState } from "../admin.svelte";
  import { bindText, folderText, gpuLines, portText, shownInterfaces, volumeUse } from "../status";

  let { admin }: { admin: AdminState } = $props();
  let d = $derived(admin.details);
  let st = $derived(admin.site.storage);
  let health = $derived(admin.machine.status?.launcher?.health ?? null);
  let m = $derived(admin.machineDetails);
  let s = $derived(admin.site.status);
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

{#if admin.machineProblem && !m}
  <p class="st-problem" data-testid="status-machine-problem">Couldn't read the machine's details: {admin.machineProblem}</p>
{/if}

<section class="st-card" data-testid="status-gpu">
  <h2>GPU and video decoding</h2>
  {#if m}
    <dl class="kv">
      {#each gpuLines(m.gpu) as l (l.label)}<dt>{l.label}</dt><dd>{l.value}</dd>{/each}
    </dl>
  {:else if !admin.machineProblem}
    <span class="st-empty">Reading…</span>
  {:else}
    <span>GPU: {d?.gpu ?? "not rendering yet"}</span>
  {/if}
</section>

<section class="st-card" data-testid="status-storage">
  <h2>Storage</h2>
  {#if m}
    {#each m.volumes as v, i (i)}
      {@const u = volumeUse(v)}
      <div class="vol" data-testid="status-volume">
        <div class="st-row">
          <span class="st-strong st-mono">{v.mount ?? "Volume"}</span>
          {#if v.filesystem}<span class="st-meta">{v.filesystem}</span>{/if}
          <span class="st-grow"></span>
          <StatusDot status={u.tone} label={u.text} />
        </div>
        <div class="bar" role="img" aria-label="{Math.round(u.used * 100)} % used"><span class="fill {u.tone}" style:width="{u.used * 100}%"></span></div>
        <span class="st-meta">{v.folders.map((f) => `${folderText(f.what)}: ${f.path}`).join(" · ")}</span>
      </div>
    {:else}
      <span class="st-empty">No folders found.</span>
    {/each}
  {/if}
  {#if st}
    <span>Media library: {formatBytes(st.library.bytes)} in {st.library.items} files{st.library.trashItems ? ` · ${st.library.trashItems} in its trash` : ""}</span>
    {#each storageParts(st) as part (part.label)}<span class="st-meta" data-testid="status-storage-part">{part.label}: {part.text}</span>{/each}
    <span class="st-meta">Thumbnails {formatBytes(st.thumbs.bytes)} · uploads {formatBytes(st.uploads.bytes)}{st.disk.keepFree ? ` · the Codex keeps ${formatBytes(st.disk.keepFree)} free` : ""}</span>
  {:else if admin.site.problems.storage}
    <span class="st-problem">{admin.site.problems.storage}</span>
  {:else if !m}
    <span class="st-empty">Reading…</span>
  {/if}
</section>

<section class="st-card" data-testid="status-network">
  <h2>Network</h2>
  <span>This page reaches the server at {location.host}.</span>
  {#if m}
    <div class="st-table-wrap">
      <table class="st" data-testid="status-interfaces">
        <thead><tr><th>Interface</th><th>State</th><th>IPv4</th><th>IPv6</th><th>mDNS</th></tr></thead>
        <tbody>
          {#each shownInterfaces(m.network.interfaces) as i (i.name)}
            <tr>
              <td class="st-strong">{i.name}{#if i.loopback}<span class="st-meta lo">· this machine only</span>{/if}</td>
              <td><StatusDot status={i.up ? "ok" : "off"} label={i.up ? "Up" : "Down"} /></td>
              <td class="st-mono addr">{i.ipv4.join(", ") || "–"}</td>
              <td class="st-mono addr">{i.ipv6.join(", ") || "–"}</td>
              <td>{i.mdns ? "Announced" : "–"}</td>
            </tr>
          {:else}
            <tr><td colspan="5" class="st-empty">The system lists no interfaces.</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
    <span class="st-meta">{m.network.mdns ? "Oriel and the Launchers find this server on the interfaces marked Announced (mDNS)." : "This server doesn't announce itself (mDNS is off): type its address to connect."}</span>
    <h2 class="st-section">Ports</h2>
    {#each m.network.ports as p (p.what + p.port)}
      <span class="st-row"><span class="st-mono port">{p.port}</span><span>{portText(p)}</span><span class="st-meta">{bindText(p.address)}</span></span>
    {/each}
  {:else if s}
    <span>Site discovery on port {s.discoveryPort ?? 5959}{s.apiPort ? ` · Site Manager on port ${s.apiPort}` : ""}</span>
  {/if}
  {#if s?.idnNode.siteAddress}<span>IDN Node: in the site at {s.idnNode.siteAddress}{s.idnNode.siteState ? ` (${s.idnNode.siteState})` : ""}</span>{/if}
</section>

<style>
  .kv {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 6px 18px;
    margin: 0;
  }
  .kv dt {
    color: var(--text-label);
  }
  .kv dd {
    margin: 0;
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  .vol {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 4px 0 6px;
  }
  .vol + .vol {
    border-top: 1px solid var(--surface-raised);
    padding-top: 10px;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-well);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--ok);
  }
  .fill.warn {
    background: var(--warn);
  }
  .fill.error {
    background: var(--danger);
  }
  .addr {
    overflow-wrap: anywhere;
  }
  .lo {
    margin-left: 6px;
    font-weight: 400;
  }
  .port {
    min-width: 48px;
    font-weight: 600;
  }
</style>
