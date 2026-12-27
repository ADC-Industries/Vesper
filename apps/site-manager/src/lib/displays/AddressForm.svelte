<script lang="ts">
  // A display machine's address: where the site sees it, or the one an admin set by hand.
  import type { MosaicBox } from "$protocol";
  import { Button } from "@vesper/ui";
  import type { DisplaysState } from "./displays.svelte";
  import { addressDraft, addressNote } from "./displays";

  let { box, displays }: { box: MosaicBox; displays: DisplaysState } = $props();
  /** What is being typed (null: the stored one shows). */
  let draft = $state<string | null>(null);
  let busy = $state(false);

  async function set(address: string) {
    busy = true;
    if (await displays.setAddress(box.machine, address)) draft = null;
    busy = false;
  }
</script>

<form
  class="st-row"
  data-testid="display-address"
  onsubmit={(e) => {
    e.preventDefault();
    void set(draft ?? addressDraft(box));
  }}
>
  <label class="addr">Address<input type="text" placeholder={box.address ?? "From the site"} value={draft ?? addressDraft(box)} oninput={(e) => (draft = e.currentTarget.value)} aria-label={`${box.name}'s address`} spellcheck="false" /></label>
  <Button size="sm" type="submit" disabled={busy || draft === null}>Set address</Button>
  {#if box.addressFrom === "admin"}<Button size="sm" disabled={busy} onclick={() => void set("")}>Use the site's</Button>{/if}
  <span class="st-meta">{box.address ? `${box.address} · ` : ""}{addressNote(box)}</span>
</form>

<style>
  .addr {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .addr input {
    width: 220px;
  }
</style>
