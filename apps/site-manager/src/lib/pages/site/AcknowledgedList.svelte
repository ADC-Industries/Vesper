<script lang="ts">
  // "Acknowledged (2)", folded: the alerts somebody acknowledged, each with who and when, and
  // Undo for admins. Under a machine's Problems and on Overview; nothing while there are none.
  import { Button } from "@vesper/ui";
  import type { AcknowledgedLine } from "@vesper/client/site";
  import { useSite } from "../../site/host";
  import { formatWhen } from "./logic";

  let {
    lines,
    canAdmin,
    now,
    named = false,
  }: {
    lines: AcknowledgedLine[];
    canAdmin: boolean;
    now: number;
    /** Each line names its machine. */
    named?: boolean;
  } = $props();
  const { page: site } = useSite();

  let busy = $state(false);
  async function undo(l: AcknowledgedLine) {
    busy = true;
    await site.undoAcknowledge(l.keys);
    busy = false;
  }
</script>

{#if lines.length}
  <details data-testid="acknowledged">
    <summary>Acknowledged ({lines.length})</summary>
    {#each lines as l (l.keys[0])}
      <div class="line" data-testid="acknowledged-alert">
        <span>{named && l.machine ? `${l.machine}: ` : ""}{l.text}</span>
        <span class="st-meta">Acknowledged by {l.by}, {formatWhen(l.at, now)}</span>
        {#if canAdmin}
          <span class="st-grow"></span>
          <Button size="sm" disabled={busy} onclick={() => void undo(l)} title="It counts as open again" aria-label={`Undo: ${l.text}`}>Undo</Button>
        {/if}
      </div>
    {/each}
  </details>
{/if}

<style>
  summary {
    width: fit-content;
    cursor: pointer;
    color: var(--text-label);
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
    margin-top: 4px;
    color: var(--text-label);
  }
</style>
