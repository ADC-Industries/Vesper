<script lang="ts">
  // The Switcher page's stream mix strip, as the owner's design draws "Stream mix · Cantor": a
  // channel per source (its name, a dB scale, a meter with the fader over it, the level, Mute
  // and Solo), the STREAM master on the right, the solo banner, "The room mix isn't affected"
  // and "Open in Cantor" (disabled until Cantor comes). Operators move the faders; the meters
  // come from `transeptSoundLevels`. Which sources are in the mix: Config ▸ Stream sound. The
  // headphones button plays the monitor on this PC (the soloed sources, else the stream mix).
  // While Vesper Cantor runs on the server (`mix.cantor`), the stream is mixed in Cantor: the
  // strip shows "Mixed in Cantor", a channel per desk channel (its send into the desk's stream
  // bus) and the stream bus as the master; no solos (they're the desk's).
  import { onDestroy } from "svelte";
  import Headphones from "lucide-svelte/icons/headphones";
  import { MonitorClient, SESSION_HEADER } from "@vesper/client";
  import { STORAGE_PREFIX } from "./config";
  import { withSession } from "./video";
  import type { TranseptSoundLevel, TranseptStreamMix } from "$protocol";
  import { session } from "./session.svelte";
  import { canOperate } from "./switcher";
  import { sound } from "./sound.svelte";
  import { SCALE, dbText, dbToPos, meterHeight, meterZone, posToDb, soloText, sourceName, throttle } from "./streamMix";

  let { mix, enabled }: { mix: TranseptStreamMix | undefined; enabled: boolean } = $props();

  let t = $derived(session.transept);
  let named = $derived({ cameras: t?.cameras ?? [], inputs: t?.inputs ?? [] });
  let canAdmin = $derived(session.role === "admin");
  let desk = $derived(mix?.cantor ?? null);
  let banner = $derived(mix && !desk ? soloText(mix.sources, named) : null);

  // The meters, kept for the connection this strip shows.
  $effect(() => {
    const conn = session.conn;
    if (!conn) return;
    return sound.listen(conn);
  });

  // The headphones monitor, for this strip's connection (off until clicked).
  let monitor = $state.raw<MonitorClient | null>(null);
  $effect(() => {
    const conn = session.conn;
    if (!conn) return;
    const m = new MonitorClient(() => withSession(conn.rest.url("/transept/sound/monitor", {}, true), conn.rest.sessionHeader()[SESSION_HEADER]), {
      volumeKey: `${STORAGE_PREFIX}monitorVolume`,
    });
    monitor = m;
    return () => {
      m.dispose();
      if (monitor === m) monitor = null;
    };
  });
  // The server closes the monitor for a lost role (sign-out, set to viewer): back on when this
  // window may operate again, as the video does.
  $effect(() => {
    if (canOperate(session.role)) monitor?.resume();
  });
  let hearing = $derived(!monitor?.on ? null : !monitor.live ? "No sound" : monitor.solo ? "Solo" : "Stream mix");

  /** Where a fader is while it is dragged (by source ID, `master`), before the server answers. */
  let moving = $state<Record<string, number>>({});
  const senders = new Map<string, ReturnType<typeof throttle<number>>>();

  function sender(id: string) {
    let s = senders.get(id);
    if (!s) {
      s = throttle<number>(100, (db) => void sound.level(id === "master" ? null : id, { levelDb: db }));
      senders.set(id, s);
    }
    return s;
  }

  function onfader(id: string, e: Event) {
    const db = posToDb(Number((e.currentTarget as HTMLInputElement).value));
    moving[id] = db;
    sender(id).push(db);
  }

  function release(id: string) {
    sender(id).flush();
    // The status brings the level back; until then the fader stays where it was let go.
    setTimeout(() => delete moving[id], 400);
  }

  function clearSolo() {
    for (const s of mix?.sources ?? []) if (s.solo) void sound.level(s.id, { solo: false });
  }

  onDestroy(() => {
    for (const s of senders.values()) s.flush();
  });

  type Strip = { id: string; name: string; db: number; muted: boolean; solo: boolean | null; problem: string | null; meter: TranseptSoundLevel | undefined; master: boolean };

  let strips = $derived<Strip[]>(
    desk
      ? desk.channels.map((c) => ({
          id: c.id,
          name: c.name,
          db: moving[c.id] ?? c.levelDb,
          muted: c.muted,
          solo: null,
          problem: null,
          meter: sound.levels.get(c.id),
          master: false,
        }))
      : (mix?.sources ?? []).map((s) => ({
      id: s.id,
      name: sourceName(s, named),
      db: moving[s.id] ?? s.levelDb,
      muted: s.muted,
      solo: s.solo,
      problem: s.problem ?? null,
      meter: sound.levels.get(s.id),
      master: false,
    })),
  );
  let master = $derived<Strip | null>(
    desk
      ? { id: "master", name: "STREAM", db: moving.master ?? desk.masterDb, muted: desk.masterMuted, solo: null, problem: null, meter: sound.levels.get("master"), master: true }
      : mix
        ? { id: "master", name: "STREAM", db: moving.master ?? mix.masterDb, muted: mix.masterMuted, solo: null, problem: null, meter: sound.levels.get("master"), master: true }
        : null,
  );
