<script lang="ts">
  // Settings ▸ Media: "Make preview copies" (crates/protocol/README.md, "Preview copies"): the
  // Codex's media library makes a small copy of each video for looking at it in the Library;
  // outputs always play the original. The setting (admins), what the maker does now (a plain
  // error when FFmpeg's programs are missing) and the space the copies take, asked every 5 s while
  // shown. On a show box: where it is set.
  import { onMount } from "svelte";
  import type { PreviewCopies } from "$protocol";
  import { ApiRequestError } from "@vesper/client";
  import { Switch } from "@vesper/ui";
  import { CodexClient } from "../../server/codex";
  import { session } from "../../state/session.svelte";
  import { sitePage, siteState } from "../../state/site.svelte";
  import { copiesShown, makerLine, type CopiesShown } from "../library/previewCopy";

  const POLL_MS = 5000;

  let st = $state.raw<PreviewCopies | null>(null);
  let elsewhere = $state<string | null>(null);
  let problem = $state<string | null>(null);
  let busy = $state(false);

  function client(): CodexClient | null {
    const conn = session.conn;
    return conn && siteState.has("codex") ? new CodexClient(conn.rest) : null;
  }

  async function refresh() {
    const c = client();
    if (!c) return;
    let shown: CopiesShown;
    try {
      shown = copiesShown({ st: await c.previewCopies() });
    } catch (e) {
      if (e instanceof ApiRequestError && e.code === "codexElsewhere") shown = copiesShown({ elsewhere: e.codex?.name ?? "the site's Codex box" });
      else shown = copiesShown({ problem: e instanceof Error ? e.message : String(e) });
    }
    st = shown.st;
    elsewhere = shown.elsewhere;
    problem = shown.problem;
  }

  onMount(() => {
    void refresh();
    const t = setInterval(() => void refresh(), POLL_MS);
    return () => clearInterval(t);
  });

  async function setOn(on: boolean) {
    const c = client();
    if (!c || busy) return;
    busy = true;
    try {
      const v = await sitePage.admin(on ? "Turning preview copies on" : "Turning preview copies off", () => c.setPreviewCopies(on));
      if (v) st = v;
    } finally {
      busy = false;
    }
  }

  let line = $derived(st ? makerLine(st) : null);
</script>

{#if elsewhere}
  <section class="card"><span class="meta">Preview copies are made on {elsewhere}, where the media library is. Change the setting there.</span></section>
{:else if st && line}
  <section class="card" data-testid="preview-copies">
    <div class="head"><h2>Preview copies</h2></div>
    <p class="meta">The Codex makes a small copy of each video (at most {st.height} lines) so the Library, on any computer, can play it quickly without the full original. Outputs always play the original.</p>
    <div class="grid">
      <span class="lab">Copies</span>
      <Switch label="Make preview copies" showLabel checked={st.on} disabled={busy} onchange={(v) => void setOn(v)} />
    </div>
    <span class:err={line.problem} class:meta={!line.problem} data-testid="preview-copies-state">{line.text}</span>
  </section>
{:else if problem}
  <section class="card"><span class="meta">Preview copies: {problem}</span></section>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  .grid {
    display: grid;
    grid-template-columns: 140px minmax(0, 420px);
    gap: 8px 14px;
    align-items: center;
  }
  .lab {
    color: var(--text-label);
  }
  .meta {
    color: var(--text-meta);
  }
  p.meta {
    margin: 0;
    line-height: 1.45;
  }
  .err {
    color: var(--live);
  }
</style>
