<script lang="ts">
  // The Transept mark from the owner's canvas: a star in the violet link colour (on the raised
  // surface when `tile`, as the app icon and the connect screen show it).
  let { size = 20, tile = false }: { size?: number; tile?: boolean } = $props();
</script>

{#if tile}
  <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
    <rect width="64" height="64" rx="14" fill="var(--surface-raised, #22252b)" />
    <g transform="translate(14 14) scale(1.5)" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 2l2.4 7.4H22l-6.2 4.5 2.4 7.4L12 16.8l-6.2 4.5 2.4-7.4L2 9.4h7.6z" />
    </g>
  </svg>
{:else}
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="var(--accent-link, #c9c0ff)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M12 2l2.4 7.4H22l-6.2 4.5 2.4 7.4L12 16.8l-6.2 4.5 2.4-7.4L2 9.4h7.6z" />
  </svg>
{/if}
