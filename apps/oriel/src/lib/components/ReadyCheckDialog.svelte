<script lang="ts">
  // The "Check Ready" check of a playlist (its button over the playlist's items, and the
  // playlist's menu): the server looks at the playlist's items, media, fonts and cameras, the
  // screens, display boxes, disk and backups; the findings in groups, problems first, each with
  // a button to where it is put right (or, for what Vesper Site Manager looks after, its page named).
  import { onMount } from "svelte";
  import Check from "lucide-svelte/icons/check";
  import Loader from "lucide-svelte/icons/loader-circle";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import X from "lucide-svelte/icons/x";
  import type { ReadyCheck, ReadyPlace, ReadySeverity } from "$protocol";
  import { errorText, type Connection } from "@vesper/client";
  import { Button, Dialog } from "@vesper/ui";
  import { selectItem } from "../pages/show/slideActions";
  import { screensState } from "../state/screens.svelte";
  import { session } from "../state/session.svelte";
  import { shell } from "../state/shell.svelte";
  import { showView } from "../state/show.svelte";
  import { PLACES, readyGroups, readyHeadline } from "./readyCheck";

  let { conn, playlist }: { conn: Connection; playlist: { id: string; name: string } } = $props();

  let result = $state.raw<ReadyCheck | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let head = $derived(result ? readyHeadline(result) : null);

  async function run() {
    busy = true;
    error = null;
    try {
      result = await conn.rest.readyCheck(playlist.id);
    } catch (e) {
      result = null;
      error = errorText(e);
    }
    busy = false;
  }
  onMount(() => void run());

  const close = () => (shell.readyCheck = null);

  async function showItem(id: string) {
    // (Closing takes the prop away.)
    const list = playlist.id;
    close();
    if (!shell.go("show")) return;
    showView.openFolder = null;
    await session.selectPlaylist(list);
    const it = session.playlist?.items.find((i) => i.id === id);
    if (it) selectItem(it);
  }

  function open(place: ReadyPlace) {
    close();
    if (place === "videoInputs") {
      if (shell.go("show")) showView.setBinTab("inputs");
    } else if (shell.go("screens")) {
      screensState.tab = place === "displays" ? "displays" : "screens";
    }
  }

  const time = (at: string) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
</script>

{#snippet glyph(s: ReadySeverity, size: number)}
  <span class="glyph {s}" aria-hidden="true">
    {#if s === "ok"}<Check {size} strokeWidth={2.4} />{:else if s === "warning"}<TriangleAlert {size} strokeWidth={2.2} />{:else}<X {size} strokeWidth={2.6} />{/if}
  </span>
{/snippet}

<Dialog title={`Check Ready: “${playlist.name}”`} onclose={close} width={600}>
  <div class="ready" aria-busy={busy} data-testid="ready-dialog">
    {#if error}
      <p class="err" role="alert">The check didn't finish: {error}</p>
    {:else if !result || !head}
      <p class="wait" role="status"><Loader size={16} class="spin" /> Checking the playlist and this server…</p>
    {:else}
      <div class="head {head.tone}" class:busy role="status">
        {@render glyph(head.tone, 18)}
        <div>
          <strong>{head.title}</strong>
          <span>{head.detail}</span>
        </div>
      </div>
      {#each readyGroups(result) as g (g.severity)}
        <section class:busy aria-label={g.title}>
          <h3>{g.title}</h3>
          <ul>
            {#each g.findings as f, i (i)}
              <li class={g.severity}>
                {@render glyph(g.severity, 12)}
                <span class="text"
                  >{f.text}{#if f.place && !PLACES[f.place].here}<small>See {PLACES[f.place].label}</small>{/if}</span
                >
                {#if f.item || (f.place && PLACES[f.place].here)}
                  <span class="go">
                    {#if f.item}<Button size="sm" onclick={() => void showItem(f.item!)} title="Go to it in the playlist">Show</Button>{/if}
                    {#if f.place && PLACES[f.place].here}<Button size="sm" onclick={() => open(f.place!)}>{PLACES[f.place].label}</Button>{/if}
                  </span>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    {/if}
  </div>

  {#snippet footer()}
    {#if result}<span class="when">Checked at {time(result.checkedAt)}</span>{/if}
    <Button icon={RefreshCw} disabled={busy} onclick={() => void run()} data-testid="ready-again">{busy ? "Checking…" : "Check again"}</Button>
    <Button variant="primary" onclick={close}>Close</Button>
  {/snippet}
</Dialog>

<style>
  .ready {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .wait {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 12px 0;
    color: var(--text-2);
  }
  .wait :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .err {
    margin: 0;
    color: var(--danger-text);
  }
  .busy {
    opacity: 0.55;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-sunk);
  }
  .head div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .head strong {
    font-size: 15px;
    color: var(--text-strong);
  }
  .head span {
    color: var(--text-2);
  }
  .glyph {
    flex: none;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
  }
  .head .glyph {
    width: 34px;
    height: 34px;
  }
  .head .glyph.ok,
  .glyph.ok {
    background: var(--ok-bg);
    color: var(--ok-text);
  }
  .head .glyph.warning,
  .glyph.warning {
    background: var(--live-soft);
    color: var(--live);
  }
  .head .glyph.problem,
  .glyph.problem {
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  h3 {
    margin: 0 0 6px;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-raised);
    overflow: hidden;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
  }
  li:last-child {
    border-bottom: 0;
  }
  li.ok {
    padding-block: 5px;
    color: var(--text-2);
  }
  .text {
    flex: 1 1 0;
    min-width: 0;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .text small {
    display: block;
    color: var(--text-meta);
  }
  .go {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
  }
  .when {
    align-self: center;
    margin-right: auto;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  @media (max-width: 560px) {
    li:has(.go) {
      flex-wrap: wrap;
    }
    .go {
      flex: 1 0 100%;
      justify-content: flex-start;
      padding-left: 30px;
    }
  }
</style>
