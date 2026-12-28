<script lang="ts">
  // "Leave the site?": what is kept, what stops, and how to come back.
  import { onMount } from "svelte";
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let site = $derived(L.siteName(st.ov));
  let cancel = $state<HTMLButtonElement | null>(null);
  onMount(() => cancel?.focus());
</script>

<div class="scrim">
  <div role="alertdialog" aria-modal="true" aria-labelledby="dlg-t" aria-describedby="dlg-w" class="dialog">
    <h2 id="dlg-t">Leave {site}?</h2>
    <p id="dlg-w" class="warn">Once this PC leaves, the only way back is to join again and be approved.</p>
    <div class="col" style="font-size:12.5px;gap:5px">
      {#each [["Kept", "c-ok", "Vesper stays installed on this PC, with its settings."], ["Stops", "c-work", `This PC gets no updates from ${site}'s server and stops reporting to it.`], ["After", "c-off", "To come back, this PC has to ask to join again and be approved in Vesper Site Manager."]] as [t, c, x] (t)}
        <div class="row" style="flex-wrap:nowrap;gap:10px;align-items:baseline"><span class={c} style="flex:none;width:60px;font-weight:700">{t}</span><span style="color:var(--text-3)">{x}</span></div>
      {/each}
    </div>
    <div class="row" style="justify-content:flex-end">
      <button type="button" class="btn" data-act="dlg-cancel" id="dlg-cancel" bind:this={cancel} onclick={() => (st.dialog = null)}>Cancel</button><button
        type="button"
        class="btn danger"
        data-act="leave"
        onclick={() => void st.act(() => st.leave())}>Yes, leave the site</button
      >
    </div>
  </div>
</div>
