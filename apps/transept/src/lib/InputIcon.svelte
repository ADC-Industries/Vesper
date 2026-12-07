<script lang="ts">
  // The icon of an input's kind (or a layer's source kind).
  import Network from "lucide-svelte/icons/network";
  import Image from "lucide-svelte/icons/image";
  import Palette from "lucide-svelte/icons/palette";
  import Monitor from "lucide-svelte/icons/monitor";
  import Type from "lucide-svelte/icons/type";
  import Crosshair from "lucide-svelte/icons/crosshair";
  import Camera from "lucide-svelte/icons/camera";
  import Layers from "lucide-svelte/icons/layers";
  import Plug from "lucide-svelte/icons/plug";
  import type { IconComponent } from "@vesper/ui";

  let { kind, size = 16 }: { kind: string; size?: number } = $props();

  const ICONS: Record<string, IconComponent> = {
    network: Network,
    still: Image,
    colour: Palette,
    screen: Monitor,
    title: Type,
    preset: Crosshair,
    camera: Camera,
    scene: Layers,
    input: Plug,
  };
  let Icon = $derived(ICONS[kind] ?? Plug);
</script>

<Icon {size} strokeWidth={1.8} aria-hidden="true" />
