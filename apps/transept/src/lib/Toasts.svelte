<script lang="ts">
  // The toast stack, bottom centre over the page.
  import Toast from "@vesper/ui/Toast.svelte";
  import { toasts } from "./toasts.svelte";
</script>

<div class="toasts" aria-live="polite">
  {#each toasts.items as t (t.id)}
    <Toast level={t.level} message={t.message} count={t.count} ondismiss={() => toasts.dismiss(t.id)} />
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 16px;
    transform: translateX(-50%);
    z-index: 200;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    pointer-events: none;
  }
</style>
