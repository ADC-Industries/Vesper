<script lang="ts">
  // An app the server on this PC goes without for now (the window's Products, the setup's last
  // page): why it isn't here and what happens by itself, "Install now" (which asks first while a
  // service or a recording is on), its progress, and why a try that was asked for failed.
  import * as L from "./logic";
  import type { LauncherState } from "./state.svelte";
  import type { MissingApp } from "./types";

  let { st, m }: { st: LauncherState; m: MissingApp } = $props();
  let ui = $derived(st.cardUi[m.product] ?? {});
  let tile = $derived(L.tile(m.product, m.name));
  let c = $derived(L.missingCard(m, st.ov?.run, ui));
</script>

<section class="card prod" aria-label={m.name} data-product={m.product} data-testid="missing-app">
  <div class="top">
    <span class="tile" style="background:{tile[1]}" aria-hidden="true">{tile[0]}</span>
    <div class="col grow" style="gap:2px"><span class="nm">{m.name}</span><span class="what">{m.what}</span></div>
    <span class="state c-{c.busy ? 'work' : 'off'}" role="status"><span class="dot {c.busy ? 'work' : 'off'}" aria-hidden="true"></span>{c.state}</span>
  </div>
  {#if c.busy}
    <div class="bar" role="progressbar" aria-label={m.name} aria-valuemin="0" aria-valuemax="100" aria-valuenow={c.pct}><div class="work" style="width:{c.pct}%"></div></div>
  {/if}
  {#if ui.asking && !c.busy}
    <div class="panel ask" role="group" aria-label="Install {m.name} now?">
      <span class="t">Install {m.name} now?</span><span class="b"
        >A service or a recording is on right now on this PC. The server keeps running, but installing can make this PC slower for a minute or two.</span
      >
      <div class="row">
        <button type="button" class="btn pri sm" data-act="install-now-yes" onclick={() => void st.act(() => st.installNow(m.product, true))}>Install now</button><button
          type="button"
          class="btn sm"
          data-act="install-now-no"
          onclick={() => (st.cardUi[m.product] = {})}>Not now</button
        >
      </div>
    </div>
  {:else if c.failed}
    <div role="alert" class="panel warn"><span class="t">{m.name} couldn't be installed</span><span class="b">{m.note}</span></div>
  {/if}
  <div class="acts">
    <span class="note">{c.note}</span>
    {#if !c.busy && !ui.asking}<button type="button" class="btn pri sm" data-act="install-now" onclick={() => void st.act(() => st.installNow(m.product))}>Install now</button>{/if}
  </div>
</section>
