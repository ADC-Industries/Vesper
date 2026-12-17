<script lang="ts">
  // The matrix contents screen (from the Console's Matrix tab): every matrix mix side by side,
  // what goes into each (the main bus, the auxes, the groups, the FX returns) and at what level.
  // A matrix's name opens its bus editor.
  import type { Ctl } from "./channel";
  import type { MatrixSource } from "./bus";
  import { matrixSummary, sourceName } from "./bus";
  import MatrixContents from "./MatrixContents.svelte";

  let {
    matrices,
    names,
    ctl,
    onopen,
    onclose,
  }: {
    matrices: { index: number; name: string; color: string; sources: MatrixSource[]; held: number }[];
    names: Parameters<typeof sourceName>[1];
    ctl: Ctl;
    onopen: (index: number) => void;
    onclose: () => void;
  } = $props();

  function keys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }
  function focusIn(node: HTMLElement) {
    const prev = document.activeElement as HTMLElement | null;
    node.focus();
    return { destroy: () => prev?.focus?.() };
  }
</script>

<div class="wrap">
  <button type="button" class="scrim" aria-label="Close the matrix contents" tabindex="-1" onclick={onclose}></button>
  <div class="win" role="dialog" aria-modal="true" aria-label="Matrix contents" tabindex="-1" onkeydown={keys} use:focusIn data-testid="matrix-window">
    <div class="head">
      <span class="title">Matrix contents</span>
      <span class="sub">What goes into each matrix mix: click a dot to put a source in or take it out, drag a level up or down (double-click: 0 dB).</span>
      <div class="grow"></div>
      <button type="button" class="btn" onclick={onclose}>Close</button>
    </div>
    <div class="body">
      <MatrixContents {matrices} {names} {ctl} grid {onopen} />
    </div>
    <div class="foot">
      {#each matrices as m (m.index)}
        <span class="sum" title={matrixSummary(m.sources, names)}><b>M{m.index} {m.name}:</b> {matrixSummary(m.sources, names)}</span>
      {/each}
    </div>
  </div>
</div>

<style>
  .wrap {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .scrim {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgba(5, 6, 8, 0.7);
    cursor: default;
  }
  .win {
    position: relative;
    width: min(1400px, calc(100vw - 32px));
    height: min(940px, calc(100vh - 32px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--surface-panel);
    border: 1px solid #3a3d46;
    border-top: 4px solid #7a5bd6;
    box-shadow: 0 30px 90px rgba(0, 0, 0, 0.6);
    outline: none;
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .title {
    font-size: 18px;
    font-weight: 800;
    white-space: nowrap;
  }
  .sub {
    min-width: 0;
    color: var(--text-label);
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .grow {
    flex: 1;
  }
  .btn {
    padding: 6px 12px;
    min-height: 30px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 600;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 16px 8px;
  }
  .foot {
    flex: none;
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 2px 16px;
    padding: 8px 16px 10px;
    border-top: 1px solid var(--line);
    font-size: 12px;
    color: var(--text-label);
  }
  .sum {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sum b {
    color: var(--text);
  }
</style>
