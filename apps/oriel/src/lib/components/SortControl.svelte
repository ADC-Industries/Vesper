<script lang="ts">
  // A library list's sort button: the chosen field and direction (an icon, and the field's name
  // unless `compact`); a click opens the sort menu (fields, then the two directions). The choice
  // is the operator's own, remembered on this PC (state/listSorts).
  import ArrowDownAZ from "lucide-svelte/icons/arrow-down-a-z";
  import ArrowDownZA from "lucide-svelte/icons/arrow-down-z-a";
  import ArrowUpNarrowWide from "lucide-svelte/icons/arrow-up-narrow-wide";
  import ArrowDownWideNarrow from "lucide-svelte/icons/arrow-down-wide-narrow";
  import { SORT_FIELDS, sortLabel, sortMenu, type ListKind } from "../listSort";
  import { listSorts } from "../state/listSorts.svelte";
  import { shell } from "../state/shell.svelte";

  let { kind, compact = false }: { kind: ListKind; compact?: boolean } = $props();

  let cur = $derived(listSorts.get(kind));
  let field = $derived(SORT_FIELDS[kind].find((f) => f.value === cur.field) ?? SORT_FIELDS[kind][0]!);
  let text = $derived(field.type === "text");
  let label = $derived(`Sort: ${sortLabel(kind, cur)}`);

  function open(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    e.stopPropagation();
    shell.popover = null;
    shell.contextMenu = { x: r.left, y: r.bottom + 2, items: sortMenu(kind, cur, (s) => listSorts.set(kind, s)) };
  }
</script>

<button type="button" class="sort" class:compact title={label} aria-label={label} aria-haspopup="menu" data-testid={`sort-${kind}`} onclick={open}>
  {#if text}
    {#if cur.dir === "asc"}<ArrowDownAZ size={14} strokeWidth={1.9} aria-hidden="true" />{:else}<ArrowDownZA size={14} strokeWidth={1.9} aria-hidden="true" />{/if}
  {:else if cur.dir === "asc"}<ArrowUpNarrowWide size={14} strokeWidth={1.9} aria-hidden="true" />{:else}<ArrowDownWideNarrow size={14} strokeWidth={1.9} aria-hidden="true" />{/if}
  {#if !compact}<span class="f">{field.label}</span>{/if}
</button>

<style>
  .sort {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 24px;
    padding: 0 7px;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    background: var(--surface-raised);
    color: var(--text-2);
    font-size: var(--fs-xs);
    white-space: nowrap;
  }
  .sort.compact {
    width: 26px;
    padding: 0;
    justify-content: center;
  }
  .sort:hover {
    background: var(--surface-overlay);
    color: var(--text);
  }
  .sort:focus-visible {
    outline: 2px solid var(--accent-ring);
    outline-offset: 1px;
  }
</style>
