<script lang="ts">
  // A clear group's icon by name (the names pages/show/clearGroups lists, as ProPresenter's
  // imported groups carry them): a number icon shows its digit; none or an unknown name, the
  // eraser.
  import ArrowRight from "lucide-svelte/icons/arrow-right";
  import Bell from "lucide-svelte/icons/bell";
  import CircleAlert from "lucide-svelte/icons/circle-alert";
  import Cloud from "lucide-svelte/icons/cloud";
  import Eraser from "lucide-svelte/icons/eraser";
  import Flower from "lucide-svelte/icons/flower";
  import Heart from "lucide-svelte/icons/heart";
  import Layers from "lucide-svelte/icons/layers";
  import Lightbulb from "lucide-svelte/icons/lightbulb";
  import Megaphone from "lucide-svelte/icons/megaphone";
  import MessageSquare from "lucide-svelte/icons/message-square";
  import Play from "lucide-svelte/icons/play";
  import Presentation from "lucide-svelte/icons/presentation";
  import Star from "lucide-svelte/icons/star";
  import Sun from "lucide-svelte/icons/sun";
  import Target from "lucide-svelte/icons/target";
  import Volume2 from "lucide-svelte/icons/volume-2";
  import { iconDigit } from "../pages/show/clearGroups";

  let { name = null, size = 13 }: { name?: string | null; size?: number } = $props();

  const ICONS = {
    all: Layers,
    star: Star,
    sun: Sun,
    bell: Bell,
    play: Play,
    bulb: Lightbulb,
    target: Target,
    arrow: ArrowRight,
    megahorn: Megaphone,
    heart: Heart,
    flower: Flower,
    cloud: Cloud,
    message: MessageSquare,
    audio: Volume2,
    slide: Presentation,
    exclamation: CircleAlert,
  } as const;

  let digit = $derived(iconDigit(name));
  let Icon = $derived((name && (ICONS as Record<string, typeof Eraser>)[name]) || Eraser);
</script>

{#if digit !== null}
  <span class="digit" style:width={`${size}px`} style:height={`${size}px`} style:font-size={`${Math.round(size * 0.85)}px`} aria-hidden="true">{digit}</span>
{:else}
  <Icon {size} />
{/if}

<style>
  .digit {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-weight: 700;
    line-height: 1;
  }
</style>
