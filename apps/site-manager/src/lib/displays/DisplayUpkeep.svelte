<script lang="ts">
  // A display machine's upkeep, opened from its row in Devices: its program and version, its
  // address, what its IDN Node did with its sites, and its diagnostics fetched from it now. A
  // display driven through the site (an Android display) has no address or diagnostics here.
  import type { MosaicBox } from "$protocol";
  import type { DisplaysState } from "./displays.svelte";
  import { boxProduct, boxSiteText } from "./displays";
  import AddressForm from "./AddressForm.svelte";
  import BoxDiagnostics from "./BoxDiagnostics.svelte";

  let { box, displays }: { box: MosaicBox; displays: DisplaysState } = $props();
  let sites = $derived(boxSiteText(box));
</script>

<div class="upkeep" data-testid="display-upkeep">
  <div class="st-row"><span class="st-strong">{boxProduct(box)}</span>{#if box.problem}<span class="st-problem">{box.problem}</span>{/if}</div>
  {#if sites}<p class={box.siteNotice?.auto || box.siteNotice?.kind === "revoked" ? "st-problem" : "st-note"} data-testid="display-sites">{sites}</p>{/if}
  {#if box.viaSite}
    <span class="st-meta">What it shows is in Vesper Oriel, under Screens.</span>
  {:else}
    <AddressForm {box} {displays} />
    <BoxDiagnostics {displays} machine={box.machine} name={box.name} />
    <span class="st-meta">What its screens show, their sound and their power are in Vesper Oriel, under Screens.</span>
  {/if}
</div>

<style>
  .upkeep {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 4px 0;
  }
</style>
