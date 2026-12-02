<script lang="ts">
  // Diagnostics: IDN's network checks, explained, with the Launcher's status and Copy report.
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  const MARK: Record<string, string> = { ok: "✓", warning: "!", failed: "✕", problem: "✕", skipped: "–", info: "·" };
  const GROUP_STATE: Record<string, string> = { ok: "OK", skipped: "Not checked", warning: "Worth fixing", failed: "Needs fixing" };
  let d = $derived(st.diag.data);
  let doc = $derived(d?.doctor);
  let title = $derived(st.diag.running ? "Checking…" : doc ? doc.headline : "Check this PC");
  // Run once when the tab opens without a report.
  $effect(() => {
    if (!st.diag.data && !st.diag.running && !st.diag.error) void st.runDiagnostics();
  });
</script>

<div class="row" style="gap:10px">
  <div class="col grow" style="gap:2px;min-width:200px">
    <span style="font-size:15px;font-weight:700">{title}</span><span style="color:var(--label);font-size:12px"
      >Checks this PC and the network, and explains anything it finds in plain language.</span
    >
  </div>
  <button type="button" class="btn sm" data-act="diag-copy" disabled={!d} onclick={() => void st.act(() => st.copyDiagnostics())}>Copy report</button><button
    type="button"
    class="btn pri sm"
    data-act="diag-run"
    disabled={st.diag.running}
    onclick={() => void st.runDiagnostics()}>{st.diag.running ? "Checking…" : d ? "Check again" : "Run checks"}</button
  >
</div>
{#if st.diag.copied}<span role="status" class="c-ok" style="font-size:12px">Report copied. Paste it into a message for support.</span>{/if}
{#if !d || !doc}
  {#if st.diag.error}<div role="alert" class="alert bad"><span class="b">{st.diag.error}</span></div>
  {:else}<div class="wait" style="padding:24px"><span class="spin" aria-hidden="true"></span><p class="p">Checking this PC and the network. This takes a few seconds.</p></div>{/if}
{:else}
  {#if doc.problem}<div role="alert" class="alert warn"><span class="b">{doc.problem}</span></div>{/if}
  {#each doc.groups as g, gi (gi)}
    <div class="card check {g.status}">
      <span class="glyph {g.status}" aria-hidden="true">{MARK[g.status] ?? "·"}</span>
      <div class="col grow" style="gap:4px">
        <span class="ttl"
          >{g.title}
          <span style="font-weight:500" class={g.status === "ok" ? "c-ok" : g.status === "warning" ? "c-work" : g.status === "failed" ? "c-bad" : "c-off"}>· {GROUP_STATE[g.status] ?? g.status}</span></span
        >
        <span class="txt">{g.about}</span>
        {#if g.checks.filter((c) => c.status !== "ok" || g.status === "ok").length}
          <ul>
            {#each g.checks as c, ci (ci)}
              <li><b>{c.title}{c.subject ? ` (${c.subject})` : ""}:</b> {c.explanation}{#if c.fix}{" "}<span class="c-upd">Fix: {c.fix}</span>{/if}</li>
            {/each}
          </ul>
        {/if}
      </div>
    </div>
  {/each}
  <span class="cap" style="margin-top:6px">This PC</span>
  <div class="kv">
    {#each d.launcher as [k, v, bad], i (i)}<span>{k}</span><span class="v" class:c-bad={bad}>{v}</span>{/each}
  </div>
{/if}
