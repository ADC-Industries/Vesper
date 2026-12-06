<script lang="ts">
  // A macro's icon by name (the names pages/show/macros lists, as ProPresenter's imported macros
  // carry them): a digit or letter icon shows its character; none or an unknown name, the
  // default "M" square.
  import ArrowRight from "lucide-svelte/icons/arrow-right";
  import AudioLines from "lucide-svelte/icons/audio-lines";
  import Bell from "lucide-svelte/icons/bell";
  import CakeSlice from "lucide-svelte/icons/cake-slice";
  import CircleAlert from "lucide-svelte/icons/circle-alert";
  import CircleX from "lucide-svelte/icons/circle-x";
  import Cloud from "lucide-svelte/icons/cloud";
  import Crown from "lucide-svelte/icons/crown";
  import FlaskConical from "lucide-svelte/icons/flask-conical";
  import Flower from "lucide-svelte/icons/flower";
  import GalleryHorizontal from "lucide-svelte/icons/gallery-horizontal";
  import Glasses from "lucide-svelte/icons/glasses";
  import Hash from "lucide-svelte/icons/hash";
  import Heart from "lucide-svelte/icons/heart";
  import Lightbulb from "lucide-svelte/icons/lightbulb";
  import Megaphone from "lucide-svelte/icons/megaphone";
  import MessageSquare from "lucide-svelte/icons/message-square";
  import Paperclip from "lucide-svelte/icons/paperclip";
  import Play from "lucide-svelte/icons/play";
  import SquareM from "lucide-svelte/icons/square-m";
  import Star from "lucide-svelte/icons/star";
  import Sun from "lucide-svelte/icons/sun";
  import SunDim from "lucide-svelte/icons/sun-dim";
  import Target from "lucide-svelte/icons/target";
  import Timer from "lucide-svelte/icons/timer";
  import Video from "lucide-svelte/icons/video";
  import { iconText } from "../pages/show/macros";

  let { name = null, size = 13 }: { name?: string | null; size?: number } = $props();

  const ICONS = {
    arrow: ArrowRight,
    audio: AudioLines,
    bell: Bell,
    bulb: Lightbulb,
    cloud: Cloud,
    cupcake: CakeSlice,
    exclamation: CircleAlert,
    flask: FlaskConical,
    flower: Flower,
    glasses: Glasses,
    hashtag: Hash,
    hat: Crown,
    heart: Heart,
    megaphone: Megaphone,
    message: MessageSquare,
    paperclip: Paperclip,
    play: Play,
    slide: GalleryHorizontal,
    star: Star,
    sun: Sun,
    sunglasses: SunDim,
    target: Target,
    timer: Timer,
    videoInput: Video,
    xClear: CircleX,
  } as const;

  let text = $derived(iconText(name));
  let Icon = $derived((name && (ICONS as Record<string, typeof SquareM>)[name]) || SquareM);
</script>

{#if text !== null}
  <span class="glyph" style:width={`${size}px`} style:height={`${size}px`} style:font-size={`${Math.round(size * 0.85)}px`} aria-hidden="true">{text}</span>
{:else}
  <Icon {size} />
{/if}

<style>
  .glyph {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-weight: 700;
    line-height: 1;
  }
</style>
