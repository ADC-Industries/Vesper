<script lang="ts">
  // The Switcher's Rundown tab (the owner's canvas, TranseptMain): the active rundown picked from
  // the server's rundowns, its items (number, title, scene, length) with the one on air (LIVE, or
  // HELD while program shows a scene picked by hand), the one gone to (NEXT: its scene is on
  // preview, Take puts it on air) and those done; the on-air item's elapsed and remaining time and
  // the notes of the items on air and next. A click on an item goes to it (its scene on preview,
  // never program). Keys (the Switcher page's handler, `rundownKey`): Page Down / Page Up anywhere
  // on the page (not while typing), ↓ / ↑ while the list has the focus.
  import ListVideo from "lucide-svelte/icons/list-video";
  import ChevronUp from "lucide-svelte/icons/chevron-up";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Check from "lucide-svelte/icons/check";
  import StickyNote from "lucide-svelte/icons/sticky-note";
  import Button from "@vesper/ui/Button.svelte";
  import type { RundownState, TranseptRundown, TranseptScene } from "$protocol";
  import * as run from "./rundownActions";
  import { session } from "./session.svelte";
  import { clock, itemRows, positionText, remainingText, rundownLabel, timing, totalLength } from "./rundown";

  let {
    rundowns,
    rs,
    scenes,
    enabled,
  }: { rundowns: TranseptRundown[]; rs: RundownState; scenes: TranseptScene[]; enabled: boolean } = $props();

  let active = $derived(rundowns.find((r) => r.id === rs.rundown) ?? null);
  let rows = $derived(active ? itemRows(active, rs, scenes) : []);
  let onAirRow = $derived(rows.find((r) => r.role === "onAir" || r.role === "held"));
  let nextRow = $derived(rows.find((r) => r.role === "next"));
  let total = $derived(active ? totalLength(active.items) : null);

  // The clock for the on-air item's time.
  let now = $state(Date.now());
  $effect(() => {
    if (rs.onAirSince === undefined) return;
    now = Date.now();
    const t = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(t);
  });
  let time = $derived(onAirRow ? timing(rs, onAirRow.item, now) : null);

  let list = $state<HTMLElement | null>(null);

  // Keep the item on air (else the next one) in view.
  $effect(() => {
    const id = nextRow?.item.id ?? onAirRow?.item.id;
    if (!id || !list) return;
    list.querySelector<HTMLElement>(`[data-item="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" });
  });

  const TAGS = { onAir: "LIVE", held: "HELD", next: "NEXT", upNext: "UP NEXT" } as const;

  function pick(e: Event) {
    const v = (e.currentTarget as HTMLSelectElement).value;
    void run.setActive(v || null);
  }
</script>

<div class="rundown" data-testid="rundown-panel">
  {#if !rundowns.length}
    <div class="empty-state">
      <ListVideo size={28} strokeWidth={1.5} aria-hidden="true" />
      <p>No rundowns yet: the service's items in order, each with its scene.</p>
      <p class="quiet">{session.role === "admin" ? "Make one in Library ▸ Rundowns." : "A site admin makes them in Library ▸ Rundowns."}</p>
    </div>
  {:else}
    <div class="pick">
      <label class="sr" for="rundown-pick">Active rundown</label>
      <select id="rundown-pick" class="ui-select" value={rs.rundown ?? ""} disabled={!enabled} onchange={pick} data-testid="rundown-pick">
        <option value="">No rundown</option>
        {#each rundowns as r (r.id)}
          <option value={r.id}>{rundownLabel(r)}</option>
        {/each}
      </select>
    </div>
    {#if active}
      <div class="head">
        <h2 class="label">{positionText(active, rs)}</h2>
        {#if total && total.seconds}<span class="quiet" title="The items' planned lengths added up">{clock(total.seconds)}{total.open ? " +" : ""}</span>{/if}
        <span class="steps">
          <Button size="sm" variant="ghost" iconOnly icon={ChevronUp} aria-label="Previous item (Page Up)" title="Previous item (Page Up)" disabled={!enabled} onclick={() => void run.previous()} />
          <Button size="sm" variant="ghost" iconOnly icon={ChevronDown} aria-label="Next item (Page Down)" title="Next item (Page Down)" disabled={!enabled} onclick={() => void run.next()} />
        </span>
      </div>
      {#if onAirRow && time}
        <div class="timing" class:held={onAirRow.role === "held"} class:over={time.over} data-testid="rundown-timing" aria-live="off">
          <span class="tl">{onAirRow.role === "held" ? "Held" : "On air"}</span>
          <span class="el" title="Since its scene went to program">{clock(time.elapsed)}</span>
          {#if time.remaining !== null}<span class="rem">{remainingText(time)}</span>{/if}
        </div>
      {/if}
      {#if !active.items.length}
        <p class="quiet pad">This rundown has no items yet.</p>
      {:else}
        <ol class="items" bind:this={list} aria-label={`${active.name}: items`} data-testid="rundown-items">
          {#each rows as r (r.item.id)}
            <li>
              <button
                type="button"
                class="item {r.role ?? ''}"
                data-item={r.item.id}
                aria-current={r.role === "onAir" || r.role === "held" ? "step" : undefined}
                disabled={!enabled}
                title="Put this item's scene on preview"
                onclick={() => void run.goTo(r.item.id ?? "")}
              >
                <span class="n">{#if r.role === "done"}<Check size={13} strokeWidth={2.4} aria-label="Done" />{:else}{r.n}{/if}</span>
                <span class="text">
                  <span class="title">{r.item.title}</span>
                  <span class="sub">{r.sceneName}{r.item.length ? ` · ${clock(r.item.length)}` : ""}{r.item.transition ? ` · ${r.item.transition.kind === "cut" ? "cut" : r.item.transition.kind}` : ""}</span>
                  {#if (r.role === "onAir" || r.role === "held" || r.role === "next") && r.item.notes}
                    <span class="notes"><StickyNote size={11} aria-hidden="true" />{r.item.notes}</span>
                  {/if}
                </span>
                {#if r.role && r.role !== "done"}<span class="tag {r.role}">{TAGS[r.role]}</span>{/if}
              </button>
            </li>
          {/each}
        </ol>
        <p class="keys quiet">Page Down / Page Up (or ↓ / ↑ in the list): next / previous item to preview. Take puts it on air.</p>
      {/if}
    {:else}
      <p class="quiet pad">Pick the rundown for this service: its items go to preview in order, one step at a time.</p>
    {/if}
  {/if}
</div>

<style>
  .rundown {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
    flex: 1;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .pick select {
    width: 100%;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .label {
    margin: 0;
    flex: 1;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .steps {
    display: flex;
    gap: 2px;
  }
  .quiet {
    margin: 0;
    color: var(--text-faint, var(--text-meta));
    font-size: var(--fs-sm);
  }
  .pad {
    padding: 4px 2px;
  }
  .keys {
    font-size: var(--fs-xs);
  }
  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 24px 8px;
    text-align: center;
    color: var(--text-2);
  }
  .empty-state p {
    margin: 0;
    font-size: var(--fs-sm);
  }
  .timing {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 6px 10px;
    border-radius: var(--r);
    background: #2a1719;
    border: 1px solid #5a1f24;
    font-variant-numeric: tabular-nums;
  }
  .timing.held {
    background: var(--surface-raised);
    border-color: var(--line-strong);
  }
  .tl {
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .el {
    font-size: var(--fs-lg);
    font-weight: 700;
  }
  .rem {
    margin-left: auto;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .timing.over .rem {
    color: var(--live);
    font-weight: 700;
  }
  .items {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .item {
    width: 100%;
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
    padding: 8px 10px;
    border: 0;
    border-left: 3px solid transparent;
    border-radius: var(--r);
    background: transparent;
    color: var(--text);
    text-align: left;
    font: inherit;
    cursor: pointer;
  }
  .item:hover:not(:disabled) {
    background: var(--surface-raised);
  }
  .item:disabled {
    cursor: default;
  }
  .item.onAir {
    border-left-color: var(--danger);
    background: #2a1719;
  }
  .item.held {
    border-left-color: var(--text-meta);
    background: #2a1719;
  }
  .item.next {
    border-left-color: var(--ok);
    background: #16261c;
  }
  .item.upNext {
    border-left-color: var(--line-hover);
  }
  .item.done {
    opacity: 0.55;
  }
  .n {
    font-size: var(--fs-sm);
    font-weight: 700;
    color: var(--text-meta);
    font-variant-numeric: tabular-nums;
    display: flex;
    align-items: center;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .title {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: var(--fs-xs);
    color: var(--text-label);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .notes {
    display: flex;
    align-items: flex-start;
    gap: 4px;
    margin-top: 2px;
    font-size: var(--fs-xs);
    color: var(--text-2);
    white-space: pre-line;
  }
  .notes :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .tag {
    padding: 1px 6px;
    border-radius: var(--r-xs);
    color: #fff;
    font-size: var(--fs-2xs, 10px);
    font-weight: 800;
    letter-spacing: 0.06em;
    white-space: nowrap;
  }
  .tag.onAir {
    background: #b8323a;
  }
  .tag.held {
    background: var(--line-strong);
  }
  .tag.next {
    background: #1e6b3a;
  }
  .tag.upNext {
    background: transparent;
    border: 1px solid var(--line-hover);
    color: var(--text-label);
  }
</style>