</script>

{#snippet channel(s: Strip)}
  <div class="ch" class:master={s.master} class:muted={s.muted} data-testid={`mix-strip-${s.id}`} title={s.problem ?? undefined}>
    <span class="name" class:problem={!!s.problem}>{s.name}</span>
    <div class="body">
      <span class="scale" aria-hidden="true">
        {#each SCALE as m (m.label)}
          <span class="mark" class:zero={m.zero} style:bottom={`calc(${m.pos}% - 6px)`}>{m.label}<span class="tick"></span></span>
        {/each}
      </span>
      <span class="track">
        <span class="meters" aria-hidden="true">
          <span class="bar rms" style:clip-path={`inset(${100 - meterHeight(s.meter?.rms)}% 0 0 0)`}></span>
          <span class="bar peak" class:clip={meterZone(s.meter?.peak) === "clip"} style:clip-path={`inset(${100 - meterHeight(s.meter?.peak)}% 0 0 0)`}></span>
        </span>
        <input
          class="fader"
          type="range"
          min="0"
          max="100"
          step="0.5"
          value={dbToPos(s.db)}
          disabled={!enabled}
          aria-label={`${s.name} level`}
          aria-valuetext={dbText(s.db)}
          oninput={(e) => onfader(s.id, e)}
          onchange={() => release(s.id)}
          data-testid={`mix-fader-${s.id}`}
        />
      </span>
    </div>
    <span class="db">{dbText(s.db)}</span>
    <div class="buttons">
      <button
        type="button"
        class="m"
        class:on={s.muted}
        aria-pressed={s.muted}
        aria-label={`${s.muted ? "Unmute" : "Mute"} ${s.name}`}
        title="Mute in the stream"
        disabled={!enabled}
        onclick={() => void sound.level(s.master ? null : s.id, { muted: !s.muted })}>M</button
      >
      {#if s.solo !== null}
        <button
          type="button"
          class="s"
          class:on={s.solo}
          aria-pressed={s.solo}
          aria-label={`${s.solo ? "Stop soloing" : "Solo"} ${s.name}`}
          title="Solo for monitoring: the stream doesn't change"
          disabled={!enabled}
          onclick={() => void sound.level(s.id, { solo: !s.solo })}>S</button
        >
      {/if}
    </div>
  </div>
{/snippet}

<section class="mix" aria-label="Stream mix" data-testid="stream-mix">
  <div class="mhead">
    <h2 class="label">Stream mix · Cantor</h2>
    {#if desk}
      <span class="in-cantor" role="status" data-testid="mix-cantor" title="Vesper Cantor runs on this server: the stream's sound is the desk's Stream bus, and these faders move it on the desk"
        >Mixed in Cantor</span
      >
    {/if}
    {#if banner}
      <span class="solo-banner" role="status" data-testid="mix-solo">{banner}<button type="button" onclick={clearSolo} disabled={!enabled}>Clear</button></span>
    {/if}
    <span class="quiet">The room mix isn't affected</span>
    {#if monitor && enabled}
      <span class="phones" data-testid="mix-phones">
        <button
          type="button"
          class="ph"
          class:on={monitor.on}
          aria-pressed={monitor.on}
          aria-label="Listen in your headphones"
          title={monitor.problem ?? "Listen on this computer: the soloed sources, else the stream mix"}
          onclick={() => (monitor!.on ? monitor!.stop() : monitor!.start())}
          data-testid="mix-phones-button"><Headphones size={14} aria-hidden="true" /></button
        >
        {#if monitor.on}
          <input
            class="vol"
            type="range"
            min="0"
            max="100"
            value={monitor.volume}
            aria-label="Headphones volume"
            oninput={(e) => monitor!.setVolume(Number(e.currentTarget.value))}
          />
          <span class="hearing" class:solo={hearing === "Solo"} data-testid="mix-phones-hearing">{hearing}</span>
        {/if}
      </span>
    {/if}
    <button type="button" class="cantor" disabled title="Cantor comes later">Open in Cantor</button>
  </div>
  {#if !mix}
    <p class="empty">No sound for the stream.</p>
  {:else}
    <div class="strip">
      <div class="channels">
        {#each strips as s (s.id)}
          {@render channel(s)}
        {/each}
        {#if strips.length === 0 && desk}
          <p class="empty" data-testid="mix-empty">No channels on Cantor's desk.</p>
        {:else if strips.length === 0}
          <p class="empty" data-testid="mix-empty">
            No sources: the stream is silent.{canAdmin ? " Choose them in Config ▸ Stream sound." : " A site admin chooses them in Config."}
          </p>
        {/if}
      </div>
      {#if master}
        {@render channel(master)}
      {/if}
    </div>
  {/if}
</section>

<style>
  .mix {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    min-height: 0;
    overflow: hidden;
  }
  .mhead {
    flex: none;
    min-height: 26px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 10px;
  }
  .mhead > * {
    white-space: nowrap;
  }
  .label {
    flex: 1;
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .quiet {
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  .in-cantor {
    padding: 2px 8px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-sunk));
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    color: var(--accent-link);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
  }
  .solo-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 2px 4px 2px 10px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--warn) 14%, var(--surface-sunk));
    border: 1px solid color-mix(in srgb, var(--warn) 40%, transparent);
    color: var(--warn);
    font-size: var(--fs-sm);
    font-weight: 600;
  }
  .solo-banner button {
    padding: 2px 8px;
    border-radius: var(--r-xs);
    border: 1px solid color-mix(in srgb, var(--warn) 40%, transparent);
    background: transparent;
    color: var(--warn);
    font-size: var(--fs-xs);
    font-weight: 700;
    cursor: pointer;
  }
  .phones {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ph {
    display: grid;
    place-items: center;
    width: 26px;
    height: 22px;
    padding: 0;
    border-radius: var(--r-xs);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text-2);
    cursor: pointer;
  }
  .ph.on {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .vol {
    width: 72px;
  }
  .hearing {
    font-size: var(--fs-xs);
    color: var(--text-faint);
  }
  .hearing.solo {
    color: var(--warn);
  }
  .cantor {
    border: 0;
    background: transparent;
    color: var(--accent-link);
    font-size: var(--fs-sm);
    padding: 0;
  }
  .cantor:disabled {
    color: var(--text-disabled);
    cursor: not-allowed;
  }
  .strip {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 12px;
  }
  /* The sources scroll sideways when they don't fit; the master stays in view. */
  .channels {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 4px;
    overflow-x: auto;
  }
  .empty {
    margin: 0;
    align-self: center;
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  .ch {
    flex: none;
    width: 70px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 6px 2px;
    border-radius: var(--r);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .ch.master {
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-panel));
    border-color: var(--accent);
  }
  .name {
    max-width: 100%;
    padding: 1px 3px;
    font-size: var(--fs-xs);
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name.problem {
    color: var(--text-faint);
    text-decoration: line-through;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: stretch;
    gap: 3px;
  }
  .scale {
    position: relative;
    flex: none;
    width: 24px;
  }
  .mark {
    position: absolute;
    right: 0;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 12px;
    font-size: var(--fs-2xs, 10px);
    line-height: 12px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .mark.zero {
    color: var(--text-strong);
  }
  .tick {
    width: 3px;
    height: 1px;
    background: var(--line-strong);
  }
  .track {
    position: relative;
    flex: none;
    width: 14px;
    border-radius: var(--r-xs);
    background: var(--surface-well);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .meters {
    position: absolute;
    inset: 3px;
    display: flex;
    gap: 2px;
    align-items: flex-end;
  }
  .bar {
    flex: 1;
    height: 100%;
    border-radius: 1px;
    transition: clip-path 90ms linear;
    /* Green to −9 dBFS, yellow to −3, red above (on the fader's scale: 0 dB at 80%). */
    background: linear-gradient(to top, var(--ok) 0%, var(--ok) 60.2%, var(--warn) 60.2%, var(--warn) 75.6%, var(--danger) 75.6%);
  }
  .bar.rms {
    opacity: 0.55;
  }
  .bar.peak.clip {
    box-shadow: 0 -2px 0 var(--danger);
  }
  .ch.muted .bar {
    background: var(--off);
  }
  .fader {
    position: absolute;
    left: -7px;
    top: 0;
    width: 28px;
    height: 100%;
    margin: 0;
    writing-mode: vertical-lr;
    direction: rtl;
    appearance: none;
    background: transparent;
    cursor: ns-resize;
  }
  .fader:disabled {
    cursor: default;
  }
  .fader::-webkit-slider-runnable-track {
    background: transparent;
  }
  .fader::-webkit-slider-thumb {
    appearance: none;
    width: 28px;
    height: 12px;
    border-radius: 3px;
    background: var(--text-2);
    box-shadow: inset 0 -2px 0 var(--line-strong), 0 1px 2px rgb(0 0 0 / 0.5);
  }
  .fader::-moz-range-thumb {
    width: 28px;
    height: 12px;
    border: 0;
    border-radius: 3px;
    background: var(--text-2);
  }
  .fader:disabled::-webkit-slider-thumb {
    background: var(--text-faint);
  }
  .fader:focus-visible {
    outline: 2px solid var(--accent-ring);
    outline-offset: 2px;
  }
  .db {
    font-size: var(--fs-xs);
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .buttons {
    display: flex;
    gap: 2px;
  }
  .buttons button {
    width: 25px;
    height: 20px;
    padding: 0;
    border-radius: var(--r-xs);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text-strong);
    font-size: var(--fs-xs);
    font-weight: 800;
    cursor: pointer;
  }
  .buttons button:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .buttons .m.on {
    background: var(--danger);
    border-color: var(--danger);
  }
  .buttons .s.on {
    background: var(--warn);
    border-color: var(--warn);
    color: #1a1300;
  }
</style>
