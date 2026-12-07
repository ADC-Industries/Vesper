<script lang="ts">
  // IDN's network checks on the server's machine (`GET /diagnostics/idn`), in the Diagnostics
  // dialog under Vesper's own checks: a headline, then IDN's groups, problems first; a group
  // with something to look at is open with each check's explanation and fix, a fine one is
  // collapsed. The checks take a few seconds; "Check again" runs them again. `load` gives
  // another machine's report instead (a display box's, Site ▸ Displays).
  import { onMount } from "svelte";
  import type { IdnDoctorReport } from "$protocol";
  import type { Connection } from "@vesper/client";
  import SectionLabel from "@vesper/ui/SectionLabel.svelte";
  import Button from "@vesper/ui/Button.svelte";
  import { errorText, groupState, startsOpen, summary, tone, type Tone } from "./idnDoctor";

  let { conn, load }: { conn?: Connection; load?: () => Promise<IdnDoctorReport> } = $props();

  let report = $state.raw<IdnDoctorReport | null>(null);
  let error = $state<string | null>(null);
  let running = $state(false);

  async function run() {
    if (running) return;
    running = true;
    error = null;
    try {
      report = await (load ? load() : conn!.rest.idnDiagnostics());
    } catch (e) {
      error = errorText(e);
    } finally {
      running = false;
    }
  }

  onMount(() => void run());

  const GLYPH = { ok: "✓", warn: "!", error: "!", skip: "–" } as const;
  let level = $derived<Tone>(report ? (report.level === "problem" ? "error" : report.level === "warning" ? "warn" : "ok") : "skip");
</script>

<section class="idn" aria-label="Network (IDN)">
  <SectionLabel level={3}>
    Network (IDN)
    {#snippet actions()}
      <!-- Not `disabled` while running: disabling the focused button would move the focus
      during the update. A click then does nothing. -->
      <Button size="sm" onclick={run} aria-busy={running}>{running ? "Checking…" : "Check again"}</Button>
    {/snippet}
  </SectionLabel>

  {#if error}
    <p class="err">{error}</p>
  {:else if !report}
    <p class="meta">Checking this machine and the network… This takes a few seconds.</p>
  {:else}
    <div class="headline">
      <span class="glyph {level}" aria-hidden="true">{GLYPH[level]}</span>
      <div>
        <div class="t">{report.headline}</div>
        <div class="meta">{summary(report)}</div>
      </div>
    </div>
    {#each report.groups as g (g.id)}
      <details class="group" data-group={g.id} open={startsOpen(g)}>
        <summary>
          <span class="glyph {tone(g.status)}" aria-hidden="true">{GLYPH[tone(g.status)]}</span>
          <span class="name">{g.title}</span>
          <span class="state {tone(g.status)}">· {groupState(g)}</span>
        </summary>
        <p class="about">{g.about}</p>
        <ul>
          {#each g.checks as c, i (i)}
            <li class={tone(c.status)}>
              <span class="mk" aria-hidden="true">{GLYPH[tone(c.status)]}</span>
              <div class="body">
                <span class="what">{c.title}{#if c.subject}<span class="subject"> ({c.subject})</span>{/if}</span>
                <span class="detail">{c.explanation}</span>
                {#if c.fix}<span class="fix"><b>Fix:</b> {c.fix}</span>{/if}
              </div>
            </li>
          {/each}
        </ul>
      </details>
    {/each}
  {/if}
</section>

<style>
  .idn {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }
  .headline {
    display: flex;
    align-items: center;
    gap: var(--sp-5);
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .headline .t {
    font-weight: 600;
  }
  .group {
    border-radius: var(--r-card);
    background: var(--surface-raised);
    border: 1px solid var(--line);
    overflow: hidden;
  }
  summary {
    display: flex;
    align-items: center;
    gap: var(--sp-5);
    padding: 10px 12px;
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::after {
    content: "▸";
    margin-left: auto;
    color: var(--text-meta);
  }
  details[open] > summary::after {
    content: "▾";
  }
  .glyph {
    flex: none;
    width: 20px;
    height: 20px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    font-size: var(--fs-sm);
    font-weight: 800;
  }
  .glyph.ok {
    background: var(--ok-bg);
    color: var(--ok-text);
  }
  .glyph.warn {
    background: var(--live-soft);
    color: var(--live);
  }
  .glyph.error {
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .glyph.skip {
    background: var(--surface-sunk);
    color: var(--text-meta);
  }
  .name {
    font-weight: 600;
  }
  .state {
    color: var(--text-label);
  }
  .state.ok {
    color: var(--ok-text);
  }
  .state.warn {
    color: var(--live);
  }
  .state.error {
    color: var(--danger-text);
  }
  .about {
    margin: 0;
    padding: 0 12px 8px 44px;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--line);
    background: var(--surface-panel);
  }
  li {
    display: flex;
    gap: var(--sp-4);
    padding: 6px 12px 6px 18px;
    border-bottom: 1px solid var(--line);
    font-size: var(--fs-sm);
    user-select: text;
  }
  li:last-child {
    border-bottom: 0;
  }
  .mk {
    flex: none;
    width: 18px;
    text-align: center;
    font-weight: 800;
    color: var(--text-meta);
  }
  li.ok .mk {
    color: var(--ok-text);
  }
  li.warn .mk {
    color: var(--live);
  }
  li.error .mk {
    color: var(--danger-text);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .what {
    font-weight: 600;
  }
  .subject {
    font-weight: 400;
    color: var(--text-2);
  }
  .detail {
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .fix {
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .fix b {
    font-weight: 600;
  }
  .meta {
    margin: 0;
    color: var(--text-meta);
  }
  .err {
    margin: 0;
    color: var(--danger-text);
  }
</style>
