<script lang="ts">
  // Phones: the musicians' phones (talkback over IDN Voice, their in-ear mixes). The phones are
  // the site's (paired once, for every program; Vesper Site Manager ▸ Devices names, archives
  // and dates them): here operators add one, mute, talk, tick the mixes a phone may use and
  // change any mix's levels; admins also remove one from the site and set the talkback channel
  // up (its name, latency mode, desk channel). A tablet's browser is a device too: it plays no
  // sound and sets the in-ear packs it is given, aux buses marked here ("In-ear packs"; the page
  // it opens is Site Manager's build, `src/mix`). The page reads
  // `/cantor/voice` again on the desk's events while it is open: the desk's state read again
  // (`cantorChanged` with a new desk version: who talks, who listens to which mix) and Vesper's
  // own settings changed (its `configVersion`: phones paired, named, muted), at most every
  // `RELOAD_MS`; a slow poll (`POLL_MS`) stays for what may move without a new version. The
  // mixes are the desk's own state.
  //
  // Not here yet (IDN Open Protocol v0.4.32-Beta67 offers no way): a send of the phones' channel
  // into the engineer's headphones (the headphone bus plays what is soloed: "Solo" below).
  import { onMount } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import Mic from "lucide-svelte/icons/mic";
  import MicOff from "lucide-svelte/icons/mic-off";
  import Trash from "lucide-svelte/icons/trash-2";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Headphones from "lucide-svelte/icons/headphones";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import type { CantorVoice, CantorVoiceDevice, CantorVoiceLatency, CantorVoiceSends, PatchCantorVoiceDevice, PhoneKind, PhonePairing } from "$protocol";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import { SiteClient } from "@vesper/client/site";
  import { patchVoiceDevice, putVoiceSends, putVoiceSetup, readVoice } from "../cantorApi";
  import { auxNames } from "../config/config";
  import { pcAudioPort } from "../console/pcAudioPort.svelte";
  import {
    LATENCIES,
    coalesce,
    dbText,
    deviceLists,
    deviceStatus,
    iemMixes,
    listeningName,
    mixChannelCmd,
    packChoices,
    sendsNeedConfirm,
    sendsWarning,
    talkMicChannel,
    toggleAux,
    toggleMix,
    unmarkWarning,
  } from "./devices";

  const RELOAD_MS = 250;
  const POLL_MS = 10_000;

  let voice = $state.raw<CantorVoice | null>(null);
  let loadError = $state<string | null>(null);
  let busy = $state(false);
  let admin = $derived(session.role === "admin");
  let lists = $derived(deviceLists(voice));
  let desk = $derived(session.desk);
  let mic = $derived(talkMicChannel(desk));
  let mixes = $derived(iemMixes(desk, mic ? [mic] : []));
  let aux = $derived(auxNames(desk));
  let packs = $derived(packChoices(session.cantor?.packs ?? [], aux));
  let deskChannels = $derived(
    (() => {
      const s = (desk as { settings?: { channels?: { name?: string }[] } } | null)?.settings?.channels ?? [];
      return s.map((c, i) => ({ value: i + 1, label: `${i + 1}${c?.name ? ` · ${c.name}` : ""}` }));
    })(),
  );

  async function load() {
    const conn = session.conn;
    if (!conn) return;
    try {
      voice = await readVoice(conn);
      loadError = null;
    } catch (e) {
      loadError = e instanceof Error ? e.message : String(e);
    }
  }
  const reload = coalesce(() => void load(), RELOAD_MS);
  // The desk's events: its state read again, Vesper's settings' version moved.
  let deskMark = $derived(session.desk);
  let configMark = $derived(session.cantor?.configVersion);
  $effect(() => {
    void deskMark;
    void configMark;
    reload.kick();
  });
  onMount(() => {
    const t = setInterval(() => reload.kick(), POLL_MS);
    return () => {
      clearInterval(t);
      reload.stop();
    };
  });

  /** Runs one change; its answer (the phones as they are now) shown. */
  async function act<T>(what: string, fn: (conn: NonNullable<typeof session.conn>) => Promise<T>): Promise<T | null> {
    const conn = session.conn;
    if (!conn) return null;
    busy = true;
    try {
      const r = await fn(conn);
      if (r && typeof r === "object" && "devices" in r) voice = r as unknown as CantorVoice;
      return r;
    } catch (e) {
      toasts.error(what, e);
      return null;
    } finally {
      busy = false;
    }
  }

  // ---- Pairing (with the site) ----
  let naming = $state<string | null>(null);
  let kind = $state<PhoneKind>("phone");
  const KINDS: { value: PhoneKind; label: string }[] = [
    { value: "phone", label: "A phone" },
    { value: "browser", label: "A browser for an in-ear mix" },
  ];
  let pairing = $state.raw<PhonePairing | null>(null);
  async function addDevice() {
    const name = naming ?? "";
    const p = await act("The device wasn't added", (c) => new SiteClient(c.rest).addPhone(name, kind));
    if (p) {
      naming = null;
      pairing = p;
      void load();
    }
  }
  async function newCode(d: CantorVoiceDevice) {
    const p = await act(`${d.name} got no new code`, (c) => new SiteClient(c.rest).newPhoneCode(d.id));
    if (p) {
      pairing = p;
      void load();
    }
  }
  let pairingDevice = $derived(pairing ? voice?.devices.find((d) => d.id === pairing!.phone.id) : undefined);
  // ---- A device ----
  function patch(d: CantorVoiceDevice, body: PatchCantorVoiceDevice, what: string) {
    return act(what, (c) => patchVoiceDevice(c, d.id, body));
  }
  let removing = $state<CantorVoiceDevice | null>(null);
  /** Removed from the site: gone for every program. */
  async function remove(d: CantorVoiceDevice) {
    removing = null;
    await act(`${d.name} wasn't removed`, (c) => new SiteClient(c.rest).removePhone(d.id));
    void load();
  }

  // ---- Talk (this PC's talkback microphone, held) ----
  const talk = pcAudioPort.talk;
  let held = $state<string | null>(null);
  function hold(e: PointerEvent, who: string, devices: string[] | null) {
    if (e.button > 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    held = who;
    if (devices) talk.pressPhones(devices);
    else talk.press("inEars");
  }
  function letGo() {
    if (held === null) return;
    held = null;
    talk.release();
  }
  function holdKey(e: KeyboardEvent, who: string, devices: string[] | null) {
    if ((e.key === " " || e.key === "Enter") && !e.repeat) {
      e.preventDefault();
      if (e.type === "keyup") return letGo();
      held = who;
      if (devices) talk.pressPhones(devices);
      else talk.press("inEars");
    }
  }

  // ---- Where the phones' talkback goes ----
  let confirmSends = $state.raw<CantorVoiceSends | null>(null);
  function sends(next: CantorVoiceSends) {
    const was = voice?.sends ?? { aux: [], main: false, stream: false };
    if (sendsNeedConfirm(was, next)) {
      confirmSends = next;
      return;
    }
    void act("Where talkback goes didn't change", (c) => putVoiceSends(c, next));
  }
  function confirmed() {
    const next = confirmSends;
    confirmSends = null;
    if (next) void act("Where talkback goes didn't change", (c) => putVoiceSends(c, next, true));
  }
  let soloed = $derived(
    voice?.deskChannel ? (desk as { settings?: { channels?: { solo?: boolean }[] } } | null)?.settings?.channels?.[voice.deskChannel - 1]?.solo === true : false,
  );
  function solo(on: boolean) {
    const n = voice?.deskChannel;
    if (!n) return;
    void session.command([{ cmd: "channel", body: { n, solo: on } }]).catch((e) => toasts.error("The solo didn't change", e));
  }

  // ---- Setup (admins) ----
  let channelName = $state("");
  $effect(() => {
    if (voice && !channelName) channelName = voice.channel;
  });
  function setup(body: { channel?: string; latency?: CantorVoiceLatency; deskChannel?: number | null }) {
    void act("The talkback channel wasn't set up", (c) => putVoiceSetup(c, body));
  }

  // ---- In-ear packs ----
  let unmarking = $state.raw<{ aux: number[]; name: string; warning: string } | null>(null);
  function markPack(n: number, on: boolean) {
    const next = toggleAux(session.cantor?.packs ?? [], n, on);
    const name = aux[n - 1] ?? `Aux ${n}`;
    const warning = on ? null : unmarkWarning(voice, n, name);
    if (warning) unmarking = { aux: next, name, warning };
    else setPacks(next);
  }
  function setPacks(aux: number[]) {
    unmarking = null;
    void session.command([{ cmd: "packs", body: { aux } }]).catch((e) => toasts.error("The in-ear packs didn't change", e));
  }

  // ---- In-ear mixes ----
  let mixId = $state<string>("");
  let mix = $derived(mixes.find((m) => m.id === mixId) ?? mixes[0]);
  function mixCmd(n: number, entry: Parameters<typeof mixChannelCmd>[2]) {
    if (!mix) return;
    void session.command([mixChannelCmd(mix.id, n, entry)]).catch((e) => toasts.error("The mix didn't change", e));
  }
  const deviceOf = (user: string) => voice?.devices.find((d) => d.user === user);
</script>

<div class="page" data-testid="page-phones">
  <div class="content">
    <div class="head">
      <h2>Phones</h2>
      <span class="grow"></span>
      <div
        class="talkall"
        role="button"
        tabindex="0"
        aria-pressed={held === "all"}
        class:on={held === "all"}
        title="Hold to talk into every in-ear mix with this computer's talkback microphone"
        data-testid="talk-all"
        onpointerdown={(e) => hold(e, "all", null)}
        onpointerup={letGo}
        onpointercancel={letGo}
        onkeydown={(e) => holdKey(e, "all", null)}
        onkeyup={(e) => holdKey(e, "all", null)}
      >
        <Mic size={14} aria-hidden="true" /> Talk to all
      </div>
      <Button variant="primary" icon={Plus} disabled={busy || !voice?.available} onclick={() => ((naming = ""), (kind = "phone"))} data-testid="add-device">Add a device</Button>
    </div>
    {#if loadError}
      <p class="error" role="alert">{loadError}</p>
    {:else if voice && !voice.available}
      <p class="error" role="alert">{voice.problem ?? "IDN Voice doesn't run on this server."}</p>
    {:else if voice && !voice.setUp}
      <p class="note" role="status">
        {admin ? "Set the talkback channel up below first: the phones talk on it." : "A site admin sets the talkback channel up first (below): the phones talk on it."}
      </p>
    {/if}
    {#if talk.problem && held}
      <p class="error" role="alert">{talk.problem}</p>
    {/if}

    <div class="card" data-testid="device-list">
      <h3>Devices</h3>
      {#if !lists.live.length}
        <p class="meta">No devices yet. Add a device, then scan its QR code with it (or type the code).</p>
      {:else}
        <table class="devices">
          <thead>
            <tr>
              <th class="light"><span class="sr">Talking</span></th>
              <th>Name</th>
              <th>Talk</th>
              <th>Mute</th>
              <th>Listens to</th>
              <th>Mixes it may use or set</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each lists.live as d (d.id)}
              {@const browser = d.kind === "browser"}
              <tr class:talking={d.talking && !d.muted} data-testid={`device-${d.name}`}>
                <td class="light">{#if !browser}<span class="dot" class:lit={d.talking && !d.muted} title={d.talking ? "Talking" : "Not talking"}></span>{/if}</td>
                <td>
                  <div class="name">{d.name}</div>
                  <div class="meta">{deviceStatus(d)}</div>
                </td>
                {#if browser}
                  <td colspan="3" class="meta">A browser: no sound, no talkback</td>
                {:else}
                  <td>
                    <div
                      class="hold"
                      role="button"
                      tabindex="0"
                      aria-pressed={held === d.id}
                      aria-disabled={d.state !== "active"}
                      class:on={held === d.id}
                      title={`Hold to talk into the in-ear mix ${d.name} listens to`}
                      onpointerdown={(e) => d.state === "active" && hold(e, d.id, [d.id])}
                      onpointerup={letGo}
                      onpointercancel={letGo}
                      onkeydown={(e) => d.state === "active" && holdKey(e, d.id, [d.id])}
                      onkeyup={(e) => holdKey(e, d.id, [d.id])}
                    >
                      <Mic size={13} aria-hidden="true" /> Talk
                    </div>
                  </td>
                  <td>
                    <Button
                      size="sm"
                      variant={d.muted ? "danger" : "secondary"}
                      pressed={d.muted}
                      icon={d.muted ? MicOff : Mic}
                      disabled={busy || d.state !== "active"}
                      title={d.muted ? `${d.name} can't talk: unmute` : `Mute ${d.name}'s talkback`}
                      onclick={() => void patch(d, { muted: !d.muted }, "The mute didn't change")}>{d.muted ? "Muted" : "Mute"}</Button
                    >
                  </td>
                  <td>{listeningName(d, mixes) || "—"}</td>
                {/if}
                <td>
                  {#if browser}
                    {#if !packs.length}
                      <span class="meta">Mark an aux bus as an in-ear pack first (below)</span>
                    {:else}
                      <div class="ticks">
                        {#each packs as p (p.bus)}
                          <label class="tick">
                            <input
                              type="checkbox"
                              checked={d.packs.includes(p.bus)}
                              disabled={busy}
                              onchange={(e) => void patch(d, { packs: toggleAux(d.packs, p.bus, (e.currentTarget as HTMLInputElement).checked) }, "Its in-ear packs didn't change")}
                            />
                            {p.name}
                          </label>
                        {/each}
                      </div>
                    {/if}
                  {:else if !mixes.length}
                    <span class="meta">No in-ear mixes on the desk</span>
                  {:else}
                    <div class="ticks">
                      {#each mixes as m (m.id)}
                        <label class="tick">
                          <input
                            type="checkbox"
                            checked={d.mixes.includes(m.id)}
                            disabled={busy}
                            onchange={(e) => void patch(d, { mixes: toggleMix(d.mixes, m.id, (e.currentTarget as HTMLInputElement).checked, mixes) }, "The mixes didn't change")}
                          />
                          {m.name}
                        </label>
                      {/each}
                    </div>
                  {/if}
                </td>
                <td class="acts">
                  {#if d.state === "pending"}
                    <Button size="sm" icon={RotateCcw} disabled={busy} title={`A new pairing code for ${d.name}`} onclick={() => void newCode(d)}>New code</Button>
                  {/if}
                  {#if admin}
                    <Button size="sm" variant="ghost" icon={Trash} iconOnly aria-label={`Remove ${d.name} from the site`} title={`Remove ${d.name} from the site`} disabled={busy} onclick={() => (removing = d)} />
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
      {#if lists.archived.length}
        <p class="meta" data-testid="archived">Archived (off): {lists.archived.join(", ")}.</p>
      {/if}
      {#if voice?.devices.length}
        <p class="meta">Names, expiry dates and archived devices: Vesper Site Manager ▸ Devices.</p>
      {/if}
    </div>

    <div class="cols">
      <div class="card" data-testid="talkback-card">
        <h3>Talkback</h3>
        {#if voice?.setUp}
          <p class="meta">
            The phones talk on <strong>{voice.channel}</strong>{voice.deskChannel ? `, on desk channel ${voice.deskChannel}` : ""}{voice.source ? ` (${voice.source})` : ""}.
          </p>
          {#if voice.deskChannel}
            <div class="row">
              <Headphones size={14} aria-hidden="true" />
              <span class="grow">Your headphones: solo the channel to hear it there.</span>
              <Button size="sm" pressed={soloed} onclick={() => solo(!soloed)} data-testid="talkback-solo">{soloed ? "Soloed" : "Solo"}</Button>
            </div>
            <h4>Also send it to</h4>
            <div class="ticks">
              {#each aux as name, i (i)}
                <label class="tick">
                  <input type="checkbox" checked={voice.sends.aux.includes(i + 1)} disabled={busy} onchange={(e) => sends({ ...voice!.sends, aux: toggleAux(voice!.sends.aux, i + 1, (e.currentTarget as HTMLInputElement).checked) })} />
                  {name}
                </label>
              {/each}
            </div>
            <div class="ticks">
              <label class="tick warn"><input type="checkbox" checked={voice.sends.main} disabled={busy} onchange={(e) => sends({ ...voice!.sends, main: (e.currentTarget as HTMLInputElement).checked })} /> Main mix</label>
              <label class="tick warn"><input type="checkbox" checked={voice.sends.stream} disabled={busy} onchange={(e) => sends({ ...voice!.sends, stream: (e.currentTarget as HTMLInputElement).checked })} /> Stream</label>
            </div>
          {:else}
            <p class="meta">Not on a desk channel yet{admin ? ": choose one below." : "."}</p>
          {/if}
        {/if}
        <h4>Setup {admin ? "" : "(admins)"}</h4>
        <div class="form" class:ro={!admin}>
          <label>
            <span>Channel name</span>
            <input type="text" maxlength="64" bind:value={channelName} disabled={!admin || busy} onchange={() => channelName.trim() && channelName.trim() !== voice?.channel && setup({ channel: channelName.trim() })} />
          </label>
          <div class="lbl">
            <span>Latency</span>
            {#if admin}
              <Segmented label="Latency" size="sm" options={LATENCIES} value={voice?.latency ?? "standard"} onchange={(v: CantorVoiceLatency) => setup({ latency: v })} />
            {:else}
              <span>{LATENCIES.find((l) => l.value === voice?.latency)?.label ?? "Standard"}</span>
            {/if}
          </div>
          <label>
            <span>Desk channel</span>
            <select
              disabled={!admin || busy}
              value={voice?.deskChannel ?? 0}
              onchange={(e) => {
                const n = Number((e.currentTarget as HTMLSelectElement).value);
                setup({ deskChannel: n || null });
              }}
            >
              <option value={0}>None</option>
              {#each deskChannels as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
            </select>
          </label>
          {#if admin && !voice?.setUp}
            <div><Button variant="primary" disabled={busy} onclick={() => setup({ channel: channelName.trim() || undefined })} data-testid="voice-setup">Set up the talkback channel</Button></div>
          {/if}
        </div>
      </div>

      <div class="card" data-testid="packs-card">
        <h3>In-ear packs</h3>
        <p class="meta">Aux buses that feed a musician's in-ear pack. A browser that is given one sets its levels, and nothing else on the desk.</p>
        <div class="ticks">
          {#each aux as name, i (i)}
            <label class="tick">
              <!-- (Asked first when somebody has it: the tick stays until then.) -->
              <input
                type="checkbox"
                checked={packs.some((p) => p.bus === i + 1)}
                disabled={busy}
                onchange={(e) => {
                  const box = e.currentTarget as HTMLInputElement;
                  const on = box.checked;
                  box.checked = !on;
                  markPack(i + 1, on);
                }}
              />
              {name}
            </label>
          {/each}
        </div>
      </div>

      <div class="card" data-testid="mixes-card">
        <h3>In-ear mixes</h3>
        {#if !mixes.length}
          <p class="meta">The desk has no in-ear mixes yet (Config ▸ Monitoring &amp; IEM).</p>
        {:else if mix}
          <Segmented label="Mix" size="sm" options={mixes.map((m) => ({ value: m.id, label: m.name }))} value={mix.id} onchange={(v: string) => (mixId = v)} />
          <p class="meta">
            {#if mix.who.length}
              Listening now: {mix.who.map((w) => deviceOf(w.user)?.name ?? (w.user.startsWith("phone:") ? "a removed phone" : w.name)).join(", ")}
            {:else}
              Nobody listens to this mix now.
            {/if}
          </p>
          {#if !mix.channels.length}
            <p class="meta">No channels are marked for the in-ears (Console ▸ a channel ▸ In-ears).</p>
          {:else}
            <table class="mix" data-testid="mix-levels">
              <tbody>
                {#each mix.channels as c (c.n)}
                  <tr class:out={!c.on}>
                    <td><label class="tick"><input type="checkbox" checked={c.on} onchange={(e) => mixCmd(c.n, (e.currentTarget as HTMLInputElement).checked ? { levelDb: 0 } : null)} /> {c.name}</label></td>
                    <td class="lvl">
                      <input type="range" min="-60" max="10" step="0.5" value={c.on ? c.levelDb : -60} disabled={!c.on} aria-label={`${c.name} in ${mix.name}`} onchange={(e) => mixCmd(c.n, { levelDb: Number((e.currentTarget as HTMLInputElement).value) })} />
                    </td>
                    <td class="db">{c.on ? dbText(c.levelDb) : ""}</td>
                    <td>
                      <Button size="sm" variant={c.on && c.mute ? "danger" : "ghost"} pressed={c.on && c.mute} disabled={!c.on} aria-label={`Mute ${c.name} in ${mix.name}`} onclick={() => mixCmd(c.n, { mute: !c.mute })}
                        >M</Button
                      >
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        {/if}
      </div>
    </div>
  </div>
</div>

{#if naming !== null}
  <Dialog title="Add a device" onclose={() => (naming = null)} width={420}>
    <form
      id="name-phone"
      class="pair"
      onsubmit={(e) => {
        e.preventDefault();
        void addDevice();
      }}
    >
      <Segmented label="What is it?" size="sm" options={KINDS} value={kind} onchange={(v: PhoneKind) => (kind = v)} />
      <label class="nm">
        <span>Name</span>
        <!-- svelte-ignore a11y_autofocus -->
        <input type="text" maxlength="64" placeholder={kind === "browser" ? "Whose tablet is it?" : "Whose phone is it?"} bind:value={naming} autofocus data-testid="device-name" />
      </label>
      {#if kind === "browser"}
        <p class="meta">A tablet or phone where a musician sets the mix of their own in-ear pack. No app needed; it plays no sound itself.</p>
      {/if}
      <p class="meta">It joins the whole site, not only this desk.</p>
    </form>
    {#snippet footer()}
      <Button onclick={() => (naming = null)}>Cancel</Button>
      <Button variant="primary" type="submit" form="name-phone" disabled={busy} data-testid="show-code">Show its code</Button>
    {/snippet}
  </Dialog>
{/if}

{#if pairing}
  <Dialog title={pairing.phone.name} onclose={() => (pairing = null)} width={460}>
    <div class="pair" data-testid="pairing">
      {#if pairingDevice?.state === "active"}
        <p>{pairing.phone.kind === "browser" ? "The browser is paired. Tick the in-ear packs it may set in the list." : "The phone is paired. Tick the mixes it may use in the list."}</p>
      {:else}
        {#if pairing.phone.kind === "browser"}
          <p>Scan this code with the tablet's camera, or open <strong class="at">{pairing.link.split("#")[0]}</strong> in its browser and type the code.</p>
        {:else}
          <p>On the musician's phone, scan this code in the Vesper app, or type the pairing code.</p>
        {/if}
        <div class="qr" aria-label="Pairing QR code">{@html pairing.qrSvg}</div>
        <p class="code" data-testid="pairing-code">{pairing.code}</p>
        <p class="meta">The code works once, until {new Date(pairing.expiresMs).toLocaleString()}.</p>
      {/if}
    </div>
    {#snippet footer()}
      <Button variant="primary" onclick={() => (pairing = null)}>Done</Button>
    {/snippet}
  </Dialog>
{/if}

{#if confirmSends}
  <Dialog title="Send talkback there?" onclose={() => (confirmSends = null)} width={440}>
    <p class="warnbox" data-testid="sends-warning"><TriangleAlert size={16} aria-hidden="true" /> {sendsWarning(confirmSends, voice?.sends ?? { aux: [], main: false, stream: false })}</p>
    {#snippet footer()}
      <Button onclick={() => (confirmSends = null)}>Cancel</Button>
      <Button variant="danger" onclick={confirmed} data-testid="sends-confirm">Send it there</Button>
    {/snippet}
  </Dialog>
{/if}

{#if unmarking}
  {@const u = unmarking}
  <Dialog title={`Unmark ${u.name} as an in-ear pack?`} onclose={() => (unmarking = null)} width={420}>
    <p data-testid="unmark-warning">{u.warning}</p>
    {#snippet footer()}
      <Button onclick={() => (unmarking = null)}>Cancel</Button>
      <Button variant="danger" onclick={() => setPacks(u.aux)} data-testid="unmark-confirm">Unmark it</Button>
    {/snippet}
  </Dialog>
{/if}

{#if removing}
  {@const d = removing}
  <Dialog title={`Remove ${d.name} from the site?`} onclose={() => (removing = null)} width={420}>
    <p>It stops at once and is gone from every program of the site, not only from this desk. To use it again, add it as a new device.</p>
    {#snippet footer()}
      <Button onclick={() => (removing = null)}>Cancel</Button>
      <Button variant="danger" onclick={() => void remove(d)} data-testid="remove-confirm">Remove</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .content {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px 24px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 12px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
  }
  h3 {
    margin: 0 0 10px;
    font-size: 13px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .card h3 + .meta {
    margin-top: 0;
  }
  h4 {
    margin: 14px 0 6px;
    font-size: 12px;
    color: var(--text-label);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
    gap: 14px;
    align-items: start;
  }
  .card {
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 14px;
    margin-bottom: 14px;
  }
  .meta {
    color: var(--text-meta);
    font-size: 12px;
    margin: 4px 0;
  }
  p {
    margin: 4px 0;
  }
  .error {
    color: var(--danger-text);
    background: rgba(229, 72, 77, 0.12);
    border: 1px solid rgba(229, 72, 77, 0.4);
    padding: 8px 10px;
    border-radius: var(--r);
    margin: 0 0 12px;
  }
  .note {
    background: var(--surface-raised);
    border: 1px solid var(--line);
    padding: 8px 10px;
    border-radius: var(--r);
    margin: 0 0 12px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    text-align: left;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-meta);
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 6px;
    vertical-align: middle;
    border-bottom: 1px solid var(--line-soft, var(--line));
  }
  tr.talking td {
    background: var(--live-soft);
  }
  .light {
    width: 18px;
  }
  .dot {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--surface-raised);
    border: 1px solid var(--line);
  }
  .dot.lit {
    background: var(--live);
    border-color: var(--live);
    box-shadow: 0 0 6px var(--live);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  .name {
    font-weight: 600;
  }
  .ticks {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
  }
  .tick {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12.5px;
    white-space: nowrap;
  }
  .tick.warn {
    color: var(--warn-text, var(--text));
  }
  .acts {
    white-space: nowrap;
    text-align: right;
  }
  .hold,
  .talkall {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-raised);
    cursor: pointer;
    user-select: none;
    touch-action: none;
    font-size: 12.5px;
  }
  .talkall {
    padding: 6px 12px;
    font-size: 13px;
  }
  .hold[aria-disabled="true"] {
    opacity: 0.45;
    cursor: default;
  }
  .hold.on,
  .talkall.on {
    background: var(--live);
    border-color: var(--live);
    color: #fff;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 8px 0;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .form label,
  .form .lbl,
  .nm {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-label);
  }
  .form.ro {
    opacity: 0.75;
  }
  table.mix td {
    padding: 4px 6px;
  }
  table.mix tr.out td {
    color: var(--text-meta);
  }
  .lvl input {
    width: 100%;
  }
  .db {
    width: 52px;
    text-align: right;
    font-variant-numeric: tabular-nums;
    font-size: 12px;
  }
  .pair {
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: stretch;
  }
  .at {
    user-select: all;
  }
  .qr {
    align-self: center;
    width: 220px;
    height: 220px;
    background: #fff;
    padding: 8px;
    border-radius: 8px;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
  }
  .code {
    text-align: center;
    font-size: 26px;
    font-weight: 700;
    letter-spacing: 0.12em;
    font-variant-numeric: tabular-nums;
  }
  .warnbox {
    display: flex;
    gap: 8px;
    align-items: flex-start;
  }
</style>
