<script lang="ts">
  // The Switcher's captions control, under Program: on and off (operators), where they go, the
  // newest line, and a line typed by hand (Enter sends; Space and Enter never cut or take while
  // typing here). Admins set captions up in Config ▸ Captions.
  import Captions from "lucide-svelte/icons/captions";
  import Send from "lucide-svelte/icons/send-horizontal";
  import Settings from "lucide-svelte/icons/settings";
  import Switch from "@vesper/ui/Switch.svelte";
  import Button from "@vesper/ui/Button.svelte";
  import type { TranseptCaptionsStatus } from "$protocol";
  import { session } from "./session.svelte";
  import { CAPTION_TEXT_MAX, captionsControl, cleanLine } from "./captions";
  import * as cap from "./captionsActions";

  let { captions, running }: { captions: TranseptCaptionsStatus | undefined; running: boolean } = $props();

  let ctl = $derived(captionsControl(captions, running, session.role));
  let text = $state("");
  let busy = $state(false);
  let clean = $derived(cleanLine(text));

  async function send(e: SubmitEvent) {
    e.preventDefault();
    if (!clean || busy || !ctl.canType) return;
    busy = true;
    const r = await cap.typeLine(clean);
    busy = false;
    if (r) text = "";
  }

</script>

{#if ctl.shown && captions}
  <div class="captions" class:on={captions.on} data-testid="captions-control">
    <span class="lead"><Captions size={16} strokeWidth={1.8} aria-hidden="true" /><span class="nm">Captions</span></span>
    <Switch label="Captions on" checked={captions.on} disabled={!ctl.canToggle} onchange={(v) => void cap.setOn(v)} data-testid="captions-on" />
    {#if ctl.setUp}
      <span class="where" title="Where captions go: set up in Config ▸ Captions">{ctl.where}</span>
      <span class="line" class:empty={!ctl.line} title={ctl.line} data-testid="captions-line">{ctl.line || (captions.on ? "Waiting for a line…" : "Off")}</span>
      <form class="type" onsubmit={send}>
        <input
          type="text"
          placeholder={captions.settings.source === "manual" ? "Type a line" : "Type a line (fallback)"}
          aria-label="Type a caption line"
          maxlength={CAPTION_TEXT_MAX}
          disabled={!ctl.canType || busy}
          bind:value={text}
          onkeydown={(e) => e.key === "Escape" && (e.currentTarget as HTMLInputElement).blur()}
          data-testid="captions-text"
        />
        <Button size="sm" type="submit" icon={Send} iconOnly aria-label="Send the line" disabled={!ctl.canType || !clean || busy} />
      </form>
    {:else}
      <span class="line empty">Not set up yet</span>
      {#if session.role === "admin"}
        <Button size="sm" variant="ghost" icon={Settings} onclick={() => session.openConfig("captions")}>Set up</Button>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .captions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    height: 34px;
    padding: 0 8px 0 10px;
    border-radius: var(--r);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .captions.on {
    border-color: var(--line-strong);
  }
  .lead {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-label);
    font-size: var(--fs-sm);
    font-weight: 700;
  }
  .where {
    flex: none;
    padding: 1px 7px;
    border-radius: var(--r-pill);
    background: var(--surface-raised);
    color: var(--text-label);
    font-size: var(--fs-xs);
    font-weight: 700;
    white-space: nowrap;
  }
  .line {
    flex: 1;
    min-width: 60px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-sm);
    color: var(--text);
  }
  .line.empty {
    color: var(--text-faint);
  }
  .type {
    flex: 0 1 240px;
    min-width: 120px;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .type input {
    flex: 1;
    min-width: 0;
    height: 26px;
    font-size: var(--fs-sm);
  }
  @media (max-width: 1500px) {
    .nm {
      display: none;
    }
  }
</style>
