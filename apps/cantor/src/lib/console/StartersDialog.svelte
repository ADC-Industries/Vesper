<script lang="ts">
  // "Start from…": IDN's starters ("Spoken service", "Worship band") with what each brings and
  // the confirmation that it replaces the desk's layout (never applied without it). The desk
  // as it is now is kept first as the snapshot "Before <starter>" (the server does it). For a
  // new desk (`fresh`) it opens by itself, with "Set up by hand" to put the offer aside.
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import { beforeStarterName, starterCmd, startersDismissCmd, type Starter } from "./live";

  let {
    starters,
    fresh = false,
    onclose,
  }: {
    starters: Starter[];
    /** A new desk: the offer made by itself. */
    fresh?: boolean;
    onclose: () => void;
  } = $props();

  let chosen = $state<string | null>(null);
  let busy = $state(false);
  let pick = $derived(starters.find((s) => s.name === chosen) ?? null);

  async function apply() {
    if (!pick || busy) return;
    busy = true;
    try {
      await session.command([starterCmd(pick.name)]);
      toasts.push("info", `Started from “${pick.name}”. The desk before is the snapshot “${beforeStarterName(pick.name)}”.`);
      onclose();
    } catch (e) {
      toasts.error(`Starting from “${pick.name}”`, e);
    } finally {
      busy = false;
    }
  }
  async function byHand() {
    try {
      await session.command([startersDismissCmd()]);
      onclose();
    } catch (e) {
      toasts.error("Setting up by hand", e);
    }
  }
  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }
  function focusIn(node: HTMLElement) {
    node.focus();
  }
</script>

<div class="modal">
  <button type="button" class="scrim" aria-label="Cancel" tabindex="-1" onclick={onclose}></button>
  <div class="dlg" role="alertdialog" aria-modal="true" aria-label="Start from a starter" tabindex="-1" onkeydown={keys} use:focusIn data-testid="starters-dialog">
    <span class="title">{fresh ? "A new desk: start from a starter?" : "Start from…"}</span>
    <span class="text">A starter sets the desk up for a kind of service: channel names and colours, stereo pairs, low cuts, compressors, DCAs and mute groups. Your patch and levels stay.</span>
    <div class="list" role="radiogroup" aria-label="Starters">
      {#each starters as s (s.name)}
        <button type="button" role="radio" class="opt" class:on={chosen === s.name} aria-checked={chosen === s.name} onclick={() => (chosen = s.name)}>
          <span class="oname">{s.name}</span>
          {#if s.about}<span class="oabout">{s.about}</span>{/if}
        </button>
      {:else}
        <p class="none">The desk offers no starters.</p>
      {/each}
    </div>
    {#if pick}
      <p class="warn" data-testid="starters-confirm">“{pick.name}” replaces the desk’s layout. The desk as it is now is kept first as the snapshot “{beforeStarterName(pick.name)}”, so you can go back to it.</p>
    {/if}
    <div class="btns">
      {#if fresh}<button type="button" class="plain" onclick={() => void byHand()} data-testid="starters-by-hand">Set up by hand</button>{/if}
      <span class="grow"></span>
      <button type="button" class="cancel" onclick={onclose}>{fresh ? "Later" : "Cancel"}</button>
      <button type="button" class="go" disabled={!pick || busy} onclick={() => void apply()}>{pick ? `Replace the layout with “${pick.name}”` : "Choose a starter"}</button>
    </div>
  </div>
</div>

<style>
  .modal {
    position: fixed;
    inset: 0;
    z-index: 200;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .scrim {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgba(5, 6, 8, 0.66);
    cursor: default;
  }
  .dlg {
    position: relative;
    width: 520px;
    max-width: calc(100vw - 32px);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    border-radius: 12px;
    background: var(--surface-panel);
    border: 1px solid #3a3d46;
    box-shadow: 0 30px 90px rgba(0, 0, 0, 0.6);
    outline: none;
  }
  .title {
    font-size: 17px;
    font-weight: 800;
  }
  .text {
    color: var(--text-label);
    line-height: 1.5;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .opt {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid #3a3d46;
    background: #15161a;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .opt:hover {
    border-color: #6e5ce6;
  }
  .opt.on {
    border-color: var(--accent);
    background: #24223a;
  }
  .oname {
    font-weight: 800;
  }
  .oabout {
    color: #8a8e9a;
    font-size: 12px;
    line-height: 1.4;
  }
  .none {
    margin: 0;
    color: var(--text-dim);
  }
  .warn {
    margin: 0;
    padding: 8px 10px;
    border-radius: 6px;
    background: #3a3218;
    color: #e4d27a;
    line-height: 1.5;
  }
  .btns {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 4px;
  }
  .grow {
    flex: 1;
  }
  .plain,
  .cancel,
  .go {
    min-height: 34px;
    padding: 7px 14px;
    border-radius: 6px;
    font-size: 12.5px;
    font-weight: 700;
    cursor: pointer;
  }
  .plain {
    border: 1px solid transparent;
    background: transparent;
    color: #c9c0ff;
  }
  .cancel {
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
  }
  .go {
    border: 1px solid #8b7cf0;
    background: #6e5ce6;
    color: #fff;
  }
  .go:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
