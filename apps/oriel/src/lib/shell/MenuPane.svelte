<script lang="ts">
  // One pane of menu items, as the Oriel menu draws them: rows with a check column, the label and
  // the shortcut (or a dimmed note such as "coming later"), disabled rows with their reason as
  // the tooltip, separators and headers. The Oriel menu shows it beside its categories; a menu
  // button (MenuButton.svelte) shows it on its own (`standalone`: the menu's box around it).
  // Keys and highlighting stay with the owner (menu.ts): this only draws and reports.
  import Check from "lucide-svelte/icons/check";
  import type { MenuItem } from "./menu";

  let {
    items,
    hot = -1,
    label,
    standalone = false,
    testidPrefix,
    onhover,
    onpick,
  }: {
    items: MenuItem[];
    /** The highlighted row (-1: none). */
    hot?: number;
    label?: string;
    standalone?: boolean;
    /** Rows get `data-testid="<prefix>-<item id>"`. */
    testidPrefix?: string;
    onhover: (i: number) => void;
    onpick: (i: number) => void;
  } = $props();

  function noteOf(it: MenuItem): string {
    return it.type === "item" ? (it.note ?? it.shortcut ?? "") : "";
  }
</script>

<div class="items" class:box={standalone} role={standalone ? "menu" : "group"} aria-label={label}>
  {#each items as it, i (i)}
    {#if it.type === "separator"}
      <div class="sep" role="separator"></div>
    {:else if it.type === "header"}
      <div class="hdr" role="presentation">{it.label}</div>
    {:else}
      <button
        role={it.checked === undefined ? "menuitem" : "menuitemcheckbox"}
        class="it"
        class:hot={hot === i}
        class:dis={it.disabled}
        aria-disabled={it.disabled ? "true" : undefined}
        aria-checked={it.checked === undefined ? undefined : it.checked}
        title={it.title}
        tabindex="-1"
        data-item={i}
        data-testid={testidPrefix ? `${testidPrefix}-${it.id}` : undefined}
        onpointerenter={() => onhover(i)}
        onclick={() => onpick(i)}
      >
        <span class="ck">{#if it.checked}<Check size={14} strokeWidth={2.4} />{/if}</span>
        <span class="lbl">{it.label}</span>
        <span class="sc" class:later={!!it.note}>{noteOf(it)}</span>
      </button>
    {/if}
  {/each}
</div>

<style>
  .items {
    width: 300px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    max-height: min(520px, calc(100vh - 80px));
    overflow-y: auto;
  }
  /* On its own: the Oriel menu's box. */
  .box {
    background: var(--surface-raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-card);
    box-shadow: var(--shadow-menu);
  }
  .it {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: var(--fs);
    flex: none;
  }
  .it.hot:not(.dis),
  .it:focus-visible {
    background: var(--accent-sel);
    outline: none;
  }
  .it.dis {
    color: var(--text-disabled);
    cursor: default;
  }
  .ck {
    width: 14px;
    flex: none;
    display: grid;
    place-items: center;
    color: var(--accent-ring);
  }
  .lbl {
    flex: 1;
    white-space: nowrap;
  }
  .sc {
    color: var(--text-meta);
    font-size: 11.5px;
    white-space: nowrap;
  }
  .sc.later {
    font-style: italic;
    color: var(--text-disabled);
  }
  .sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--line-strong);
    flex: none;
  }
  .hdr {
    padding: 8px 10px 3px 32px;
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
    flex: none;
  }
</style>
