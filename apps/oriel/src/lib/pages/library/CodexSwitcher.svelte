<script lang="ts">
  // The Library's Codex switcher (several Codexes in one site), in the collections card: the
  // Codex the library is on, the site's other Codexes (the site server's and the boxes set to
  // show their own) with whether they answer, and switching to one (Oriel connects to its
  // server; this computer remembers the choice). Open from… copies items from another Codex
  // into this one.
  import { onMount } from "svelte";
  import Database from "lucide-svelte/icons/database";
  import Download from "lucide-svelte/icons/download";
  import { StatusDot } from "@vesper/ui";
  import { codexes } from "../../state/codexes.svelte";
  import { openFrom } from "../../state/openFrom.svelte";
  import { codexLine } from "../../server/siteCodexes";

  let { readOnly = false }: { readOnly?: boolean } = $props();
  onMount(() => void codexes.load());

  let current = $derived(codexes.current);
  let remembered = $derived(codexes.remembered);
</script>

<span class="cap gap">Codex</span>
<div class="codexes" role="group" aria-label="Codexes in the site" data-testid="codex-switcher">
  {#each codexes.list as c (c.serverId)}
    {@const here = c.serverId === current?.serverId}
    <button
      type="button"
      class="box"
      class:on={here}
      aria-pressed={here}
      disabled={codexes.busy || (!here && !c.online)}
      title={here ? "The library works in this Codex" : `Work in ${c.name}'s Codex`}
      onclick={() => void codexes.switchTo(c)}
    >
      <Database size={15} strokeWidth={1.8} aria-hidden="true" />
      <span class="bname">
        <span class="bn">{c.name}</span>
        <span class="bh">{codexLine(c)}</span>
      </span>
      {#if here}<span class="bstate">Library here</span>{:else}<StatusDot status={c.online ? "ok" : "off"} />{/if}
    </button>
  {:else}
    <span class="muted">{codexes.loading ? "Looking for the site's Codexes…" : "No Codex found."}</span>
  {/each}
</div>
{#if remembered}
  <span class="note">This computer works in <strong>{remembered.name}</strong>'s Codex. <button type="button" class="link inline" disabled={codexes.busy} onclick={() => void codexes.switchTo(remembered!)}>Switch back</button></span>
{/if}
{#if codexes.problem}<span class="note warn" role="alert">{codexes.problem}</span>{/if}
<span class="note">Each Vesper keeps its own Codex. Copy between them with Open from… and Send to….</span>
<button type="button" class="link" disabled={readOnly} onclick={() => openFrom.open()} data-testid="open-from"><Download size={13} strokeWidth={2} aria-hidden="true" /> Open from…</button>

<style>
  .cap {
    margin: 4px 0 0;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .codexes {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .box {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid transparent;
    border-radius: var(--r-sm);
    background: var(--surface-overlay);
    color: var(--text);
    text-align: left;
  }
  .box:hover:not(:disabled) {
    border-color: var(--accent-ring);
  }
  .box.on {
    background: var(--accent-sel);
  }
  .box:disabled:not(.on) {
    opacity: 0.6;
  }
  .bname {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .bn {
    font-size: 12.5px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bh {
    font-size: var(--fs-xs);
    color: var(--text-label);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bstate {
    font-size: 10.5px;
    font-weight: 600;
    color: var(--accent-link);
    white-space: nowrap;
  }
  .note {
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.4;
  }
  .note.warn {
    color: var(--danger-text);
  }
  .muted {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .link {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-link);
    font-size: var(--fs-sm);
  }
  .link.inline {
    display: inline;
    font-size: inherit;
  }
  .link:hover:not(:disabled) {
    color: var(--accent-link-hover);
    text-decoration: underline;
  }
</style>
