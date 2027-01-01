<script lang="ts">
  // The mix page: a musician sets the mix of their own in-ear pack, on a tablet (upright faders)
  // or a phone (a list). The device plays nothing and there is no talking here. The server
  // checks every change; this page only shows what the desk says and asks.
  import { onMount } from "svelte";
  import type { PackChannel } from "$protocol";
  import { Device } from "./device.svelte";
  import Fader from "./Fader.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";
  import { findMe, lessOthers, meFirst, moreMe, panText, toggled } from "./levels";
  import { controlOf } from "./mixer";

  const d = new Device();
  /** Room for upright faders. */
  const WIDE = "(min-width: 760px) and (min-height: 480px)";
  let wide = $state(false);
  /** Room for the two big buttons beside the name (a phone on its side). */
  const BROAD = "(min-width: 640px)";
  let broad = $state(false);
  let sheet = $state<"packs" | "me" | "device" | "forget" | number | null>(null);
  let code = $state("");

  onMount(() => {
    void d.start();
    const sizes = [matchMedia(WIDE), matchMedia(BROAD)];
    const look = () => ([wide, broad] = sizes.map((m) => m.matches) as [boolean, boolean]);
    const wake = () => document.visibilityState === "visible" && d.wake();
    look();
    for (const m of sizes) m.addEventListener("change", look);
    document.addEventListener("visibilitychange", wake);
    addEventListener("online", wake);
    return () => {
      for (const m of sizes) m.removeEventListener("change", look);
      document.removeEventListener("visibilitychange", wake);
      removeEventListener("online", wake);
      d.stop();
    };
  });

  let mix = $derived(d.mix);
  let connected = $derived(d.line === "on");
  let packs = $derived(d.state?.packs ?? []);
  let me = $derived(mix && d.me !== "none" ? findMe(mix.channels, d.me) : null);
  let channels = $derived(mix ? meFirst(mix.channels, me) : []);
  let picked = $derived(typeof sheet === "number" ? channels.find((c) => c.n === sheet) : undefined);
  let meters = $derived(new Map(mix?.channels.map((c, i) => [c.n, d.meters?.channels[i] ?? null]) ?? []));
  // First use: which channel is you?
  let asks = $derived(connected && !!mix?.channels.length && d.me === null);

  const name = (c: PackChannel) => (c.n === me?.n ? `${c.name} (me)` : c.name);
  function more() {
    if (!mix) return;
    if (me) d.change(moreMe(mix, me));
    else sheet = "me";
  }
  function pick(c: PackChannel | null) {
    d.setMe(c ? { n: c.n, name: c.name } : "none");
    sheet = null;
  }
  const STATUS = { connecting: "Connecting", on: "Connected", lost: "Not connected", noDesk: "Not connected", ended: "Not connected" } as const;
</script>

