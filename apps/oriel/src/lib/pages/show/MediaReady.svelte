<script lang="ts">
  // A playlist's "media ready" mark (beside its name on the Show page): whether the media its
  // items and presentations use are on every box ("3 of 40 not on Lobby box yet"), from the Codex
  // box's answer, every 10 s. A click opens the boxes one by one, with "Fetch now" (copied in the
  // background; nothing is ever copied while it plays). Nothing shows on a show box, an older
  // server, or a playlist without library media.
  import CloudDownload from "lucide-svelte/icons/cloud-download";
  import CheckCheck from "lucide-svelte/icons/check-check";
  import { campuses } from "../../state/campuses.svelte";
  import { boxLine, readyMark, spaceLine } from "../settings/campuses";

  let { playlist }: { playlist: string } = $props();

  $effect(() => campuses.watchReady(playlist));
  let r = $derived(campuses.readyOf(playlist));
  let mark = $derived(r ? readyMark(r) : null);
  let open = $state(false);
  let btn = $state<HTMLButtonElement | null>(null);
  /** Where the box list opens: under the mark, kept on screen (fixed, so the narrow panel doesn't clip it). */
  let at = $state({ top: 0, left: 0 });
  function toggle() {
    if (!open && btn) {
      const r = btn.getBoundingClientRect();
      at = { top: r.bottom + 4, left: Math.max(8, Math.min(r.left, window.innerWidth - POP_W - 8)) };
    }
    open = !open;
  }
  const POP_W = 300;
</script>

{#if r && mark}
  <span class="wrap">
    <button type="button" class="mark" class:ready={mark.ready} bind:this={btn} onclick={toggle} aria-expanded={open} data-testid="media-ready" title={`${mark.text}: where this playlist's media are`} aria-label={mark.text}>
      {#if mark.ready}<CheckCheck size={13} aria-hidden="true" />{:else}<CloudDownload size={13} aria-hidden="true" />{mark.count}{/if}
    </button>
    {#if open}
      <div class="pop" role="dialog" aria-label="Media ready" style:top={`${at.top}px`} style:left={`${at.left}px`} style:width={`${POP_W}px`}>
        <span class="head">{mark.text}</span>
        {#each r.boxes as b (b.fingerprint + b.name)}
          <div class="box">
            <span class="bname">{b.name}{b.codex ? " (Codex)" : ""}</span>
            <span class="meta">{boxLine(b, r.items)}</span>
            {#if spaceLine(b)}<span class="meta small">{spaceLine(b)}</span>{/if}
            {#each b.failed.slice(0, 3) as f (f.id)}<span class="err small">{f.why}</span>{/each}
          </div>
        {/each}
        <div class="actions">
          <button type="button" class="btn" disabled={mark.ready} onclick={() => void campuses.fetchNow(playlist)}>Fetch now</button>
          <button type="button" class="btn" onclick={() => (open = false)}>Close</button>
        </div>
      </div>
    {/if}
  </span>
{/if}

<style>
  .wrap {
    position: relative;
    display: inline-flex;
    flex: none;
  }
  .mark {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .mark {
    border: 1px solid var(--line);
    background: var(--surface-raised, transparent);
    color: var(--warn, var(--text-meta));
    border-radius: var(--r-pill);
    padding: 0 8px;
    font-size: var(--fs-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 220px;
    cursor: pointer;
  }
  .mark.ready {
    color: var(--text-meta);
  }
  .pop {
    position: fixed;
    z-index: 30;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    box-shadow: var(--shadow-pop, 0 6px 24px rgb(0 0 0 / 0.35));
  }
  .head {
    font-weight: 600;
  }
  .box {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .bname {
    font-weight: 600;
  }
  .meta {
    color: var(--text-meta);
  }
  .small {
    font-size: var(--fs-xs);
  }
  .err {
    color: var(--live);
  }
  .actions {
    display: flex;
    gap: 8px;
    justify-content: flex-end;
  }
  .btn {
    border: 1px solid var(--line);
    background: var(--surface-raised, transparent);
    color: var(--text);
    border-radius: var(--r-ctl, 4px);
    padding: 2px 10px;
    cursor: pointer;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
