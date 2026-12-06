<script lang="ts">
  // The review's warnings, and the "I understand" its removal of the server needs.
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let r = $derived(wz.review);
</script>

{#if r?.warnings?.length}
  <div role="alert" class="alert bad">
    <span class="t">{r.warnings.join(" ")}</span>
    {#if r.needsConfirm}
      <label class="row" style="color:var(--text)"
        ><input type="checkbox" data-act="warn-ok" checked={wz.warnOk} onchange={(e) => (wz.warnOk = e.currentTarget.checked)} style="accent-color:var(--accent);width:16px;height:16px" />I
        understand. Remove the Vesper server from this PC.</label
      >
    {/if}
  </div>
{/if}
