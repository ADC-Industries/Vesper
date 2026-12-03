<script lang="ts">
  // Maintenance ▸ Outputs: every output of this Vesper (`GET /outputs/status`) with its
  // screen, how it sends, whether it sends (or why not), the mode it delivers and its frame
  // counters. Read again every few seconds while shown.
  import { StatusDot } from "../../lib/ui";
  import type { AdminState } from "../admin.svelte";
  import { framesText, modeText, outputState, outputsSummary, transportText } from "../status";

  let { admin }: { admin: AdminState } = $props();
  let list = $derived(admin.outputs);
</script>

<div class="st-head">
  <h1>Outputs</h1>
  {#if list}<span class="sub" data-testid="outputs-summary">{outputsSummary(list)}</span>{/if}
</div>

{#if admin.outputsProblem && !list}
  <p class="st-problem">Couldn't read the outputs: {admin.outputsProblem}</p>
{:else if !list}
  <p class="st-empty">Reading…</p>
{:else}
  <div class="st-table-wrap">
    <table class="st" data-testid="outputs-table">
      <thead><tr><th>Output</th><th>Screen</th><th>State</th><th>Mode</th><th>Frames</th></tr></thead>
      <tbody>
        {#each list as o, i (o.binding ?? `cli-${i}`)}
          {@const st = outputState(o)}
          <tr data-testid="output-row">
            <td>
              <span class="st-two">
                <span class="st-strong">{o.name || "Output"}</span>
                <span class="st-meta">{transportText(o.transport)}{o.binding ? "" : " · from the command line"}</span>
              </span>
            </td>
            <td>
              <span class="st-two">
                <span>{o.screenName || "–"}</span>
                {#if o.live && !o.screenEnabled}<span class="st-meta">switched off</span>{/if}
              </span>
            </td>
            <td>
              <span class="st-two">
                <StatusDot status={st.tone} label={st.label} />
                {#if o.live?.detail}<span class="st-meta why">{o.live.detail}</span>{/if}
              </span>
            </td>
            <td class="num">{modeText(o)}</td>
            <td class="num">{framesText(o)}</td>
          </tr>
        {:else}
          <tr><td colspan="5" class="st-empty">No outputs set up. Add them in Vesper Oriel's Screens.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if admin.outputsProblem}<p class="st-problem">Couldn't read them again: {admin.outputsProblem}</p>{/if}
  <p class="st-note">Outputs are set up in Vesper Oriel (Screens). The counters count since the server started.</p>
{/if}

<style>
  .num {
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .why {
    max-width: 340px;
    white-space: normal;
  }
</style>
