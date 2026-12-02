<script lang="ts">
  // A machine's logs (Site ▸ Devices ▸ Logs, the admin panel's Logs page): its log snapshots
  // as the Site Manager keeps them (`GET /site/devices/{fp}/logs`), "Fetch new logs" (a new
  // snapshot from its IDN Node, operators), and a file's text. Reusable: the device comes as a
  // prop, the site state from `useSite`.
  import type { LogSnapshot, SiteDevice } from "$protocol";
  import { Button } from "../../ui";
  import { useSite } from "../../site/host";
  import { errorText } from "../../state/errors";

  let { device: d, height = 260 }: { device: SiteDevice; height?: number } = $props();
  const { page: sitePage } = useSite();

  let logs = $state.raw<LogSnapshot[] | null>(null);
  let logText = $state<{ name: string; text: string } | null>(null);
  let logProblem = $state<string | null>(null);

  async function read(fp: string) {
    logs = null;
    logText = null;
    logProblem = null;
    try {
      const got = (await sitePage.client()?.logs(fp)) ?? [];
      if (fp === d.fingerprint) logs = got;
    } catch (e) {
      if (fp === d.fingerprint) logProblem = errorText(e);
    }
  }
  $effect(() => {
    void read(d.fingerprint);
  });

  async function newSnapshot() {
    if (await sitePage.act(`Fetching logs from ${d.name}`, (s) => s.takeLogs(d.fingerprint))) {
      logs = (await sitePage.client()?.logs(d.fingerprint).catch(() => logs)) ?? logs;
    }
  }
  async function openFile(snapshot: string, file: string) {
    try {
      const text = (await sitePage.client()?.logFile(d.fingerprint, snapshot, file, sitePage.auth())) ?? "";
      logText = { name: `${snapshot} / ${file}`, text };
    } catch (e) {
      logProblem = errorText(e);
    }
  }
</script>

<div class="st-row">
  <span class="st-strong">Logs of {d.name}</span>
  <span class="st-grow"></span>
  <Button size="sm" onclick={newSnapshot}>Fetch new logs</Button>
</div>
{#if logProblem}<p class="st-problem">{logProblem}</p>{/if}
{#if logs === null && !logProblem}
  <p class="st-empty">Reading…</p>
{:else if logs && !logs.length}
  <p class="st-empty">No log snapshots yet: fetch new logs.</p>
{:else if logs}
  <div class="snaps">
    {#each logs as s (s.snapshot)}
      <span class="st-meta">{s.snapshot}</span>
      {#each s.files as f (f.name)}
        <button type="button" class="file" onclick={() => openFile(s.snapshot, f.name)}>{f.name} <span class="st-meta">{Math.ceil(f.size / 1000)} KB</span></button>
      {/each}
    {/each}
  </div>
{/if}
{#if logText}
  <span class="st-meta">{logText.name}</span>
  <pre style:max-height="{height}px">{logText.text}</pre>
{/if}

<style>
  .snaps {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    margin: 8px 0;
  }
  .file {
    padding: 3px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--accent-link);
    cursor: pointer;
  }
  pre {
    margin: 4px 0 0;
    overflow: auto;
    padding: 10px;
    border-radius: var(--r);
    background: var(--surface-well);
    font-family: var(--mono);
    font-size: 12px;
    color: var(--text-2);
    user-select: text;
  }
</style>
