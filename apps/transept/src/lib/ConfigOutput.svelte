<script lang="ts">
  // Config ▸ Output: the program's size and frame rate (`PUT /api/v1/transept/format`, admins;
  // operators read it), with a confirmation when the change restarts a running engine, the
  // format set against the one the engine runs at while they differ, and the compositor's note;
  // below, the multiview's layout (./ConfigMultiview, saved at once).
  import Lock from "lucide-svelte/icons/lock";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import type { TranseptFormat } from "$protocol";
  import { session } from "./session.svelte";
  import { output } from "./output.svelte";
  import { DEFAULT_FORMAT, formatChange, formatDiffers, formatSummary, restartText } from "./format";
  import { formatText } from "./logic";
  import FormatControls from "./FormatControls.svelte";
  import ConfigMultiview from "./ConfigMultiview.svelte";
  import { verticalBlocked } from "./vertical";
  import { streams } from "./streams.svelte";
  import { unsaved } from "./unsaved.svelte";

  let t = $derived(session.transept);
  let canEdit = $derived(session.role === "admin");
  /** The admin's pick before it's saved; null: the format set. */
  let draft = $state.raw<TranseptFormat | null>(null);
  let shown = $derived(draft ?? t?.format ?? DEFAULT_FORMAT);
  let change = $derived(formatChange(t, shown));
  let differs = $derived(formatDiffers(t));
  let confirming = $state(false);
  /** Something streams or records: the server refuses a format change (the Config page's lock banner says why). */
  let locked = $derived(streams.live);

  async function save() {
    if (change === "none") return;
    if (change === "restart" && !confirming) {
      confirming = true;
      return;
    }
    if (await output.save(shown)) draft = null;
    confirming = false;
  }

  // Another section or page with a format picked: asked first. Save restarting the engine asks
  // that here first (and stays).
  $effect(() =>
    unsaved.register({
      what: () => "the program format",
      dirty: () => canEdit && !!draft && change !== "none",
      save: async () => {
        if (change === "restart") {
          confirming = true;
          return false;
        }
        await save();
        return !draft;
      },
      discard: () => (draft = null),
    }),
  );
</script>

<div class="output" data-testid="config-output">
  {#if !canEdit}
    <span class="readonly" data-testid="output-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin changes the output. You can see it here.</span>
  {/if}
  {#if differs}
    <p class="differs" role="status" data-testid="format-differs">{differs}</p>
  {/if}
  <FormatControls value={shown} onchange={(f) => (draft = f)} disabled={!canEdit || output.busy || locked} compositor={t?.compositor}
    vertical={t?.vertical?.enabled ?? false}
    verticalBlocked={verticalBlocked({ canEdit, resolution: shown.resolution, busy: locked }) ?? (output.busy ? "Saving…" : null)}
    onvertical={(on) => void output.vertical(on)}
    mode={t?.vertical?.mode ?? "follow"}
    onmode={(m) => void output.vertical(true, m)} />
  {#if canEdit}
    <div class="bar">
      <span class="summary">{formatSummary(shown, t?.vertical?.enabled)}</span>
      {#if change === "restart"}
        <span class="quiet">Saving restarts the engine: program blinks.</span>
      {:else if change === "save"}
        <span class="quiet">{t?.running ? "The engine already runs at this format: saving keeps it." : "It applies when the engine next starts."}</span>
      {/if}
      <div class="spacer"></div>
      <Button icon={RotateCcw} disabled={!draft || output.busy} onclick={() => (draft = null)}>Revert</Button>
      <Button variant="primary" disabled={change === "none" || output.busy || locked} onclick={() => void save()} data-testid="output-save">Use this format</Button>
    </div>
  {/if}
  <ConfigMultiview />
</div>

{#if confirming}
  <Dialog title={`Restart the engine in ${formatText(shown)}?`} width={460} escape onclose={() => (confirming = false)}>
    <p class="confirm">{restartText(shown)}</p>
    <p class="confirm quiet">Do it between services, or when nothing is going out.</p>
    {#snippet footer()}
      <Button onclick={() => (confirming = false)}>Cancel</Button>
      <Button variant="primary" disabled={output.busy} onclick={() => void save()} data-testid="output-restart">Restart in {formatText(shown)}</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .output {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 1000px;
  }
  .readonly {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .differs {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--accent-dim);
    color: var(--text);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .summary {
    font-weight: 700;
  }
  .quiet {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .spacer {
    flex: 1;
  }
  .confirm {
    margin: 0 0 8px;
    color: var(--text-2);
    line-height: 1.5;
  }
</style>