{#snippet fader(c: PackChannel, upright: boolean, tap: boolean)}
  <Fader
    name={name(c)}
    label={`${c.name} in my mix`}
    level={c.level}
    on={c.on}
    meter={meters.get(c.n)}
    mine={c.n === me?.n}
    {upright}
    onhold={() => d.hold(controlOf("level", c.n))}
    onletgo={() => d.letGo(controlOf("level", c.n))}
    onlevel={(level) => d.change([{ n: c.n, level }])}
    ontap={tap ? () => (sheet = c.n) : undefined}
  />
{/snippet}

{#snippet mute(what: string, on: boolean, press: () => void)}
  <button type="button" class="mute" class:off={!on} aria-label={`Turn ${on ? "off" : "on"} ${what}`} onclick={press}><Icon name={on ? "on" : "off"} /></button>
{/snippet}

{#snippet channelMute(c: PackChannel)}
  {@render mute(c.name, c.on && c.level > -144, () => d.change([toggled(c)]))}
{/snippet}

{#snippet packLevel(upright: boolean)}
  {#if mix}
    <Fader
      name="Pack level"
      level={mix.level}
      on={!mix.mute}
      meter={d.meters?.level}
      {upright}
      onhold={() => d.hold(controlOf("level"))}
      onletgo={() => d.letGo(controlOf("level"))}
      onlevel={(level) => d.change({ level })}
    />
    {@render mute("the whole pack", !mix.mute, () => d.change({ mute: !mix!.mute }))}
  {/if}
{/snippet}

{#snippet strip(c: PackChannel)}
  <div class="strip" data-testid={`strip-${c.n}`}>
    {@render fader(c, true, true)}
    {@render channelMute(c)}
    <button type="button" class="label" aria-label={`More about ${c.name}`} onclick={() => (sheet = c.n)}><span>{name(c)}</span></button>
  </div>
{/snippet}

{#snippet big()}
  <button type="button" class="btn main" onclick={more}>More me</button>
  <button type="button" class="btn" onclick={() => mix && d.change(lessOthers(mix, me))}>Less everyone else</button>
{/snippet}

{#snippet whoList()}
  <div class="choices" data-testid="choose-me">
    {#each mix?.channels ?? [] as c (c.n)}
      <button type="button" class="choice" class:is={c.n === me?.n} onclick={() => pick(c)}><span>{c.name}</span>{#if c.n === me?.n}<Icon name="ok" />{/if}</button>
    {/each}
    <button type="button" class="choice none" onclick={() => pick(null)}>None of these</button>
  </div>
{/snippet}

{#snippet alone(title: string, lines: string[])}
  <main class="alone" data-testid="alone">
    <img src="./mix.svg" alt="" width="72" height="72" />
    <h1>{title}</h1>
    {#each lines as l (l)}<p>{l}</p>{/each}
  </main>
{/snippet}

<svelte:head><title>{mix ? `${mix.name} · My mix` : "My mix"}</title></svelte:head>

<div class="page" class:wide class:broad>
  {#if !d.paired}
    <main class="alone" data-testid="join">
      <img src="./mix.svg" alt="" width="72" height="72" />
      <h1>Type the code</h1>
      <p>It is under the picture on the sound desk's screen. This device must be on the church's network.</p>
      <form
        onsubmit={(e) => {
          e.preventDefault();
          void d.join(code);
        }}
      >
        <input type="text" aria-label="Code" placeholder="XXXXX-XXXXX" maxlength="16" autocomplete="off" autocapitalize="characters" spellcheck="false" bind:value={code} />
        <button type="submit" class="btn main" disabled={d.joining || code.trim().length < 10}>{d.joining ? "Joining…" : "Join"}</button>
      </form>
      {#if d.codeError}<p class="bad" role="alert">{d.codeError}</p>{/if}
    </main>
  {:else if d.line === "ended"}
    {@render alone("This device was turned off", ["The sound desk archived it or took it off the list. Ask them: once it is on again, your mix comes back here by itself."])}
    <div class="under"><button type="button" class="btn" onclick={() => d.forget()}>Type a new code</button></div>
  {:else if d.line === "noDesk" || (connected && d.state && !d.state.running)}
    {@render alone("The sound desk isn't running", ["Your mix appears here by itself once it runs."])}
  {:else if !d.state}
    {@render alone(d.line === "lost" ? "No connection to the desk" : "Connecting…", d.line === "lost" ? ["Trying again by itself. Is this device on the church's network?"] : [])}
  {:else if !mix}
    <main class="alone" data-testid="no-pack">
      <img src="./mix.svg" alt="" width="72" height="72" />
      <span class="over">You're in.</span>
      <h1>No in-ear pack for you yet</h1>
      <p>The sound desk chooses which pack this device sets. Tell them its name:</p>
      <p class="its">{d.state.name}</p>
      <p>{connected ? "Your mix appears here by itself." : "No connection right now. Trying again by itself."}</p>
    </main>
  {:else}
    <header>
      <img src="./mix.svg" alt="" width={wide ? 48 : 40} height={wide ? 48 : 40} />
      <div class="title">
        <div class="over">MY MIX <span class="status" class:bad={!connected} data-testid="status"><i></i>{STATUS[d.line]}</span></div>
        {#if packs.length > 1}
          <button type="button" class="pack" aria-label={`${mix.name}. Change pack`} onclick={() => (sheet = "packs")}><span>{mix.name}</span><Icon name="down" size={20} /></button>
        {:else}<h1 class="pack"><span>{mix.name}</span></h1>{/if}
      </div>
      {#if broad}<div class="big" inert={!connected}>{@render big()}</div>{/if}
      <button type="button" class="gear" aria-label="This device" onclick={() => (sheet = "device")}><Icon name="gear" /></button>
    </header>

    {#if !connected}
      <div class="note lost" role="alert" data-testid="lost"><strong>No connection to the desk</strong><span>Trying again by itself. Your pack goes on as it is.</span></div>
    {:else if !wide}
      <div class="note silent"><Icon name="ear" /><span>You hear this on your in-ear pack. This device stays silent.</span></div>
    {/if}

    {#if wide}
      <main class="strips" inert={!connected}>
        {#if me}{@render strip(me)}{/if}
        <div class="scroll" style:--n={me ? channels.length - 1 : channels.length}>
          {#each me ? channels.slice(1) : channels as c (c.n)}{@render strip(c)}{/each}
        </div>
        <span class="line"></span>
        <div class="strip" data-testid="strip-pack">
          {@render packLevel(true)}
          <div class="label"><span>Pack level</span></div>
        </div>
      </main>
      <p class="foot">You hear this on your in-ear pack. This device stays silent.</p>
    {:else}
      {#if !broad}<div class="big" inert={!connected}>{@render big()}</div>{/if}
      <main class="rows" inert={!connected}>
        {#each channels as c (c.n)}
          <div class="row" data-testid={`row-${c.n}`}>{@render fader(c, false, true)}{@render channelMute(c)}</div>
        {/each}
      </main>
      <footer inert={!connected}>{@render packLevel(false)}</footer>
    {/if}
  {/if}

  {#if d.said}<div class="said" role="status">{d.said}</div>{/if}
</div>

{#if mix && asks && sheet === null}
  <Sheet title="Which channel is you?" onclose={() => pick(null)}>
    <p class="hint">It comes first in your mix, and “More me” turns it up.</p>
    {@render whoList()}
  </Sheet>
{:else if mix && sheet === "me"}
  <Sheet title="Which channel is you?" onclose={() => (sheet = null)}>{@render whoList()}</Sheet>
{:else if sheet === "packs"}
  <Sheet title="Which pack?" onclose={() => (sheet = null)}>
    <div class="choices">
      {#each packs as p (p.bus)}
        <button
          type="button"
          class="choice"
          class:is={p.bus === mix?.bus}
          onclick={() => {
            d.open(p.bus);
            sheet = null;
          }}><span>{p.name}</span>{#if p.bus === mix?.bus}<Icon name="ok" />{/if}</button
        >
      {/each}
    </div>
  </Sheet>
{:else if sheet === "device"}
  <Sheet title={d.state?.name ?? "This device"} onclose={() => (sheet = null)}>
    <div class="fact"><span><strong>You</strong><br />{me?.name ?? "No channel chosen"}</span><button type="button" class="btn" disabled={!mix} onclick={() => (sheet = "me")}>Change</button></div>
    <p class="hint">The sound desk gives this device its name and its packs.</p>
    <button type="button" class="btn" onclick={() => (sheet = "forget")}>Type a new code</button>
  </Sheet>
{:else if sheet === "forget"}
  <Sheet title="Type a new code?" onclose={() => (sheet = null)}>
    <p class="hint">This device loses its mix until you type a new code from the sound desk. Your pack goes on as it is.</p>
    <div class="two">
      <button type="button" class="btn" onclick={() => (sheet = null)}>Keep my mix</button>
      <button
        type="button"
        class="btn"
        onclick={() => {
          sheet = null;
          d.forget();
        }}>Type a new code</button
      >
    </div>
  </Sheet>
{:else if picked}
  {@const c = picked}
  <Sheet title={c.name} onclose={() => (sheet = null)}>
    <div class="row" inert={!connected}>{@render fader(c, false, false)}{@render channelMute(c)}</div>
    {#if c.pan !== undefined}
      <label class="pan" inert={!connected}>
        <span><strong>Left or right</strong><span class="where">{panText(c.pan)}</span></span>
        <input
          type="range"
          min="-1"
          max="1"
          step="0.05"
          value={c.pan}
          aria-valuetext={panText(c.pan)}
          onpointerdown={() => d.hold(controlOf("pan", c.n))}
          onpointerup={() => d.letGo(controlOf("pan", c.n))}
          onpointercancel={() => d.letGo(controlOf("pan", c.n))}
          oninput={(e) => d.change([{ n: c.n, pan: Number(e.currentTarget.value) }])}
        />
      </label>
    {/if}
    <div class="two" inert={!connected}>
      {#if c.pan !== undefined}<button type="button" class="btn" disabled={c.pan === 0} onclick={() => d.change([{ n: c.n, pan: 0 }])}>Put in the middle</button>{/if}
      {#if c.n !== me?.n}<button type="button" class="btn" onclick={() => pick(c)}>This is me</button>{/if}
    </div>
    <p class="hint">Only this pack changes.</p>
  </Sheet>
{/if}

<style>
  :global(html),
  :global(body),
  :global(#app) {
    height: 100%;
    margin: 0;
    background: #121317;
    overscroll-behavior: none;
  }
  .page {
    height: 100dvh;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    padding: env(safe-area-inset-top) env(safe-area-inset-right) 0 env(safe-area-inset-left);
    background: #121317;
    color: #ecedf1;
    font-size: 15px;
    line-height: 1.4;
  }
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 16px 10px 10px 16px;
  }
  .wide header {
    gap: 14px;
    padding: 20px 24px;
  }
  img {
    flex: none;
    display: block;
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  .over {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    color: #a3a7b3;
  }
  .status {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-weight: 600;
    letter-spacing: 0;
    color: #5fcb82;
  }
  .status i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: currentColor;
  }
  .status.bad,
  .bad {
    color: #ff8a8d;
  }
  .pack {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    min-height: 44px;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    color: #ecedf1;
    font: inherit;
    font-size: 22px;
    font-weight: 800;
    text-align: left;
  }
  button.pack {
    cursor: pointer;
  }
  .pack span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .wide .pack {
    min-height: 34px;
    font-size: 24px;
  }
  .gear {
    flex: none;
    width: 48px;
    height: 48px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 12px;
    background: transparent;
    color: #c5c8d1;
    cursor: pointer;
  }
  .big {
    flex: none;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
    padding: 0 16px 12px;
  }
  .broad .big {
    grid-template-columns: 150px 180px;
    padding: 0;
  }
  .btn {
    min-height: 52px;
    padding: 0 6px;
    border: 1px solid #3a3d46;
    border-radius: 12px;
    background: #22252b;
    color: #ecedf1;
    font: inherit;
    font-size: 16px;
    font-weight: 700;
    cursor: pointer;
    touch-action: manipulation;
  }
  .btn.main {
    border-color: #6e5ce6;
    background: #6e5ce6;
    color: #fff;
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .btn:active:not(:disabled),
  .mute:active,
  .choice:active {
    filter: brightness(1.2);
  }
  button:focus-visible,
  input:focus-visible {
    outline: 2px solid #c9c0ff;
    outline-offset: 2px;
  }
  .note {
    flex: none;
    display: flex;
    align-items: center;
    gap: 14px;
    margin: 0 16px 12px;
    padding: 12px 16px;
    border-radius: 12px;
    background: #22252b;
    font-size: 14px;
    color: #d5d7de;
  }
  .note :global(svg) {
    color: #a99bff;
  }
  .note.lost {
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    border: 1px solid #7a2f33;
    background: #331d20;
  }
  .wide .note {
    margin: 0 24px 14px;
  }
  /* (A phone on its side: the room is for the faders.) */
  @media (max-height: 479px) {
    .note.silent {
      display: none;
    }
    header {
      padding: 8px 10px 8px 16px;
    }
    footer {
      padding-top: 8px;
    }
  }
  .rows {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0 16px 12px;
  }
  .row,
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .row {
    flex: none;
  }
  footer {
    flex: none;
    padding: 12px 16px calc(14px + env(safe-area-inset-bottom));
    border-top: 1px solid #2c2f37;
    background: #1a1c21;
  }
  [inert] {
    opacity: 0.45;
  }
  .mute {
    flex: none;
    width: 52px;
    height: 52px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 12px;
    background: #22252b;
    color: #c5c8d1;
    cursor: pointer;
    touch-action: manipulation;
  }
  .mute.off {
    background: #6e5ce6;
    color: #fff;
  }
  .strips {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 8px;
    padding: 0 24px;
  }
  /* (As wide a strip each as the two beside it.) */
  .scroll {
    flex: var(--n) 1 calc((var(--n) - 1) * 8px);
    min-width: 0;
    display: flex;
    gap: 8px;
    overflow-x: auto;
  }
  .strip {
    flex: 1 0 66px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .strips > .strip {
    flex: 1 0 0;
    min-width: 66px;
  }
  .strip .mute {
    width: 100%;
  }
  .label {
    flex: none;
    display: flex;
    align-items: flex-start;
    justify-content: center;
    height: 40px;
    margin: 0 -3px;
    padding: 0;
    border: 0;
    background: transparent;
    color: #ecedf1;
    font: inherit;
    font-size: 13px;
    line-height: 18px;
    font-weight: 700;
    text-align: center;
  }
  .label span {
    overflow: hidden;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  button.label {
    cursor: pointer;
  }
  .line {
    flex: none;
    width: 1px;
    margin: 0 6px;
    background: #3a3d46;
  }
  .foot {
    flex: none;
    margin: 0;
    padding: 12px 24px calc(18px + env(safe-area-inset-bottom));
    font-size: 14px;
    color: #a3a7b3;
  }
  .alone {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 24px;
    text-align: center;
  }
  .alone h1 {
    margin: 6px 0 0;
    font-size: 24px;
    font-weight: 800;
  }
  .alone p {
    max-width: 420px;
    margin: 0;
    color: #c5c8d1;
  }
  .alone p.bad {
    color: #ff8a8d;
  }
  .alone .its {
    padding: 10px 18px;
    border-radius: 12px;
    background: #22252b;
    font-size: 20px;
    font-weight: 700;
    color: #ecedf1;
  }
  .under {
    flex: none;
    display: flex;
    justify-content: center;
    padding: 0 24px calc(48px + env(safe-area-inset-bottom));
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: 100%;
    max-width: 320px;
    margin-top: 8px;
  }
  input[type="text"] {
    box-sizing: border-box;
    width: 100%;
    height: 60px;
    padding: 0 12px;
    border: 1px solid #3a3d46;
    border-radius: 12px;
    background: #1a1c21;
    color: #ecedf1;
    font: inherit;
    font-size: 24px;
    font-weight: 700;
    letter-spacing: 0.1em;
    text-align: center;
    text-transform: uppercase;
  }
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 8px;
  }
  .choice {
    min-height: 52px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 14px;
    border: 1px solid #2c2f37;
    border-radius: 12px;
    background: #22252b;
    color: #ecedf1;
    font: inherit;
    font-size: 16px;
    font-weight: 700;
    text-align: left;
    cursor: pointer;
  }
  .choice.is {
    border-color: #6e5ce6;
    background: #4a3fa3;
  }
  .choice.none {
    background: transparent;
    color: #a3a7b3;
  }
  .hint {
    margin: 0;
    font-size: 14px;
    color: #a3a7b3;
  }
  .fact {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .pan {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .pan > span {
    display: flex;
    justify-content: space-between;
  }
  .where {
    color: #c5c8d1;
  }
  .pan input {
    width: 100%;
    height: 44px;
    margin: 0;
    accent-color: #8f7fff;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 8px;
  }
  .said {
    position: fixed;
    left: 50%;
    bottom: calc(96px + env(safe-area-inset-bottom));
    transform: translateX(-50%);
    max-width: calc(100% - 48px);
    box-sizing: border-box;
    padding: 12px 18px;
    border: 1px solid #3a3d46;
    border-radius: 12px;
    background: #30333c;
    font-weight: 600;
  }
</style>
