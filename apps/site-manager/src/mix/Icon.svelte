<script lang="ts" module>
  // The mix page's few icons (the approved design's own drawings).
  const PATHS = {
    on: "M4 9v6h4l5 4V5L8 9z M16.5 9a4 4 0 0 1 0 6",
    off: "M4 9v6h4l5 4V5L8 9z M17 9.5l4 5M21 9.5l-4 5",
    down: "M6 9l6 6 6-6",
    close: "M6 6l12 12M18 6L6 18",
    ear: "M5 14v-2a7 7 0 0 1 14 0v2 M5 14h1.5a1.5 1.5 0 0 1 1.5 1.5v3A1.5 1.5 0 0 1 6.5 20h-1.5a1.5 1.5 0 0 1-1.5-1.5v-3A1.5 1.5 0 0 1 5 14z M17.5 14H19a1.5 1.5 0 0 1 1.5 1.5v3A1.5 1.5 0 0 1 19 20h-1.5a1.5 1.5 0 0 1-1.5-1.5v-3a1.5 1.5 0 0 1 1.5-1.5z",
    gear: "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915 M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
    ok: "M5 12.5l4.5 4.5L19 7.5",
  } as const;
  export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
  let { name, size = 22 }: { name: IconName; size?: number } = $props();
</script>

<svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d={PATHS[name]} /></svg>

<style>
  svg {
    flex: none;
    display: block;
  }
</style>
