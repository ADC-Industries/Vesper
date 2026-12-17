<script lang="ts">
  // The Cantor mark: three faders in the violet link colour (on the raised surface when `tile`,
  // as the app icon and the connect screen show it).
  let { size = 20, tile = false }: { size?: number; tile?: boolean } = $props();
</script>

{#if tile}
  <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
    <rect width="64" height="64" rx="14" fill="var(--surface-raised, #22252b)" />
    <g transform="translate(14 14) scale(1.5)" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M6 3v6M6 13v8M12 3v10M12 17v4M18 3v3M18 10v11" />
      <path d="M3.5 11h5M9.5 15h5M15.5 8h5" />
    </g>
  </svg>
{:else}
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M6 3v6M6 13v8M12 3v10M12 17v4M18 3v3M18 10v11" />
    <path d="M3.5 11h5M9.5 15h5M15.5 8h5" />
  </svg>
{/if}
