<script lang="ts">
  // The top bar's format dialog from the owner's design (TranseptFormat): the same controls as
  // Config ▸ Output, compact. Admins pick and save (a change that restarts the running engine
  // asks first, in the footer); operators see the format, read-only. A refusal while the
  // output is locked shows the server's words.
  import Lock from "lucide-svelte/icons/lock";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import type { TranseptFormat } from "$protocol";
  import { session } from "./session.svelte";
  import { output } from "./output.svelte";
  import { DEFAULT_FORMAT, formatChange, formatDiffers, formatSummary, restartText } from "./format";
  import { formatText } from "./logic";
  import FormatControls from "./FormatControls.svelte";
  import { verticalBlocked } from "./vertical";
  import { streams } from "./streams.svelte";
  import { configLock } from "./streams";

  let { onclose }: { onclose: () => void } = $props();

  let t = $derived(session.transept);
  let canEdit = $derived(session.role === "admin");
  let draft = $state.raw<TranseptFormat | null>(null);
  let shown = $derived(draft ?? t?.format ?? DEFAULT_FORMAT);
  let change = $derived(formatChange(t, shown));
  let differs = $derived(formatDiffers(t));
  /** The restart asked about (the second press confirms). */
  let confirming = $state(false);
  /** While something streams or records the format can't change (the streams' `busy`). */
  let busyLock = $derived(configLock("output", streams.status));

  function pick(f: TranseptFormat) {
    draft = f;
    confirming = false;
  }

  async function use() {
    if (change === "none") return onclose();
    if (change === "restart" && !confirming) {
      confirming = true;
      return;
    }
    if (await output.save(shown)) onclose();
    confirming = false;
  }
</script>

<Dialog title="Output format" width={760} escape {onclose}>
  <div class="body" data-testid="format-dialog">
    <p class="intro">
      {canEdit ? "Pick what the program looks like. You can change it later, but not while you're live." : "What the program looks like. Only a site admin changes it."}
    </p>
    {#if busyLock ?? output.lock}
      <div class="lock" role="status" data-testid="format-lock">{busyLock ?? output.lock}</div>
    {/if}
    {#if differs}
      <p class="differs" role="status">{differs}</p>
    {/if}
    <FormatControls value={shown} onchange={pick} disabled={!canEdit || output.busy || !!busyLock} compact compositor={t?.compositor}
    vertical={t?.vertical?.enabled ?? false}
    verticalBlocked={verticalBlocked({ canEdit, resolution: shown.resolution, busy: !!busyLock }) ?? (output.busy ? "Saving…" : null)}
    onvertical={(on) => void output.vertical(on)}
    mode={t?.vertical?.mode ?? "follow"}
    onmode={(m) => void output.vertical(true, m)} />
    {#if confirming}
      <p class="restart" role="alert" data-testid="format-restart">{restartText(shown)}</p>
    {/if}
  </div>
  {#snippet footer()}
    <span class="summary">
      {#if !canEdit}<Lock size={14} aria-hidden="true" />{/if}{formatSummary(shown, t?.vertical?.enabled)}
    </span>
    <div class="spacer"></div>
    {#if canEdit}
      <Button onclick={onclose}>Cancel</Button>
      <Button variant="primary" disabled={output.busy || !!busyLock} onclick={() => void use()} data-testid="format-use">
        {confirming ? `Restart in ${formatText(shown)}` : "Use this format"}
      </Button>
    {:else}
      <Button onclick={onclose}>Close</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .intro {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  .lock {
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: #2a2614;
    border: 1px solid #4a4220;
    color: #e4d27a;
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .differs {
    margin: 0;
    padding: 8px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--accent-dim);
    font-size: var(--fs-sm);
  }
  .restart {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: #2a2614;
    border: 1px solid #4a4220;
    color: #e4d27a;
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .summary {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
  }
  .spacer {
    flex: 1;
  }
</style>
