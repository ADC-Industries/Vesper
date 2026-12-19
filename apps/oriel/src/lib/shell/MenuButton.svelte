<script lang="ts">
  // A button that opens a menu below it, drawn as the Oriel menu's panes (MenuPane.svelte), kept
  // inside the window. Keys as in the Oriel menu (menu.ts): ↑/↓/Home/End move over the enabled
  // rows, Enter/Space run one, Esc closes (back to the button), Tab closes; a click outside or
  // the window losing focus closes it. The Library's Import button.
  import { tick } from "svelte";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import { Button } from "@vesper/ui";
  import { CLOSED, clickItem, hoverItem, menuKey, openMenu, type MenuItem, type MenuNav } from "./menu";
  import { shell } from "../state/shell.svelte";
  import MenuPane from "./MenuPane.svelte";

  let {
    label,
    items,
    title,
    testid,
    testidPrefix,
    onopen,
  }: {
    label: string;
    items: MenuItem[];
    title?: string;
    /** The button's `data-testid`. */
    testid?: string;
    /** The rows' `data-testid` prefix (MenuPane). */
    testidPrefix?: string;
    /** Called as it opens (to load what the items depend on). */
    onopen?: () => void;
  } = $props();

  let nav = $state<MenuNav>(CLOSED);
  let wrap = $state<HTMLElement | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let pos = $state<{ left: number; top: number } | null>(null);
  let menus = $derived([{ id: "menu", label, items }]);
  let isOpen = $derived(nav.open !== null);

  function button(): HTMLButtonElement | null {
    return wrap?.querySelector<HTMLButtonElement>("button.trigger") ?? null;
  }

  function open(keyboard: boolean) {
    shell.contextMenu = null;
    shell.popover = null;
    onopen?.();
    nav = openMenu(menus, 0, keyboard);
    shell.menuOpen = true;
    place();
    // Again once it is drawn (its own size), and the focus onto it.
    void tick().then(() => {
      place();
      focusCurrent();
    });
  }

  function close(refocus = false) {
    if (nav.open === null) return;
    nav = CLOSED;
    pos = null;
    shell.menuOpen = false;
    if (refocus) button()?.focus();
  }

  /** Below the button, its left edge on the button's, moved in to stay inside the window. */
  function place() {
    const b = button()?.getBoundingClientRect();
    if (!b) return;
    const w = pop?.offsetWidth ?? 300;
    const h = pop?.offsetHeight ?? 0;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const left = Math.max(8, Math.min(b.left, vw - w - 8));
    const below = b.bottom + 4;
    const top = h && below + h > vh - 8 ? Math.max(8, vh - h - 8) : below;
    pos = { left, top };
  }

  function focusCurrent() {
    const i = nav.path[0] ?? -1;
    if (i >= 0) pop?.querySelector<HTMLElement>(`[data-item="${i}"]`)?.focus();
    else pop?.focus();
  }

  function run(fn: (() => void) | undefined) {
    if (fn) queueMicrotask(fn);
  }

  function onKey(e: KeyboardEvent) {
    if (nav.open === null) return;
    // One pane: ← / → have nowhere to go.
    const r = e.key === "ArrowLeft" || e.key === "ArrowRight" ? { nav, handled: true } : menuKey(menus, nav, e.key);
    if (r.handled) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
    if (r.nav.open === null) {
      close(!r.run && e.key === "Escape");
      run(r.run);
      return;
    }
    nav = r.nav;
    queueMicrotask(focusCurrent);
  }

  function onPointerDown(e: PointerEvent) {
    if (nav.open !== null && wrap && !wrap.contains(e.target as Node)) close();
  }

  function onPick(i: number) {
    const r = clickItem(menus, nav, 0, i);
    if (r.nav.open === null) close();
    else nav = r.nav;
    run(r.run);
  }

  // Closed from elsewhere (another menu, a disconnect): forget it here too.
  $effect(() => {
    if (!shell.menuOpen && nav.open !== null) {
      nav = CLOSED;
      pos = null;
    }
  });
</script>

<svelte:window onkeydowncapture={onKey} onpointerdowncapture={onPointerDown} onblur={() => close()} onresize={() => isOpen && place()} />

<span class="mb" bind:this={wrap}>
  <Button
    size="sm"
    variant="outline"
    class="trigger"
    {title}
    aria-haspopup="menu"
    aria-expanded={isOpen}
    data-testid={testid}
    onclick={(e: MouseEvent) => (isOpen ? close() : open(e.detail === 0))}
  >
    {label}<ChevronDown size={14} strokeWidth={1.8} />
  </Button>
  {#if isOpen}
    <div class="pop" bind:this={pop} tabindex="-1" style:left={pos ? `${pos.left}px` : undefined} style:top={pos ? `${pos.top}px` : undefined} style:visibility={pos ? undefined : "hidden"}>
      <MenuPane {items} {label} {testidPrefix} standalone hot={nav.path[0] ?? -1} onhover={(i) => (nav = hoverItem(menus, nav, 0, i))} onpick={onPick} />
    </div>
  {/if}
</span>

<style>
  .mb {
    display: inline-flex;
  }
  .mb :global(.trigger svg) {
    color: var(--text-label);
  }
  .pop {
    position: fixed;
    z-index: 60;
    outline: none;
  }
</style>
