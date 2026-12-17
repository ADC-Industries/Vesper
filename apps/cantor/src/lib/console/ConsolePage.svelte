<script lang="ts">
  // The Console (the owner's design, CantorConsoleB): the selected channel's rack (Rack: its
  // main controls; "Full channel" opens the channel window with everything), the fader layers, the
  // channel strips (the main mix, or every channel's send to one mix: "sends on faders"),
  // mute groups, the engineer's headphones and talkback, the buses (Aux, Groups, Effects,
  // Matrix, paged) and the Main and Stream masters. Changes go to the desk as commands
  // (`PATCH /api/v1/cantor`) through a queue that keeps a dragged fader's latest value only;
  // the meters come from the meters socket. Keys: Up/Down nudge the selected fader (Shift:
  // 0.1 dB), Left/Right select the strip beside it. Recall safes (admins): "Recall safes" in
  // the header makes every strip's and bus's name tile switch its safe; a safe one is badged.
  // A bus strip's EQ opens the bus editor (BusWindow; an FX return's on its Effect page, the
  // FX rack); the Matrix tab's "Contents" the matrix contents screen (MatrixWindow).
  import { onMount } from "svelte";
  import SlidersVertical from "lucide-svelte/icons/sliders-vertical";
  import ChevronLeft from "lucide-svelte/icons/chevron-left";
  import ChevronRight from "lucide-svelte/icons/chevron-right";
  import Grid3x3 from "lucide-svelte/icons/grid-3x3";
  import type { CantorCommand } from "$protocol";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import type { BusView, ChannelView, DcaView, MuteGroupView } from "./desk";
  import { soloNames } from "./desk";
  import {
    BUS_TABS,
    busCmd,
    busPage,
    channelCmd,
    channelLevel,
    channelLevelCmd,
    clearSoloCmd,
    dcaCmd,
    layersOf,
    mixName,
    mixOf,
    muteGroupCmd,
    sameMix,
    soloAflCmd,
    stepStrip,
    stripKey,
    type BusTab,
    type FaderMix,
  } from "./commands";
  import { nudgeDb } from "./law";
  import { CommandQueue } from "./queue";
  import { meters, socketUrl, withSession } from "./meters";
  import { pcAudioPort } from "./pcAudioPort.svelte";
  import Strip from "./Strip.svelte";
  import BusStrip from "./BusStrip.svelte";
  import ToolsPanel from "./ToolsPanel.svelte";
  import Rack from "./Rack.svelte";
  import ChannelWindow from "./ChannelWindow.svelte";
  import Tog from "./Tog.svelte";
  import { type Ctl, deskInputs, readChannel, readPresets } from "./channel";
  import type { BusKind } from "./desk";
  import { editorBuses, heldSources, readBus, stepBus } from "./bus";
  import BusWindow from "./BusWindow.svelte";
  import MatrixWindow from "./MatrixWindow.svelte";
  import { fxReturnTo, readChannelFx, readFxBus, readFxBuses } from "./fx";
  import { AUTOMIX_HELP, automixCmd, feedbackFor } from "./live";
  import StartersDialog from "./StartersDialog.svelte";

  let desk = $derived(session.deskView);
  // Cantor Live 2: the auto-mix's switch as shown, the feedback and the switcher from Vesper's
  // status, and a new desk's starters (offered once a session, until applied or put aside).
  let automixOn = $derived(desk ? shownOn("desk:automix", desk.automix) : false);
  let amCount = $derived(desk ? desk.channels.filter((c) => c.automix).length : 0);
  let fbList = $derived(session.cantor?.feedback ?? []);
  let starterLater = $state(false);
  let offerStarters = $derived(!!session.cantor?.offerStarters && !starterLater && !!desk?.starters.length);

  let layerId = $state("in1");
  let selected = $state<string | null>(null);
  let mix = $state<FaderMix>({ kind: "main" });
  let busTab = $state<BusTab>("aux");
  let busPageAt = $state(0);

  // Changes on their way: a dragged fader shows where it was moved to until the desk has it.
  let queued = $state(0);
  const queue = new CommandQueue((cmds) => session.command(cmds), {
    onError: (e) => toasts.error("The desk didn't take a change", e),
    onChange: () => queued++,
  });
  /** The value shown for control `key`: the one on its way, else the desk's. */
  function shown(key: string, desk: number): number {
    void queued;
    return queue.shown(key) ?? desk;
  }
  function shownOn(key: string, desk: boolean): boolean {
    void queued;
    const v = queue.shown(key);
    return v === undefined ? desk : v === 1;
  }
  const send = (key: string, cmd: CantorCommand, value?: number) => queue.push(key, cmd, value);

  let admin = $derived(session.role === "admin");
  /** The rack's and the channel window's way to the desk. */
  let ctl: Ctl = $derived({
    send,
    shown,
    shownOn,
    admin,
    run: async (what, cmds) => {
      try {
        await session.command(cmds);
        return true;
      } catch (e) {
        toasts.error(what, e);
        return false;
      }
    },
  });
  /** The channel window's channel (null: closed). */
  let openCh = $state<number | null>(null);
  /** The channel whose settings were copied (the window's Paste). */
  let copied = $state<{ n: number; name: string } | null>(null);
  /** The bus editor's bus (null: closed), and its page. */
  let openBus = $state<{ kind: BusKind; index: number } | null>(null);
  let busWinTab = $state<"eq" | "geq" | "contents" | "fx">("eq");
  /** The matrix contents screen is open. */
  let matrixOpen = $state(false);
  let busDetail = $derived(openBus ? readBus(session.desk, openBus.kind, openBus.index) : null);
  let busStrip = $derived.by(() => {
    if (!openBus || !desk) return null;
    const { kind, index } = openBus;
    const v = kind === "main" ? desk.main : kind === "stream" ? desk.stream : kind === "headphones" ? desk.headphones : (kind === "aux" ? desk.aux : kind === "group" ? desk.groups : kind === "fx" ? desk.fx : desk.matrix)[index - 1];
    return v ?? null;
  });
  let busNames = $derived(desk ? { main: desk.main.name, aux: desk.aux.map((b) => b.name), groups: desk.groups.map((b) => b.name), fx: desk.fx.map((b) => b.name), matrix: desk.matrix.map((b) => b.name) } : null);
  let fxDetail = $derived(openBus?.kind === "fx" ? readFxBus(session.desk, openBus.index) : null);
  let fxReturn = $derived(openBus?.kind === "fx" ? fxReturnTo(session.desk, openBus.index) : null);
  let fxBuses = $derived(openCh !== null ? readFxBuses(session.desk) : []);
  let chFx = $derived(openCh !== null ? readChannelFx(session.desk, openCh) : null);
  let matrices = $derived(
    desk && matrixOpen
      ? desk.matrix.map((m) => {
          const d = readBus(session.desk, "matrix", m.index);
          return { index: m.index, name: m.name, color: m.color, sources: d?.sources ?? [], held: heldSources(session.desk, m.index) };
        })
      : [],
  );
  // The editor closes when its bus goes (the desk stopped).
  $effect(() => {
    if (openBus !== null && !busDetail) openBus = null;
  });
  function openEditor(kind: BusKind, index: number, tab: "eq" | "geq" | "contents" | "fx" = kind === "fx" ? "fx" : "eq") {
    matrixOpen = false;
    busWinTab = tab;
    openBus = { kind, index };
  }
  function stepEditor(dir: number) {
    if (!openBus || !desk) return;
    openBus = stepBus(editorBuses(desk), openBus.kind, openBus.index, dir);
  }
  /** Choosing recall safes (admins). */
  let safeMode = $state(false);
  let detail = $derived(openCh !== null ? readChannel(session.desk, openCh) : null);
  let presets = $derived(readPresets(session.desk));
  let inputs = $derived(deskInputs(session.desk));
  let names = $derived(
    desk
      ? {
          channels: desk.channels.map((c) => c.name),
          aux: desk.aux.map((b) => b.name),
          auxStereo: desk.aux.map((_, i) => {
            const a = (session.desk as { settings?: { aux?: { stereo?: boolean }[] } } | null)?.settings?.aux?.[i];
            return a?.stereo === true;
          }),
          groups: desk.groups.map((b) => b.name),
          dcas: desk.dcas.map((d) => d.name),
          muteGroups: desk.muteGroups.map((g) => g.name),
        }
      : null,
  );
  // The window closes when its channel goes (a smaller desk, the desk stopped).
  $effect(() => {
    if (openCh !== null && !detail) openCh = null;
  });
  // Safes are an admin's: the mode ends when the role changes.
  $effect(() => {
    if (!admin) safeMode = false;
  });
  /** The channel window on the channel `dir` channels on, wrapping round. */
  function stepWindow(dir: number) {
    const count = desk?.channels.length ?? 0;
    if (openCh === null || !count) return;
    openCh = ((openCh - 1 + dir + count) % count) + 1;
  }
  const toggleSafe = (c: ChannelView) => {
    const on = !shownOn(`ch:${c.n}:safe`, c.safe);
    send(`ch:${c.n}:safe`, channelCmd(c.n, { safe: on }), on ? 1 : 0);
  };
  const toggleBusSafe = (b: BusView) => {
    const on = !shownOn(busKey(b, "safe"), b.safe);
    send(busKey(b, "safe"), busCmd(b.kind, b.index, { safe: on }), on ? 1 : 0);
  };

  let layers = $derived(desk ? layersOf(desk) : []);
  let layer = $derived(layers.find((l) => l.id === layerId) ?? layers[0] ?? null);
  let selKey = $derived(layer && selected && layer.strips.some((s) => stripKey(s) === selected) ? selected : layer?.strips[0] ? stripKey(layer.strips[0]) : null);
  let mixKey = $derived(mix.kind === "main" ? "main" : mix.kind === "stream" ? "stream" : `${mix.kind}${mix.index}`);
  let sendsTo = $derived(desk && mix.kind !== "main" ? mixName(desk, mix) : null);
  let page = $derived(desk ? busPage(desk, busTab, busPageAt) : null);
  let solo = $derived(desk ? soloNames(desk) : []);

  // Back to the main mix when the mix on the faders goes (a smaller desk).
  $effect(() => {
    if (!desk || mix.kind === "main" || mix.kind === "stream") return;
    const list = mix.kind === "aux" ? desk.aux : desk.fx;
    if (mix.index > list.length) mix = { kind: "main" };
  });

  const channelOf = (n: number): ChannelView | undefined => desk?.channels[n - 1];
  const dcaOf = (n: number): DcaView | undefined => desk?.dcas[n - 1];

  function channelMuted(c: ChannelView): boolean {
    if (shownOn(`ch:${c.n}:mute`, c.mute)) return true;
    return !!desk?.muteGroups.some((g) => shownOn(`mg:${g.index}`, g.on) && c.muteGroups[g.index - 1]);
  }
  const level = (c: ChannelView) => shown(`ch:${c.n}:${mixKey}`, channelLevel(c, mix));

  function setLevel(c: ChannelView, db: number) {
    send(`ch:${c.n}:${mixKey}`, channelLevelCmd(c.n, mix, db), db);
  }
  const toggleMute = (c: ChannelView) => {
    const on = !shownOn(`ch:${c.n}:mute`, c.mute);
    send(`ch:${c.n}:mute`, channelCmd(c.n, { mute: on }), on ? 1 : 0);
  };
  const toggleSolo = (c: ChannelView) => {
    const on = !shownOn(`ch:${c.n}:solo`, c.solo);
    send(`ch:${c.n}:solo`, channelCmd(c.n, { solo: on }), on ? 1 : 0);
  };
  const setPan = (c: ChannelView, pan: number) => send(`ch:${c.n}:pan`, channelCmd(c.n, { pan }), pan);
  const setDca = (d: DcaView, db: number) => send(`dca:${d.index}:fader`, dcaCmd(d.index, { fader: db }), db);
  const toggleDcaMute = (d: DcaView) => {
    const on = !shownOn(`dca:${d.index}:mute`, d.mute);
    send(`dca:${d.index}:mute`, dcaCmd(d.index, { mute: on }), on ? 1 : 0);
  };
  const busKey = (b: BusView, what: string) => `bus:${b.kind}:${b.index}:${what}`;
  const setBus = (b: BusView, db: number) => send(busKey(b, "fader"), busCmd(b.kind, b.index, { fader: db }), db);
  const toggleBusMute = (b: BusView) => {
    const on = !shownOn(busKey(b, "mute"), b.mute);
    send(busKey(b, "mute"), busCmd(b.kind, b.index, { mute: on }), on ? 1 : 0);
  };
  /** A bus as shown: its fader and mute while a change is on its way. */
  const busShown = (b: BusView): BusView => ({ ...b, fader: shown(busKey(b, "fader"), b.fader), mute: shownOn(busKey(b, "mute"), b.mute), safe: shownOn(busKey(b, "safe"), b.safe) });
  const toggleMuteGroup = (g: MuteGroupView) => {
    const on = !shownOn(`mg:${g.index}`, g.on);
    send(`mg:${g.index}`, muteGroupCmd(g.index, on), on ? 1 : 0);
  };
  function pickSends(b: BusView) {
    const m = mixOf(b);
    if (!m) return;
    mix = sameMix(mix, m) ? { kind: "main" } : m;
  }

  /** The selected strip's fader nudged by `step` dB. */
  function nudge(step: number) {
    if (!selKey) return;
    const [kind, n] = selKey.split(":");
    const i = Number(n);
    if (kind === "ch") {
      const c = channelOf(i);
      if (c) setLevel(c, nudgeDb(level(c), step));
    } else {
      const d = dcaOf(i);
      if (d) setDca(d, nudgeDb(shown(`dca:${d.index}:fader`, d.fader), step));
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !desk || !layer) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.closest("input, textarea, select, [contenteditable], [role=slider], [role=dialog], [role=alertdialog], [role=listbox]") || t.isContentEditable)) return;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      nudge((e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 0.1 : 1));
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      selected = stepStrip(layer, selKey, e.key === "ArrowLeft" ? -1 : 1);
    }
  }

  function pickLayer(id: string) {
    layerId = id;
    selected = null;
  }

  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    meters.start(() => withSession(socketUrl(conn.rest.url("/cantor/meters", {}, true)), conn.rest.sessionHeader()["X-Vesper-Session"]));
    const detach = pcAudioPort.attach(conn, session.server?.capabilities);
    return () => {
      meters.stop();
      queue.clear();
      detach();
    };
  });

  let sel = $derived.by(() => {
    if (!selKey || !desk) return null;
    const [kind, n] = selKey.split(":");
    if (kind === "ch") {
      const c = channelOf(Number(n));
      return c ? { n: c.n, num: `Ch ${c.n}`, name: c.name, color: c.color || "#3a3f4b", src: c.source || (c.parked ? "Parked: not on the desk" : "No input routed"), dca: false, safe: shownOn(`ch:${c.n}:safe`, c.safe), view: c } : null;
    }
    const d = dcaOf(Number(n));
    return d ? { n: 0, num: `DCA ${d.index}`, name: d.name, color: d.color || "#9a5f1a", src: d.members.length ? `Channels ${d.members.join(", ")}` : "No channels", dca: true, safe: false, view: null } : null;
  });
  let rackCh = $derived(sel && !sel.dca ? readChannel(session.desk, sel.n) : null);
