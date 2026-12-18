<script lang="ts">
  // The mark on a document (and its row) that waits for a choice between this campus's version
  // and another campus's ("2 versions"), or is held because a newer Vesper saved it ("Held").
  // A click shows the choice dialog. Inside row buttons, so it is a span with the button role.
  // `compact`: an icon only, for the narrow sidebar rows.
  import GitCompareArrows from "lucide-svelte/icons/git-compare-arrows";
  import Clock from "lucide-svelte/icons/clock";
  import { contentChoices } from "../state/contentChoices.svelte";

  let { id, compact = false }: { id: string; compact?: boolean } = $props();
  const entry = $derived(contentChoices.of(id));

  function open(e: Event) {
    e.preventDefault();
    e.stopPropagation();
    contentChoices.show(id);
  }
  function key(e: KeyboardEvent) {
    if (e.key === "Enter" || e.key === " ") open(e);
  }
</script>

{#if entry}
  <span
    class="badge"
    class:held={entry.type === "held"}
    class:compact
    aria-label={entry.type === "held" ? "Held: saved by a newer Vesper" : "2 versions: choose which to keep"}
    role="button"
    tabindex="0"
    data-testid="choice-badge"
    title={entry.type === "held" ? "Saved by a newer Vesper: update this server to open it" : "Another campus has a different version: choose which to keep"}
    onclick={open}
    onkeydown={key}
    onpointerdown={(e) => e.stopPropagation()}
    >{#if compact}{#if entry.type === "held"}<Clock size={11} strokeWidth={2.4} />{:else}<GitCompareArrows size={11} strokeWidth={2.4} />{/if}{:else}{entry.type === "held" ? "Held" : "2 versions"}{/if}</span
  >
{/if}

<style>
  .badge {
    flex: none;
    display: inline-flex;
    align-items: center;
    height: 16px;
    padding: 0 6px;
    margin-left: 6px;
    border-radius: var(--r-pill);
    background: var(--accent);
    color: var(--text-strong);
    font-size: var(--fs-2xs);
    font-weight: 700;
    line-height: 1;
    cursor: pointer;
    white-space: nowrap;
    vertical-align: middle;
  }
  .badge.compact {
    width: 18px;
    padding: 0;
    justify-content: center;
    margin-left: 4px;
  }
  .badge.compact :global(svg) {
    color: inherit;
  }
  .badge.held {
    background: var(--surface-overlay);
    color: var(--text-2);
  }
  .badge:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
