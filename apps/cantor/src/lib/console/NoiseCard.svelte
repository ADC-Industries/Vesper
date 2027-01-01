<script lang="ts">
  // Noise suppression on one strip (a channel's FX page, the bus editor): on or off, its kind
  // (speech, or low delay for steady noise), the amount, and for the low-delay kind the room it
  // has learned: "Learn the room", some seconds with nobody speaking or playing, "Done".
  import { onDestroy } from "svelte";
  import type { Ctl } from "./channel";
  import { LEARN_MIN_S, NOISE_KINDS, type NoiseKind, type NoiseStrip, type NoiseView, learnCmd, noiseCmd, noiseHelp } from "./noise";
  import Param from "./Param.svelte";
  import Tog from "./Tog.svelte";

  let { strip, name, noise, ctl, testid }: { strip: NoiseStrip; name: string; noise: NoiseView; ctl: Ctl; testid: string } = $props();

  // A channel's keys as the rack's and the window's (`ch:N:…`), a bus's as the bus editor's.
  let keyBase = $derived(strip.kind === "channel" ? `ch:${strip.index}` : `bus:${strip.kind}:${strip.index}`);
  let on = $derived(ctl.shownOn(`${keyBase}:denoise`, noise.on));
  let kind = $derived<NoiseKind>(ctl.shown(`${keyBase}:denoise_kind`, noise.kind === "low_delay" ? 1 : 0) >= 0.5 ? "low_delay" : "speech");
  let amount = $derived(ctl.shown(`${keyBase}:denoise_amount`, noise.amount));

  // How long it has listened, as seen here (another PC may have started it).
  let heard = $state(0);
  let timer: ReturnType<typeof setInterval> | undefined;
  // (Of its own: the desk is read again while it listens, and the seconds go on.)
  let learning = $derived(noise.learning);
  $effect(() => {
    void keyBase;
    clearInterval(timer);
    heard = 0;
    if (!learning) return;
    const from = performance.now();
    timer = setInterval(() => (heard = Math.floor((performance.now() - from) / 1000)), 250);
  });
  onDestroy(() => clearInterval(timer));

  let busy = $state(false);
  async function learn(step: "start" | "stop" | "clear", what: string) {
    busy = true;
    try {
      await ctl.run(what, [learnCmd(strip, step)]);
    } finally {
      busy = false;
    }
  }
</script>

<section class="noise" class:on aria-label={`${name}: noise suppression`} data-testid={testid}>
  <div class="head">
    <span class="title">Noise suppression</span>
    <Tog label={on ? "On" : "Off"} color="#2f7d6b" {on} testid={`${testid}-on`} onclick={() => ctl.send(`${keyBase}:denoise`, noiseCmd(strip, { denoise: !on }), on ? 0 : 1)} />
  </div>
  <div class="kinds" role="radiogroup" aria-label={`${name}: kind of noise suppression`}>
    {#each NOISE_KINDS as k (k.id)}
      <button type="button" role="radio" class:sel={kind === k.id} aria-checked={kind === k.id} data-testid={`${testid}-${k.id}`} onclick={() => ctl.send(`${keyBase}:denoise_kind`, noiseCmd(strip, { denoise_kind: k.id }), k.id === "low_delay" ? 1 : 0)}>
        {k.label} <span class="late">{k.late}</span>
      </button>
    {/each}
  </div>
  <p class="what">{noiseHelp(kind, strip.kind)}</p>
  <Param label="Amount" min={0} max={100} value={amount} format={(v) => `${Math.round(v)} %`} reset={100} onchange={(v) => ctl.send(`${keyBase}:denoise_amount`, noiseCmd(strip, { denoise_amount: v }), v)} />
  {#if kind === "low_delay" && on}
    <div class="room" class:listening={noise.learning} data-testid={`${testid}-room`}>
      {#if noise.learning}
        <p class="state" role="status"><span class="dot" aria-hidden="true"></span>Listening to the room, {heard} s. Nobody speaks or plays now.</p>
        <button type="button" class="btn main" disabled={busy || heard < LEARN_MIN_S} title={heard < LEARN_MIN_S ? "A few seconds are needed" : undefined} onclick={() => void learn("stop", `Learning the room of ${name}`)} data-testid={`${testid}-stop`}>Done</button>
        <button type="button" class="btn" disabled={busy} title="Stops listening. It then knows no room." onclick={() => void learn("clear", `Learning the room of ${name}`)} data-testid={`${testid}-cancel`}>Cancel</button>
      {:else if noise.learned}
        <p class="state ok">It knows the room.</p>
        <button type="button" class="btn" disabled={busy} title="After the fans, the heating or the microphone changed" onclick={() => void learn("start", `Learning the room of ${name}`)} data-testid={`${testid}-learn`}>Learn again</button>
        <button type="button" class="btn" disabled={busy} title="It finds the noise by itself again" onclick={() => void learn("clear", `Forgetting the room of ${name}`)} data-testid={`${testid}-forget`}>Forget</button>
      {:else}
        <p class="state">It doesn't know the room yet: a note held for 2 to 3 seconds may be taken for noise and turned down. Teach it before you use it on music.</p>
        <button type="button" class="btn main" disabled={busy} title="A few seconds with the fans on and nobody speaking or playing" onclick={() => void learn("start", `Learning the room of ${name}`)} data-testid={`${testid}-learn`}>Learn the room</button>
      {/if}
    </div>
  {/if}
</section>

<style>
  .noise {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-left: 3px solid #3a3d46;
  }
  .noise.on {
    border-left-color: #7fd67f;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .title {
    flex: 1;
    font-size: 13px;
    font-weight: 700;
  }
  .kinds {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
  }
  .kinds button {
    min-height: 28px;
    padding: 4px 8px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text-2);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
  }
  .kinds button.sel {
    background: #2f2a55;
    border-color: #5b50a8;
    color: #fff;
  }
  .late {
    font-weight: 400;
    color: #c5c8d1;
  }
  .what,
  .state {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.4;
  }
  .room {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 8px;
    border-radius: 5px;
    background: #0f1014;
    border: 1px solid var(--line);
  }
  .room.listening {
    border-color: #b07a1f;
  }
  .state {
    flex: 1 1 200px;
    color: #c5c8d1;
  }
  .state.ok {
    color: #7fd67f;
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    margin-right: 6px;
    border-radius: 50%;
    background: #e0a030;
  }
  .btn {
    padding: 4px 10px;
    min-height: 28px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .btn.main {
    background: #2f7d6b;
    border-color: #2f7d6b;
    color: #fff;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
