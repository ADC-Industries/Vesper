<script lang="ts">
  // A panel over the mix, up from the bottom: a channel, the packs, which channel is you.
  import { type Snippet, onMount } from "svelte";
  import Icon from "./Icon.svelte";

  let { title, onclose, children }: { title: string; onclose: () => void; children: Snippet } = $props();
  let el: HTMLDialogElement;
  // (The panel itself takes the focus, not its first button: nothing looks chosen.)
  onMount(() => {
    el.showModal();
    el.focus();
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={el}
  tabindex="-1"
  aria-label={title}
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
  onclick={(e) => e.target === el && onclose()}
>
  <div class="in">
    <div class="head">
      <h2>{title}</h2>
      <button type="button" class="x" aria-label="Close" onclick={onclose}><Icon name="close" /></button>
    </div>
    {@render children()}
  </div>
</dialog>

<style>
  dialog {
    box-sizing: border-box;
    width: 100%;
    max-width: 560px;
    max-height: 86dvh;
    margin: auto auto 0;
    padding: 0;
    border: 1px solid #2c2f37;
    border-bottom: 0;
    border-radius: 20px 20px 0 0;
    background: #1a1c21;
    color: #ecedf1;
    overflow: auto;
    outline: none;
  }
  dialog::backdrop {
    background: rgba(0, 0, 0, 0.6);
  }
  .in {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 14px 16px calc(24px + env(safe-area-inset-bottom));
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 800;
  }
  .x {
    flex: none;
    width: 48px;
    height: 48px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 12px;
    background: transparent;
    color: #c5c8d1;
    cursor: pointer;
  }
</style>
