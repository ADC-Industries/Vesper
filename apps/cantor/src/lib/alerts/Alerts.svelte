<script lang="ts">
  // The desk's warnings under the header, on every page (in the layout: they never cover the
  // faders). A recording that stopped by itself stays until it is dismissed or a recording runs
  // again, in every window (the server keeps it); the others go once they are over.
  // One bar only, the worst warning's: more bars would push the faders and Mute off a low window.
  // "N more" lists the others over the page.
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import Button from "@vesper/ui/Button.svelte";
  import Popover from "@vesper/ui/Popover.svelte";
  import { recorder } from "../recordings/recorder.svelte";
  import { session } from "../session.svelte";
  import { alertsOf, type Alert } from "./alerts";

  // The bytes a second the recording writes, for how long the disk lasts.
  let rec = $derived(recorder.recording);
  let rate = $derived(rec && rec.seconds > 1 && rec.bytes > 0 ? rec.bytes / rec.seconds : null);
  let alerts = $derived(alertsOf(session.cantor, session.deskView, Date.now(), rate));
  let first = $derived(alerts[0]);
  let others = $derived(alerts.slice(1));

  let open = $state(false);
  $effect(() => {
    if (!others.length) open = false;
  });

  const dismiss = (id: number) => recorder.run(() => session.command([{ cmd: "recording_stopped_dismiss", body: { id } }]));
</script>

{#snippet words(a: Alert)}
  <TriangleAlert size={a.key === "stopped" ? 20 : 16} aria-hidden="true" />
  <p><strong>{a.title}</strong> {a.text}{#if a.key === "stopped"}{" "}<span class="why">{a.detail}</span>{/if}</p>
{/snippet}

{#if first}
  <div class="banner {first.level}">
    {#key first.key}
      <div class="words" role="alert" title={first.detail} data-testid={`alert-${first.key}`}>{@render words(first)}</div>
    {/key}
    {#if others.length}
      <div class="more" role="status">
        <Button
          size="sm"
          aria-expanded={open}
          aria-label={`${others.length} more: ${others.map((a) => a.title).join("; ")}`}
          onclick={() => (open = !open)}
          data-testid="alert-more">{others.length} more</Button
        >
        {#if open}
          <Popover onclose={() => (open = false)} align="right" width={560} label="More warnings">
            {#each others as a (a.key)}
              <div class="banner {a.level}" title={a.detail} data-testid={`alert-${a.key}`}>{@render words(a)}</div>
            {/each}
          </Popover>
        {/if}
      </div>
    {/if}
    {#if first.dismiss !== undefined}
      <Button size="sm" disabled={recorder.busy} onclick={() => dismiss(first.dismiss!)} data-testid="alert-dismiss">Dismiss</Button>
    {/if}
  </div>
{/if}

<style>
  .banner {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    color: var(--text-strong);
  }
  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .more {
    flex: none;
    position: relative;
  }
  .error {
    background: var(--danger-bg);
    border-bottom: 2px solid var(--danger);
  }
  .warning {
    background: color-mix(in srgb, var(--warn) 22%, var(--surface-panel));
    border-bottom: 1px solid var(--warn);
  }
  p {
    flex: 1;
    min-width: 0;
    margin: 0;
  }
  strong {
    margin-right: 6px;
  }
  .why {
    opacity: 0.75;
  }
</style>
