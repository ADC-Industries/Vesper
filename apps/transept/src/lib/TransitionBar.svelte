<script lang="ts">
  // The transition bar under Preview (the owner's canvas): Cut, the T-bar, the transition's
  // length and Fade to black (held ~0.5 s, with a fill while held); then the transition's kind
  // (a wipe's direction beside it) and Take. Keys: Space cuts, Enter takes (SwitcherPage).
  import type { SwitcherStatus, TranseptTransitionKind } from "$protocol";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import * as act from "./actions";
  import { session } from "./session.svelte";
  import {
    FTB_HOLD_MS,
    Hold,
    KIND_GROUPS,
    TbarSender,
    Throttle,
    WIPES,
    durationOptions,
    kindFor,
    kindGroup,
    lumaPattern,
    takeDetail,
    tbarKeyEnds,
    tbarShown,
    type KindGroup,
  } from "./switcher";

  let {
    sw,
    enabled,
    why = null,
  }: {
    sw: SwitcherStatus | undefined;
    enabled: boolean;
    /** Why nothing can be switched now. */
    why?: string | null;
  } = $props();

  let t = $derived(sw?.transition ?? { kind: "mix" as TranseptTransitionKind, durationMs: 1000 });
  let off = $derived(!enabled || !sw);

  // ---- T-bar: the hand's position while dragging, sent at most every 40 ms, one request after
  // another; let go → release (after the moves). Arrow keys only move it; Enter, Home, End or
  // leaving the bar let go.
  let dragging = $state<number | null>(null);
  const throttle = new Throttle<number>();
  const sender = new TbarSender(act.tbar);
  let flushTimer: ReturnType<typeof setTimeout> | null = null;
  let shown = $derived(tbarShown(dragging, sw));

  function tbarInput(e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value) / 1000;
    dragging = v;
    const now = performance.now();
    const send = throttle.push(v, now);
    if (send !== null) void sender.move(send);
    else if (!flushTimer)
      flushTimer = setTimeout(() => {
        flushTimer = null;
        const due = throttle.due(performance.now());
        if (due !== null && dragging !== null) void sender.move(due);
      }, throttle.ms);
  }

  function tbarRelease() {
    if (dragging === null) return;
    const v = dragging;
    throttle.clear();
    if (flushTimer) clearTimeout(flushTimer);
    flushTimer = null;
    void sender.release(v).finally(() => (dragging = null));
  }

  function tbarKeyUp(e: KeyboardEvent) {
    if (tbarKeyEnds(e.key)) tbarRelease();
  }

  // ---- Fade to black: press and hold.
  const hold = new Hold(FTB_HOLD_MS);
  let holdProgress = $state(0);
  let holdRaf = 0;

  function ftbDown(e: PointerEvent) {
    if (off || e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    startHold();
  }

  function startHold() {
    if (off) return;
    hold.press(performance.now());
    const step = () => {
      const r = hold.tick(performance.now());
      holdProgress = r.progress;
      if (r.fire) {
        void act.fadeToBlack(!sw?.ftb);
        holdRaf = 0;
        return;
      }
      if (hold.holding) holdRaf = requestAnimationFrame(step);
    };
    holdRaf = requestAnimationFrame(step);
  }

  function ftbUp() {
    hold.release();
    if (holdRaf) cancelAnimationFrame(holdRaf);
    holdRaf = 0;
    holdProgress = 0;
  }

  /** Keyboard: Space or Enter held on the button works as the pointer does. */
  function ftbKey(e: KeyboardEvent) {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.type === "keydown" && !e.repeat) startHold();
    if (e.type === "keyup") ftbUp();
  }

  let inputs = $derived(session.transept?.inputs ?? []);

  function setKind(g: KindGroup) {
    if (g === "luma") {
      const pattern = lumaPattern(t.pattern, inputs);
      if (pattern) void act.setTransition({ ...t, kind: "luma", pattern, invert: t.invert ?? false });
      return;
    }
    void act.setTransition({ ...t, kind: kindFor(g, t.kind) });
  }
</script>

