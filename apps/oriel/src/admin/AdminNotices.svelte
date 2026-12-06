<script lang="ts">
  // The admin panel's notices, bottom right: newest last, each closes by itself or on click.
  import type { AdminState } from "./admin.svelte";

  let { admin }: { admin: AdminState } = $props();
</script>

<div class="notices" aria-live="polite">
  {#each admin.notices as n (n.id)}
    <button type="button" class="notice {n.level}" onclick={() => admin.dismiss(n.id)} title="Close">{n.text}</button>
  {/each}
</div>

<style>
  .notices {
    position: fixed;
    right: 16px;
    bottom: 16px;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 440px;
  }
  .notice {
    padding: 10px 14px;
    border-radius: var(--r-card);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text-strong);
    font: inherit;
    text-align: left;
    line-height: 1.4;
    cursor: pointer;
    box-shadow: 0 6px 24px rgb(0 0 0 / 40%);
  }
  .notice.warning {
    border-color: var(--live);
  }
  .notice.error {
    border-color: var(--danger-bg);
  }
</style>