</script>

<svelte:window onkeydown={onKey} />

{#if !desk}
  <section class="empty" data-testid="page-console" aria-label="Console">
    <SlidersVertical size={28} aria-hidden="true" />
    <p>The console shows once the desk runs.</p>
  </section>
{:else}
  <section class="console" data-testid="page-console" aria-label="Console">
    <!-- The selected channel: its main controls; the channel window has everything. -->
    <section class="rack" aria-label="Selected channel">
      <div class="selcard" style:border-top-color={sel?.color ?? "var(--line)"}>
        <span class="kicker">SELECTED · {sel?.num ?? "—"}</span>
        <span class="selname" data-testid="selected-name">{sel?.name ?? "Nothing selected"}</span>
        <span class="selsrc">{sel?.src ?? ""}</span>
        <div class="row">
          <button type="button" class="btn" onclick={() => layer && (selected = stepStrip(layer, selKey, -1))}>Previous</button>
          <button type="button" class="btn" onclick={() => layer && (selected = stepStrip(layer, selKey, 1))}>Next</button>
        </div>
        <div class="row">
          <button type="button" class="btn full" disabled={!sel || sel.dca} title="Open the channel window with every setting" onclick={() => sel && !sel.dca && (openCh = sel.n)} data-testid="full-channel">Full channel</button>
          {#if sel && !sel.dca && sel.view}
            {@const v = sel.view}
            <Tog label="Safe" color="#9a5f1a" on={sel.safe} disabled={!admin} title={admin ? "Recall safe: a snapshot's recall leaves this channel as it is" : "A site admin sets recall safes"} testid="rack-safe" onclick={() => toggleSafe(v)} />
          {/if}
        </div>
      </div>
      {#if rackCh && names}
        <Rack ch={rackCh} {ctl} auxNames={names.aux} rta={openCh === null} />
      {:else}
        <div class="rackslot" data-testid="rack-placeholder">
          {#if sel?.dca}
            A DCA moves the faders of every channel assigned to it. It has no sound of its own, so there are no settings here.
            Assign channels to it under Sends &amp; Output in each channel’s window.
          {:else}
            Select a channel to see its controls here.
          {/if}
        </div>
      {/if}
    </section>

    <div class="heads">
      <div class="banner" class:sends={!!sendsTo} class:safes={safeMode} data-testid="fader-banner">
        <h2 class="h">{safeMode ? "Recall safes: click a name to keep it as it is when a snapshot is recalled" : sendsTo ? `Channel faders are sends to ${sendsTo}` : `${layer?.title ?? ""} · main mix`}</h2>
        {#if sendsTo}<button type="button" class="btn small" onclick={() => (mix = { kind: "main" })}>Back to the main mix</button>{/if}
        <div class="grow"></div>
        {#if !safeMode}
          <button type="button" class="btn small automix" class:amon={automixOn} aria-pressed={automixOn} title={`${AUTOMIX_HELP} ${amCount ? `In it: ${amCount} channel${amCount === 1 ? "" : "s"} (each channel's window, Sends & Output).` : "No channel is in it yet: add them in each channel's window (Sends & Output)."}`} onclick={() => send("desk:automix", automixCmd(!automixOn), automixOn ? 0 : 1)} data-testid="automix">Auto-mix {automixOn ? "on" : "off"} · {amCount} ch</button>
        {/if}
        {#if admin}
          <button type="button" class="btn small" class:safeon={safeMode} aria-pressed={safeMode} onclick={() => (safeMode = !safeMode)} title="Choose the channels and buses a snapshot's recall leaves as they are" data-testid="safes-mode">{safeMode ? "Done" : "Recall safes"}</button>
        {/if}
        {#if desk.anySolo}
          <span class="solo" data-testid="solo-info" title={solo.join(", ")}>In your headphones: {solo.join(", ") || "a solo"}</span>
          <button type="button" class="btn small" onclick={() => send("clear_solo", clearSoloCmd())}>Clear solo</button>
        {/if}
      </div>
      <div class="toolhead" aria-hidden="true"></div>
      <div class="bushead">
        <h2 class="h">Mixes</h2>
        <div class="tabs" role="radiogroup" aria-label="Which mixes the bus faders show">
          {#each BUS_TABS as t (t.id)}
            <button type="button" role="radio" aria-checked={busTab === t.id} class:on={busTab === t.id} onclick={() => ((busTab = t.id), (busPageAt = 0))}>{t.label}</button>
          {/each}
        </div>
        {#if busTab === "matrix"}
          <button type="button" class="contents" aria-label="Matrix contents" title="Matrix contents: what goes into each matrix mix" onclick={() => (matrixOpen = true)} data-testid="matrix-contents"><Grid3x3 size={14} /></button>
        {/if}
        {#if page && page.pages > 1}
          <div class="pager">
            <button type="button" aria-label="Previous mixes" disabled={page.page === 0} onclick={() => (busPageAt = page.page - 1)}><ChevronLeft size={14} /></button>
            <span title={`${page.first}–${page.last} of ${page.total}`}>{page.first}–{page.last}</span>
            <button type="button" aria-label="Next mixes" disabled={page.page >= page.pages - 1} onclick={() => (busPageAt = page.page + 1)}><ChevronRight size={14} /></button>
          </div>
        {/if}
        <div class="grow"></div>
        <h2 class="h">Outputs</h2>
      </div>
    </div>

    <div class="deck">
      <aside class="layers" aria-label="Fader layers">
        <h2 class="h">Faders</h2>
        <div class="layerlist" role="radiogroup" aria-label="Fader layer">
          {#each layers as l (l.id)}
            <button type="button" role="radio" aria-checked={l.id === layer?.id} class:on={l.id === layer?.id} title={l.title} onclick={() => pickLayer(l.id)} data-testid={`layer-${l.id}`}>{l.name}</button>
          {/each}
        </div>
      </aside>

      <div class="strips" aria-label="Channel faders">
        {#each layer?.strips ?? [] as s (stripKey(s))}
          {#if s.kind === "channel"}
            {@const c = channelOf(s.n)}
            {#if c}
              {@const shownC = { ...c, solo: shownOn(`ch:${c.n}:solo`, c.solo), pan: shown(`ch:${c.n}:pan`, c.pan), safe: shownOn(`ch:${c.n}:safe`, c.safe) }}
              <Strip
                channel={shownC}
                level={level(c)}
                muted={channelMuted(c)}
                selected={selKey === stripKey(s)}
                {sendsTo}
                {automixOn}
                {safeMode}
                onselect={() => (selected = stripKey(s))}
                onsafe={() => toggleSafe(c)}
                onlevel={(db) => setLevel(c, db)}
                onmute={() => toggleMute(c)}
                onsolo={() => toggleSolo(c)}
                onpan={(p) => setPan(c, p)}
              />
            {/if}
          {:else}
            {@const d = dcaOf(s.n)}
            {#if d}
              <Strip
                dca={d}
                level={shown(`dca:${d.index}:fader`, d.fader)}
                muted={shownOn(`dca:${d.index}:mute`, d.mute)}
                selected={selKey === stripKey(s)}
                onselect={() => (selected = stripKey(s))}
                onlevel={(db) => setDca(d, db)}
                onmute={() => toggleDcaMute(d)}
              />
            {/if}
          {/if}
        {/each}
      </div>

      <ToolsPanel
        muteGroups={desk.muteGroups.map((g) => ({ ...g, on: shownOn(`mg:${g.index}`, g.on) }))}
        headphones={busShown(desk.headphones)}
        soloAfl={shownOn("desk:solo_afl", desk.soloAfl)}
        onmutegroup={toggleMuteGroup}
        onphones={(db) => setBus(desk!.headphones, db)}
        onsoloafl={(afl) => send("desk:solo_afl", soloAflCmd(afl), afl ? 1 : 0)}
      />

      <aside class="buses" aria-label="Mix and output faders">
        {#each page?.buses ?? [] as b (`${b.kind}${b.index}`)}
          {@const m = mixOf(b)}
          <BusStrip
            bus={busShown(b)}
            color={b.kind === "aux" ? "#247a76" : b.kind === "group" ? "#3b5ba0" : b.kind === "fx" ? "#b8456b" : "#7a5bd6"}
            onFaders={!!m && sameMix(mix, m)}
            feedback={feedbackFor(fbList, b.kind, b.index)}
            {safeMode}
            onsafe={() => toggleBusSafe(b)}
            onlevel={(db) => setBus(b, db)}
            onmute={() => toggleBusMute(b)}
            onsends={m ? () => pickSends(b) : undefined}
            oneditor={() => openEditor(b.kind, b.index)}
          />
        {/each}
        <div class="grow"></div>
        <BusStrip bus={busShown(desk.main)} color="#7a6be0" wide feedback={feedbackFor(fbList, "main", 1)} {safeMode} onsafe={() => toggleBusSafe(desk!.main)} onlevel={(db) => setBus(desk!.main, db)} onmute={() => toggleBusMute(desk!.main)} oneditor={() => openEditor("main", 1)} />
        <BusStrip
          bus={busShown(desk.stream)}
          color="#6e5ce6"
          wide
          onFaders={mix.kind === "stream"}
          feedback={feedbackFor(fbList, "stream", 1)}
          {safeMode}
          onsafe={() => toggleBusSafe(desk!.stream)}
          onlevel={(db) => setBus(desk!.stream, db)}
          onmute={() => toggleBusMute(desk!.stream)}
          onsends={() => pickSends(desk!.stream)}
          oneditor={() => openEditor("stream", 1)}
        />
      </aside>
    </div>
  </section>
  {#if detail && names}
    <ChannelWindow
      ch={detail}
      {ctl}
      {names}
      {inputs}
      {presets}
      {copied}
      {fxBuses}
      {chFx}
      switcher={session.cantor?.switcher ?? null}
      {automixOn}
      oncopy={() => detail && (copied = { n: detail.n, name: detail.name })}
      onstep={stepWindow}
      onclose={() => (openCh = null)}
    />
  {/if}
  {#if busDetail && busNames}
    <BusWindow
      bus={busDetail}
      {ctl}
      meter={busStrip?.meter ?? null}
      grRow={busStrip?.grRow ?? null}
      outputs={busStrip?.outputs ?? []}
      matrixNames={busNames}
      held={busDetail.kind === "matrix" ? heldSources(session.desk, busDetail.index) : 0}
      fx={fxDetail}
      {fxReturn}
      wedges={session.cantor?.wedges ?? []}
      feedback={feedbackFor(fbList, busDetail.kind, busDetail.index)}
      onmatrix={() => ((openBus = null), (matrixOpen = true))}
      bind:tab={busWinTab}
      onstep={stepEditor}
      onclose={() => (openBus = null)}
    />
  {:else if matrixOpen && busNames}
    <MatrixWindow {matrices} names={busNames} {ctl} onopen={(i) => openEditor("matrix", i, "contents")} onclose={() => (matrixOpen = false)} />
  {/if}
  {#if offerStarters && desk}
    <StartersDialog starters={desk.starters} fresh onclose={() => (starterLater = true)} />
  {/if}
{/if}

<style>
  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-dim);
  }
  .console {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--surface-app);
  }
  .h {
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-label);
    white-space: nowrap;
  }
  .btn {
    padding: 7px 12px;
    min-height: 30px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
  }
  .btn:hover:not(:disabled) {
    background: #2a2d35;
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .btn.small {
    padding: 4px 10px;
    min-height: 28px;
  }
  .rack {
    flex: none;
    height: clamp(186px, 22vh, 236px);
    box-sizing: border-box;
    display: flex;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
    background: #15161a;
  }
  .selcard {
    flex: none;
    width: 176px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 4px;
    overflow: hidden;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-top: 4px solid;
  }
  .kicker {
    color: #8a8e9a;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
  }
  .selname {
    font-size: 18px;
    font-weight: 800;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .selsrc {
    flex: 1 1 0;
    min-height: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.4;
  }
  .row {
    display: flex;
    gap: 4px;
  }
  .row .btn {
    flex: 1;
    padding: 5px 0;
  }
  .rackslot {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    padding: 10px 16px;
    border-radius: 8px;
    border: 1px dashed #3a3d46;
    background: var(--surface-panel);
    color: var(--text-label);
    line-height: 1.5;
  }
  .heads {
    flex: none;
    height: 40px;
    display: flex;
  }
  .banner {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
  }
  .banner.sends {
    background: #12292a;
  }
  .automix.amon {
    background: #2f7d6b;
    border-color: #4fb39a;
    color: #fff;
  }
  .banner.safes {
    background: #2a2010;
  }
  .banner.safes .h {
    color: #e4b56a;
  }
  .btn.safeon {
    background: #9a5f1a;
    border-color: #e4a23a;
  }
  .row .btn.full {
    flex: 1;
  }
  .banner.sends .h {
    color: #7fd6d2;
  }
  .grow {
    flex: 1;
  }
  .solo {
    color: #e4d27a;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .toolhead {
    flex: none;
    width: 161px;
    background: #15161a;
    border-left: 1px solid var(--line);
  }
  .bushead {
    flex: none;
    width: 520px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 12px;
    background: #15161a;
    border-left: 1px solid var(--line);
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: 7px;
    background: var(--surface-app);
    border: 1px solid var(--line);
  }
  .tabs button {
    padding: 4px 10px;
    min-height: 26px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
  }
  .tabs button.on {
    background: #2f2a55;
  }
  .pager {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .pager button {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
  }
  .contents {
    flex: none;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid #7a5bd6;
    background: #24223a;
    color: #c9bfff;
    cursor: pointer;
  }
  .contents:hover {
    background: #2f2a55;
  }
  .pager button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .deck {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .layers {
    flex: none;
    width: 72px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 4px 6px 10px 8px;
    background: #15161a;
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  .layers .h {
    text-align: center;
  }
  .layerlist {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .layerlist button {
    min-height: 44px;
    padding: 4px 2px;
    border-radius: 6px;
    border: 1px solid var(--line);
    background: var(--surface-panel);
    color: var(--text);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  .layerlist button.on {
    background: #24223a;
    border-color: var(--accent);
  }
  .strips {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 3px;
    padding: 0 10px 10px 8px;
    overflow-x: auto;
    overflow-y: hidden;
  }
  .buses {
    flex: none;
    width: 520px;
    box-sizing: border-box;
    display: flex;
    gap: 3px;
    padding: 0 12px 10px;
    background: #15161a;
    border-left: 1px solid var(--line);
  }
</style>
