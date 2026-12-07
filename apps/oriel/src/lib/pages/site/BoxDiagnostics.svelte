<script lang="ts">
  // A Vesper Mosaic Display box's diagnostics in its Site ▸ Displays panel (plan §8), fetched
  // from the box through the site's server: the "Display box" section (membership and LAN
  // certificate, the site's server's last contact, each screen, the logo), problems first,
  // each with its fix, in the Diagnostics dialog's look; then IDN's network checks run on the
  // box (IdnDoctorSection), which take a few seconds: the box answers with its last run and
  // "pending" until a newer one is done.
  import type { DiagReport, IdnDoctorReport } from "$protocol";
  import SectionLabel from "@vesper/ui/SectionLabel.svelte";
  import Button from "@vesper/ui/Button.svelte";
  import IdnDoctorSection from "../../components/IdnDoctorSection.svelte";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { boxDiagError, markTone, sectionState, untilIdn } from "./boxDiag";

  let { machine, name }: { machine: string; name: string } = $props();

  let report = $state.raw<DiagReport | null>(null);
  let error = $state<string | null>(null);
  let running = $state(false);

  async function fetchOnce(): Promise<DiagReport> {
    const c = mosaicPage.client();
    if (!c) throw new Error("Not connected to a server.");
    try {
      const r = await c.boxDiagnostics(machine);
      report = r;
      error = null;
      return r;
    } catch (e) {
      error = boxDiagError(e);
      throw new Error(error);
    }
  }

  async function again() {
    if (running) return;
    running = true;
    try {
      await fetchOnce();
    } catch {
      // `error` says why.
    } finally {
      running = false;
    }
  }

  const idnLoad = (): Promise<IdnDoctorReport> => untilIdn(fetchOnce, () => {});

  const GLYPH = { ok: "✓", warn: "!", error: "!", skip: "–" } as const;
  let level = $derived(report ? markTone(report.mark) : "skip");
</script>

<div class="boxdiag" data-testid="mosaic-box-diagnostics">
  <section aria-label={`${name}: display box checks`}>
    <SectionLabel level={3}>
      Diagnostics
      {#snippet actions()}
        <Button size="sm" onclick={again} aria-busy={running}>{running ? "Checking…" : "Check again"}</Button>
      {/snippet}
    </SectionLabel>
    {#if error}
      <p class="err">{error}</p>
    {:else if !report}
      <p class="meta">Asking the box…</p>
    {:else}
      <div class="headline">
        <span class="glyph {level}" aria-hidden="true">{GLYPH[level]}</span>
        <div>
          <div class="t">{report.headline}</div>
          <div class="meta">Vesper Mosaic Display {report.version} · {report.problems === 1 ? "1 problem" : `${report.problems} problems`}, {report.warnings} worth checking</div>
        </div>
      </div>
      {#each report.sections as s (s.id)}
        <div class="group" data-section={s.id}>
          <div class="sec-head">
            <span class="glyph {markTone(s.mark)}" aria-hidden="true">{GLYPH[markTone(s.mark)]}</span>
            <span class="name">{s.title}</span>
            <span class="state {markTone(s.mark)}">· {sectionState(s)}</span>
          </div>
          <ul>
            {#each s.checks as c, i (i)}
              <li class={markTone(c.mark)} data-check={c.id}>
                <span class="mk" aria-hidden="true">{GLYPH[markTone(c.mark)]}</span>
                <div class="body">
                  <span class="detail">{c.text}</span>
                  {#if c.hint}<span class="fix"><b>Fix:</b> {c.hint}</span>{/if}
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/each}
    {/if}
  </section>
  <IdnDoctorSection load={idnLoad} />
</div>

<style>
  .boxdiag {
    display: flex;
    flex-direction: column;
    gap: var(--sp-6);
    margin-top: var(--sp-4);
  }
  section {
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
  .sec-head {
    display: flex;
    align-items: center;
    gap: var(--sp-5);
    padding: 10px 12px;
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
  .detail {
    color: var(--text);
    overflow-wrap: anywhere;
  }
  li.skip .detail {
    color: var(--text-meta);
  }
  .fix {
    color: var(--text-2);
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
