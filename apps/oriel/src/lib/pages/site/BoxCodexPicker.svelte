<script lang="ts">
  // Site ▸ Devices: which Codex a Vesper box shows (several Codexes in one site): the site
  // server's (the default for a newly joined box), its own, or another box's own. Only for the
  // boxes the site's server has heard from; nothing for other machines, or off the site's server.
  import { onMount } from "svelte";
  import { Select } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { boxCodexOf } from "../../site/boxCodex.svelte";
  import { boxCodexState, codexOptions } from "../../site/boxCodex";

  let { fingerprint }: { fingerprint: string } = $props();
  const { page } = useSite();
  const bc = boxCodexOf(page);
  onMount(() => void bc.load());

  let b = $derived(bc.of(fingerprint));
  let shown = $derived(b ? boxCodexState(b, bc.codexes) : null);
  let options = $derived(b ? codexOptions(b, bc.codexes) : []);
</script>

{#if b && shown}
  <span class="codex" data-testid="box-codex">
    <span class="lbl">Codex</span>
    <Select
      label={`Codex ${b.name} shows`}
      {options}
      value={b.codex}
      disabled={bc.busy === fingerprint}
      onchange={(v) => void bc.set(b!, v)}
    />
    <span class="st-meta" class:pending={shown.pending}>{shown.text}</span>
  </span>
{/if}

<style>
  .codex {
    display: inline-flex;
    gap: 8px;
    align-items: center;
    margin-top: 4px;
  }
  .lbl {
    font-size: 12px;
    color: var(--text-2);
  }
  .codex :global(.ui-select) {
    min-width: 170px;
    height: 26px;
    font-size: 12px;
  }
  .pending {
    color: var(--warn-text, var(--text-meta));
  }
</style>