<div class="bar" role="toolbar" aria-label="Transition" data-testid="transition-bar">
  <div class="row">
    <button type="button" class="cut" title={why ?? "Cut to preview (Space)"} disabled={off} onclick={() => void act.cut()}>Cut</button>
    <label class="tbar" class:moving={sw?.inTransition}>
      <span class="lbl">T-BAR</span>
      <input
        type="range"
        min="0"
        max="1000"
        step="1"
        value={Math.round(shown * 1000)}
        disabled={off}
        aria-label="T-bar: drag across to transition by hand (let go past halfway and it finishes)"
        style:--pos={`${shown * 100}%`}
        oninput={tbarInput}
        onpointerup={tbarRelease}
        onpointercancel={tbarRelease}
        onkeyup={tbarKeyUp}
        onblur={tbarRelease}
      />
    </label>
    <Select
      label="Transition length"
      options={durationOptions(t.durationMs)}
      value={String(t.durationMs)}
      disabled={off || t.kind === "cut"}
      onchange={(v) => void act.setTransition({ ...t, durationMs: Number(v) })}
    />
    {#if kindGroup(t.kind) === "wipe"}
      <span class="kindsel"><Select label="Wipe direction" options={WIPES} value={t.kind} disabled={off} onchange={(k) => void act.setTransition({ ...t, kind: k })} /></span>
    {:else if t.kind === "luma"}
      <!-- The pattern and its direction in one list (the bar has no room for an Invert button at 1366 wide). -->
      <span class="kindsel"><Select
        label="Luma pattern"
        title="The luma wipe's pattern input: the new scene shows where it is darker first (inverted: lighter first)"
        options={inputs.flatMap((i) => [
          { value: i.id, label: i.name },
          { value: `${i.id}\u0000inv`, label: `${i.name} · inverted` },
        ])}
        value={`${t.pattern ?? ""}${t.invert ? "\u0000inv" : ""}`}
        disabled={off}
        onchange={(v: string) => {
          const [pattern, inv] = v.split("\u0000");
          void act.setTransition({ ...t, pattern, invert: inv === "inv" });
        }}
      /></span>
    {/if}
    <button
      type="button"
      class="ftb"
      class:on={sw?.ftb}
      class:holding={holdProgress > 0}
      aria-pressed={sw?.ftb ?? false}
      disabled={off}
      title={why ?? (sw?.ftb ? "Hold to fade up from black" : "Hold to fade to black")}
      style:--hold={`${holdProgress * 100}%`}
      onpointerdown={ftbDown}
      onpointerup={ftbUp}
      onpointercancel={ftbUp}
      onlostpointercapture={ftbUp}
      onkeydown={ftbKey}
      onkeyup={ftbKey}
      data-testid="ftb"
    >
      <span class="fill" aria-hidden="true"></span><span class="txt">FTB</span>
    </button>
  </div>
  <div class="row">
    <Segmented
      label="Transition type"
      options={KIND_GROUPS.map((k) => ({ ...k, disabled: off || (k.value === "luma" && !inputs.length), title: k.value === "luma" && !inputs.length ? "A luma wipe needs an input for its pattern (add one in Library ▸ Inputs)" : k.title }))}
      value={kindGroup(t.kind)}
      onchange={setKind}
    />

    <button type="button" class="take" title={why ?? "Take the preview with the chosen transition (Enter)"} disabled={off} onclick={() => void act.take()}>
      <span class="take-main">Take</span><span class="take-detail">{takeDetail(t)}</span><kbd>Enter</kbd>
    </button>
  </div>
</div>

<style>
  .bar {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  button {
    font: inherit;
    cursor: pointer;
  }
  button:disabled {
    cursor: default;
    opacity: 0.5;
  }
  .kindsel {
    flex: 0 1 auto;
    min-width: 70px;
    max-width: 120px;
  }
  .kindsel :global(select) {
    width: 100%;
    min-width: 0;
    text-overflow: ellipsis;
  }
  .cut {
    flex: none;
    height: 40px;
    padding: 0 18px;
    border-radius: var(--r);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text);
    font-weight: 700;
  }
  .cut:hover:not(:disabled) {
    border-color: var(--line-hover);
  }
  .tbar {
    flex: 1;
    min-width: 90px;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .lbl {
    flex: none;
    color: var(--text-label);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--label-tracking);
  }
  .tbar input {
    flex: 1;
    min-width: 0;
    height: 28px;
    margin: 0;
    appearance: none;
    background: transparent;
  }
  .tbar input::-webkit-slider-runnable-track {
    height: 8px;
    border-radius: 4px;
    background: linear-gradient(to right, var(--accent) var(--pos), var(--surface-well) var(--pos));
    border: 1px solid var(--line);
  }
  .tbar input::-webkit-slider-thumb {
    appearance: none;
    width: 14px;
    height: 26px;
    margin-top: -10px;
    border-radius: 3px;
    background: var(--text-strong);
    border: 1px solid var(--line-strong);
  }
  .tbar.moving input::-webkit-slider-thumb {
    background: var(--live);
  }
  .ftb {
    position: relative;
    flex: none;
    overflow: hidden;
    height: 40px;
    min-width: 64px;
    padding: 0 14px;
    border-radius: var(--r);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text);
    font-weight: 800;
    letter-spacing: 0.06em;
    user-select: none;
    touch-action: none;
  }
  .ftb .fill {
    position: absolute;
    inset: 0 auto 0 0;
    width: var(--hold);
    background: var(--danger-soft);
  }
  .ftb.holding .fill {
    background: var(--danger);
    opacity: 0.6;
  }
  .ftb .txt {
    position: relative;
  }
  .ftb.on {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
  .take {
    flex: 1 1 0;
    min-width: 0;
    height: 44px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 0 18px;
    border-radius: var(--r-card);
    border: 0;
    background: var(--accent);
    color: #fff;
    font-weight: 700;
    overflow: hidden;
    container-type: inline-size;
  }
  .take:hover:not(:disabled) {
    background: var(--accent-hover);
  }
  .take-main {
    font-size: 14px;
  }
  .take-detail {
    min-width: 0;
    font-weight: 500;
    opacity: 0.85;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  @container (max-width: 190px) {
    .take-detail {
      display: none;
    }
  }
  kbd {
    flex: none;
    padding: 1px 6px;
    border-radius: var(--r-xs);
    background: rgba(255, 255, 255, 0.18);
    font: inherit;
    font-size: var(--fs-xs);
    font-weight: 600;
  }
</style>
