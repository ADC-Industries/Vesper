<script lang="ts">
  // Site Manager's mark: a building with its door and windows, in the violet link colour (on the
  // raised surface when `tile`, as the app icon and the connect screen show it). A placeholder in
  // the family's style until the owner's own.
  let { size = 20, tile = false }: { size?: number; tile?: boolean } = $props();
</script>

{#snippet shape()}
  <path d="M4 21V9l8-6 8 6v12z" />
  <path d="M10 21v-5h4v5" />
  <path d="M8.5 11.5h.01M12 11.5h.01M15.5 11.5h.01" stroke-width="2.4" />
{/snippet}

{#if tile}
  <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
    <rect width="64" height="64" rx="14" fill="var(--surface-raised, #22252b)" />
    <g transform="translate(14 14) scale(1.5)" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{@render shape()}</g>
  </svg>
{:else}
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{@render shape()}</svg>
{/if}
