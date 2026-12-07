<script lang="ts">
  // A button that acts only when held (~0.5 s, as Fade to black): it fills while held and a
  // click alone does nothing. Space or Enter held on it works as the pointer does.
  import type { Snippet } from "svelte";
  import { FTB_HOLD_MS, Hold } from "./switcher";

  let {
    onhold,
    disabled = false,
    title,
    ms = FTB_HOLD_MS,
    children,
    ...rest
  }: {
    onhold: () => void;
    disabled?: boolean;
    title?: string;
    ms?: number;
    children: Snippet;
    [attr: `data-${string}`]: unknown;
  } = $props();

  // svelte-ignore state_referenced_locally
  const hold = new Hold(ms);
  let progress = $state(0);
  let raf = 0;

  function start() {
    if (disabled) return;
    hold.press(performance.now());
    const step = () => {
      const r = hold.tick(performance.now());
      progress = r.progress;
      if (r.fire) {
        raf = 0;
        onhold();
        return;
      }
      if (hold.holding) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
  }

  function stop() {
    hold.release();
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
    progress = 0;
  }

  function down(e: PointerEvent) {
    if (disabled || e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    start();
  }

  function key(e: KeyboardEvent) {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.type === "keydown" && !e.repeat) start();
    if (e.type === "keyup") stop();
  }
</script>

<button
  type="button"
  class="hold"
  class:holding={progress > 0}
  {disabled}
  {title}
  style:--hold={`${progress * 100}%`}
  onpointerdown={down}
  onpointerup={stop}
  onpointercancel={stop}
  onlostpointercapture={stop}
  onkeydown={key}
  onkeyup={key}
  {...rest}
>
  <span class="fill" aria-hidden="true"></span><span class="txt">{@render children()}</span>
</button>

<style>
  .hold {
    position: relative;
    overflow: hidden;
    height: 36px;
    padding: 0 12px;
    border-radius: var(--r);
    border: 1px solid #b8323a;
    background: #8e2830;
    color: #fff;
    font-size: var(--fs);
    font-weight: 700;
    user-select: none;
    touch-action: none;
  }
  .hold:hover:not(:disabled) {
    background: #a02d36;
  }
  .fill {
    position: absolute;
    inset: 0 auto 0 0;
    width: var(--hold);
    background: #e5484d;
  }
  .txt {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
</style>
