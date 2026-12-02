<script lang="ts">
  // Logs: a product's last 500 lines, to copy for support.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let list = $derived(st.ov!.status.products.filter((p) => L.hasLog(st.ov, p.product)));
  let pre = $state<HTMLPreElement | null>(null);
  $effect(() => {
    if (!st.logs.product && list.length) {
      st.logs.product = list[0]!.product;
      void st.loadLogs();
    }
  });
  // The newest lines in view once read.
  $effect(() => {
    void st.logs.text;
    if (pre && !st.logs.loading) pre.scrollTop = pre.scrollHeight;
  });
</script>

<div class="row">
  <div role="radiogroup" aria-label="Show the log of" class="seg">
    {#each list as p (p.product)}
      <button
        type="button"
        role="radio"
        aria-checked={st.logs.product === p.product}
        data-act="log-pick"
        data-v={p.product}
        onclick={() => {
          st.logs.product = p.product;
          void st.loadLogs();
        }}>{p.name}</button
      >
    {/each}
  </div>
  <span class="grow"></span><button type="button" class="btn sm" data-act="log-refresh" onclick={() => void st.loadLogs()}>Refresh</button><button
    type="button"
    class="btn pri sm"
    data-act="log-copy"
    onclick={() => void st.act(() => st.copyLogs())}>Copy for support</button
  >
</div>
<!-- (Focusable: scrolled with the keyboard.) -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="card"><pre class="logtext" id="logtext" tabindex="0" aria-label="Log" bind:this={pre}>{st.logs.loading ? "Reading…" : st.logs.text || "(the log is empty)"}</pre></div>
<span class="hint">The last 500 lines. Copy them into a message for support when something goes wrong.</span>
