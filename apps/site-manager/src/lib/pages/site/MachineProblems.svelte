<script lang="ts">
  // What is wrong on one machine now, under its row in Devices: errors first, each in a line
  // with its program and since when, then the programs that crashed in the last hour. A Vesper
  // server is asked itself, again every few seconds while this is open; of another device it is
  // what the site's list says (`faults.ts`), and of its programs what its Launcher reports. An
  // admin acknowledges each; those wait in the folded list below.
  import type { LauncherEntry, MachineFaults, SiteDevice } from "$protocol";
  import { onMount } from "svelte";
  import { Button, StatusDot } from "@vesper/ui";
  import { ApiRequestError, errorText } from "@vesper/client";
  import { acknowledgedLines, isOpen, keysOf } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import AcknowledgedList from "./AcknowledgedList.svelte";
  import { FAULTS_POLL_MS, LEVEL_STATUS, isAway, problemMeta, problemsView, restartText, type Problem } from "./faults";

  let {
    device,
    launcher = null,
    fingerprint,
    name,
    server,
    canAdmin,
  }: {
    /** The machine's device in the site, if it has one. */
    device: SiteDevice | null;
    /** Its Launcher's last report, if it has one. */
    launcher?: LauncherEntry | null;
    /** The server to ask; null: the server connected to, which has no device. */
    fingerprint: string | null;
    name: string;
    /** It is a Vesper server. */
    server: boolean;
    /** This window may acknowledge. */
    canAdmin: boolean;
  } = $props();
  const { page: site } = useSite();

  let said = $state.raw<MachineFaults | null>(null);
  let refused = $state.raw<{ status: number; text: string } | null>(null);
  let now = $state(Date.now());
  let gone = false;
  let reading = false;

  async function load() {
    now = Date.now();
    const s = site.client();
    if (!s || !server || reading || (device && isAway(device))) return;
    reading = true;
    try {
      const v = await s.faults(fingerprint);
      if (gone) return;
      said = v;
      refused = null;
    } catch (e) {
      if (gone) return;
      refused = { status: e instanceof ApiRequestError ? e.status || 503 : 0, text: errorText(e) };
    } finally {
      reading = false;
    }
  }
  onMount(() => {
    void load();
    const t = setInterval(() => void load(), FAULTS_POLL_MS);
    return () => {
      gone = true;
      clearInterval(t);
    };
  });

  let view = $derived(problemsView({ name, device, launcher, server, fingerprint }, said, refused));
  let open = $derived(view?.list.filter((p) => isOpen(p, site.acked)) ?? []);
  /** Those of this list that are acknowledged. */
  let done = $derived.by(() => {
    const here = new Set(view?.list.filter((p) => !isOpen(p, site.acked)).flatMap(keysOf));
    return acknowledgedLines(site.acknowledged.filter((a) => here.has(a.key)));
  });
  /** The one being acknowledged. */
  let busy = $state<string | null>(null);
  async function acknowledge(p: Problem) {
    busy = p.key;
    await site.acknowledge({ alerts: [{ ...p, machine: name }], servers: [] });
    busy = null;
  }
</script>

<div class="part" data-testid="machine-problems" role="group" aria-label={`Problems on ${name}`}>
  <span class="st-strong">Problems</span>
  {#if !view}
    <span class="st-empty">Reading…</span>
  {:else}
    {#each open as p, i (i)}
      {@const meta = problemMeta(p, now)}
      <div class="problem" data-testid="machine-problem">
        <StatusDot status={LEVEL_STATUS[p.level]} label={p.text} />
        {#if meta}<span class="st-meta">{meta}</span>{/if}
        {#if canAdmin}
          <span class="st-grow"></span>
          <Button size="sm" disabled={busy !== null} onclick={() => void acknowledge(p)} title="It leaves the counts until it happens again or gets worse" aria-label={`Acknowledge: ${p.text}`}>Acknowledge</Button>
        {/if}
      </div>
    {/each}
    {#if view.note}
      <p class="st-note" role="status" data-testid="problems-note">{view.note}</p>
    {:else if !open.length}
      <span class="st-meta" data-testid="no-problems">{done.length ? "Nothing else is wrong on this machine." : "Nothing is wrong on this machine."}</span>
    {/if}
    <AcknowledgedList lines={done} {canAdmin} {now} />
    {#if view.restarted.length}
      <span class="st-strong again">Programs that restarted</span>
      {#each view.restarted as p (p.name)}<span class="st-meta" data-testid="program-restarted">{restartText(p)}</span>{/each}
    {/if}
  {/if}
</div>

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .problem {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
  }
  .problem :global(.ui-status .label) {
    white-space: normal;
  }
  .again {
    margin-top: 6px;
  }
</style>
