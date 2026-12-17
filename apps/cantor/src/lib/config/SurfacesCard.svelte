<script lang="ts">
  // Config ▸ Control surfaces (admins): IDN's desk drives a Mackie Control surface over MIDI
  // (eight faders, master, mute, solo, select, pan, banks, scribble strips, meters) and takes
  // OSC from tablets on UDP. Each off until turned on here; both are full control of the desk
  // on the local network with no sign-in (OSC: only the allow list's senders; it takes at least
  // one).
  // No mapping editor: the desk's own mapping.
  // Who is on the OSC port (IDN Beta69): the senders connected now and the refused ones, with
  // "Allow this address" (the allow list as read, that address added). Read when the card
  // opens, when the status's OSC counts change (one comes, goes, subscribes or is refused) or
  // Cantor's settings change (another admin), and every OSC_PEOPLE_EVERY_MS while OSC listens;
  // "12 s ago" counts on from the read. A read never overwrites what is being typed, and one
  // that started before a change was sent is dropped. Changes go with the `rev` of the read
  // they were made on: changed elsewhere since, the server refuses them (409) and the card
  // shows the surfaces as they are now.
  import { onMount, untrack } from "svelte";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import type { CantorSurfaces, PutCantorSurfaces } from "$protocol";
  import { ApiRequestError, errorText } from "@vesper/client";
  import Button from "@vesper/ui/Button.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import { putSurfaces, readSurfaces } from "../cantorApi";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import { agoNow, agoText, allowAddressPut, MAX_OSC_ALLOW, messagesText, OSC_PEOPLE_EVERY_MS, oscCountKey, oscMarks, oscPortProblem, readAllowList, sameFields, senderText, surfaceFields, type SurfaceFields } from "./config";

  let { readOnly }: { readOnly: boolean } = $props();
  let s = $state.raw<CantorSurfaces | null>(null);
  /** When `s` was read (ms): the senders' "ago" counts on from it. */
  let readAt = $state(0);
  let now = $state(Date.now());
  let problem = $state<string | null>(null);
  let busy = $state(false);
  // What is being edited (from `s` when read).
  let mackieOn = $state(false);
  let mackiePort = $state("");
  let oscOn = $state(false);
  let oscPort = $state(9000);
  let allowText = $state("");
  let allow = $derived(readAllowList(allowText));
  let portProblem = $derived(oscOn ? oscPortProblem(oscPort) : null);
  let dirty = $derived(
    !!s &&
      (mackieOn !== !!s.mackie.port ||
        (mackieOn && mackiePort.trim() !== (s.mackie.port ?? "")) ||
        oscOn !== s.osc.on ||
        (oscOn && (oscPort !== s.osc.port || allow.allow.join(",") !== s.osc.allow.join(",")))),
  );

  /** What the last take() wrote into the edit fields, and the `rev` of that read. */
  let taken: SurfaceFields | null = null;
  let takenRev: number | undefined;
  /** Grows when a change is sent: a read that started before it is older than its answer. */
  let sent = 0;
  const fields = (): SurfaceFields => ({ mackieOn, mackiePort, oscOn, oscPort, allowText });

  /** Shows a read (the state lines, who is on the OSC port). */
  function show(v: CantorSurfaces) {
    s = v;
    readAt = Date.now();
    now = readAt;
  }

  /** Shows a read and puts it in the edit fields. */
  function take(v: CantorSurfaces) {
    show(v);
    const f = surfaceFields(v);
    mackieOn = f.mackieOn;
    mackiePort = f.mackiePort;
    oscOn = f.oscOn;
    oscPort = f.oscPort;
    allowText = f.allowText;
    taken = f;
    takenRev = v.rev;
  }

  async function load() {
    const conn = session.conn;
    if (!conn || readOnly) return;
    const at = sent;
    try {
      const v = await readSurfaces(conn);
      if (busy || at !== sent) return;
      take(v);
      problem = null;
    } catch (e) {
      problem = errorText(e);
    }
  }

  /** Reads who is on the OSC port again (the whole read): the edit fields take it only while
   *  nothing was typed in them since the last take. */
  async function refresh() {
    const conn = session.conn;
    if (!conn || readOnly || busy) return;
    const at = sent;
    try {
      const v = await readSurfaces(conn);
      if (busy || at !== sent) return;
      if (taken && sameFields(fields(), taken)) take(v);
      else show(v);
      problem = null;
    } catch {
      /* kept as it was; the next read tries again */
    }
  }

  /** Sends a change; refused because the surfaces changed elsewhere since its read: they are
   *  read again (the edit fields too) and the card says so. True when it was taken. */
  async function send(body: PutCantorSurfaces): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    busy = true;
    sent++;
    try {
      take(await putSurfaces(conn, body));
      return true;
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 409) {
        toasts.push("error", "Someone else changed the control surfaces meanwhile. They're shown as they are now: make your change again.");
        try {
          take(await readSurfaces(conn));
        } catch {
          /* the next read shows them */
        }
      } else toasts.push("error", errorText(e));
      return false;
    } finally {
      busy = false;
    }
  }

  /** "Allow this address": the allow list as read, with `address` added. */
  async function allowAddress(address: string) {
    if (!s) return;
    const a = allowAddressPut(s, address);
    if ("problem" in a) {
      toasts.push("error", a.problem);
      return;
    }
    if (await send(a.put)) toasts.push("info", `${address} is allowed: the desk takes its OSC from its next message.`);
  }

  async function save() {
    await send({
      ...(takenRev !== undefined ? { rev: takenRev } : {}),
      ...(mackieOn && mackiePort.trim() ? { mackie: mackiePort.trim() } : {}),
      ...(oscOn ? { osc: { port: oscPort, allow: allow.allow } } : {}),
    });
  }

  $effect(() => {
    void session.conn;
    void load();
  });

  // The status's OSC counts or Cantor's settings changed: read the list again (not at the first
  // run: load reads).
  let countKey = $derived(`${oscCountKey(session.cantor?.osc)}|${session.cantor?.configVersion ?? ""}`);
  let seenKey: string | null = null;
  $effect(() => {
    const k = countKey;
    if (seenKey !== null && k !== seenKey) untrack(() => void refresh());
    seenKey = k;
  });

  let listening = $derived(!!s?.osc.on && !!s?.osc.listening);
  onMount(() => {
    // Seconds tick for "ago"; the list read again now and then while OSC listens.
    const tick = setInterval(() => {
      if (listening) now = Date.now();
    }, 1000);
    const again = setInterval(() => {
      if (listening) void refresh();
    }, OSC_PEOPLE_EVERY_MS);
    return () => {
      clearInterval(tick);
      clearInterval(again);
    };
  });
</script>

<h2>Control surfaces</h2>
{#if readOnly}
  <p class="meta" data-testid="surfaces-admins">A site admin sets up control surfaces (a Mackie Control fader surface, OSC tablets).</p>
{:else if problem}
  <p class="meta">The control surfaces couldn't be read: {problem}</p>
{:else if !s}
  <p class="meta">Reading…</p>
{:else}
  <p class="warnbox" data-testid="surfaces-warning">
    <TriangleAlert size={16} aria-hidden="true" />
    <span>Both are <b>full control of the desk</b> from the local network, with no sign-in. OSC has no password: the desk listens only to the tablets' addresses listed below. Keep them off on a network guests use.</span>
  </p>
  {#if !s.running}<p class="meta">The desk isn't running: these start with it.</p>{/if}
  <div class="cols">
    <div class="card" data-testid="surfaces-mackie">
      <h3>Mackie Control (MIDI) <button type="button" class="icon" aria-label="Look again" onclick={() => void load()}><RefreshCw size={13} /></button></h3>
      <p class="meta">A fader surface in Mackie Control mode (such as an X-Touch or a Platform M+), plugged into this server: eight channel faders, the master, mute, solo, select, pan, banks and scribble strips. Motor faders follow the desk.</p>
      <Switch label="Use a Mackie Control surface" showLabel bind:checked={mackieOn} disabled={busy} />
      {#if mackieOn}
        <label class="field">MIDI port (its name, or part of it)
          <input list="midi-ports" bind:value={mackiePort} maxlength="100" placeholder="X-Touch" />
        </label>
        <datalist id="midi-ports">{#each s.midiInputs as p (p)}<option value={p}></option>{/each}</datalist>
      {/if}
      {#if s.midiProblem}
        <p class="meta">The MIDI ports couldn't be read: {s.midiProblem}</p>
      {:else if s.midiInputs.length === 0}
        <p class="meta">No MIDI ports on this server now.</p>
      {:else}
        <p class="meta">MIDI ports here: {s.midiInputs.join(", ")}</p>
      {/if}
      {#if s.mackie.port}
        <p class="state" class:ok={s.mackie.connected} data-testid="mackie-state">
          {s.mackie.connected ? `Connected: “${s.mackie.port}”` : `Not connected to “${s.mackie.port}”${s.mackie.problem ? `: ${s.mackie.problem}` : ""}`}
        </p>
      {/if}
    </div>
    <div class="card" data-testid="surfaces-osc">
      <h3>OSC (tablets, show controllers)</h3>
      <p class="meta">TouchOSC, Open Stage Control, show controllers and scripts send OSC to this server over UDP: <code>/ch/3/fader -6</code>, <code>/ch/3/mute 1</code>, <code>/snapshot/recall "Sunday"</code>…</p>
      <Switch label="Take OSC" showLabel bind:checked={oscOn} disabled={busy} />
      {#if oscOn}
        <label class="field">UDP port <input type="number" min="1024" max="65535" bind:value={oscPort} /></label>
        {#if portProblem}<span class="err">{portProblem}</span>{/if}
        <label class="field">Listen only to these addresses (at least one)
          <textarea rows="2" bind:value={allowText} placeholder="192.168.1.40, 192.168.1.41"></textarea>
        </label>
        {#if allow.problem}<span class="err">{allow.problem}</span>{/if}
      {/if}
      {#if s.osc.on}
        <p class="state" class:ok={!!s.osc.listening} data-testid="osc-state">
          {s.osc.listening ? `Listening on UDP ${s.osc.listening} to ${s.osc.allow.length} ${s.osc.allow.length === 1 ? "address" : "addresses"}` : `Not listening${s.osc.problem ? `: ${s.osc.problem}` : ""}`}
        </p>
      {/if}
      {#if listening}
        <div class="people" data-testid="osc-connected">
          <h4>Connected now</h4>
          {#if s.osc.clients.length === 0}
            <p class="meta" data-testid="osc-connected-empty">Nothing has sent OSC to the desk in the last few minutes.</p>
          {:else}
            <ul>
              {#each s.osc.clients as c (`${c.address}:${c.port}`)}
                <li data-testid="osc-client">
                  <div class="row">
                    <span class="who">{senderText(c.address, c.port)}</span>
                    <span class="ago">{agoText(agoNow(c.agoS, readAt, now))}</span>
                  </div>
                  <div class="row sub">
                    <span class="what">{#if c.last}Last sent <code>{c.last}</code>{" · "}{/if}{messagesText(c.messages)}</span>
                    {#each oscMarks(c) as m (m.label)}<span class="tag" class:warn={m.warn} title={m.hint}>{m.label}</span>{/each}
                  </div>
                </li>
              {/each}
            </ul>
          {/if}
        </div>
        <div class="people" data-testid="osc-refused">
          <h4>Refused</h4>
          {#if s.osc.refused.length === 0}
            <p class="meta" data-testid="osc-refused-empty">No other address has tried to send OSC.</p>
          {:else}
            <ul>
              {#each s.osc.refused as r (r.address)}
                <li data-testid="osc-refused-sender">
                  <div class="row">
                    <span class="who">{r.address}</span>
                    <span class="ago">{agoText(agoNow(r.agoS, readAt, now))}</span>
                  </div>
                  <p class="reason">Not on the list above, so the desk ignored its {messagesText(r.messages)}.</p>
                  <Button size="sm" disabled={busy || dirty || s.osc.allow.length >= MAX_OSC_ALLOW} title={dirty ? "Save or discard your changes first" : undefined} onclick={() => void allowAddress(r.address)}>Allow this address</Button>
                </li>
              {/each}
            </ul>
          {/if}
        </div>
      {/if}
    </div>
  </div>
  <div class="addrow end">
    {#if dirty}<Button size="sm" disabled={busy} onclick={() => s && take(s)}>Discard</Button>{/if}
    <Button size="sm" variant="primary" disabled={busy || !dirty || !!portProblem || (oscOn && !!allow.problem) || (mackieOn && !mackiePort.trim())} onclick={() => void save()} data-testid="surfaces-save">Save</Button>
  </div>
{/if}

<style>
  /* Config's own (scoped there). */
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
  }
  h3 {
    margin: 0 0 8px;
    font-size: 13px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    display: flex;
    align-items: center;
    gap: 6px;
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
  }
  .meta {
    color: var(--text-meta);
    font-size: 12px;
    margin: 4px 0;
  }
  .icon {
    background: none;
    border: 0;
    color: var(--text-label);
    cursor: pointer;
    padding: 4px;
    display: inline-flex;
  }
  .addrow {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 12px;
  }
  .addrow.end {
    justify-content: flex-end;
  }
  .err {
    color: var(--danger-text);
    font-size: 12px;
  }
  .warnbox {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 8px 10px;
    margin: 0 0 14px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    margin: 8px 0 4px;
    font-size: 12px;
    color: var(--text-label);
  }
  .state {
    margin: 8px 0 0;
    font-weight: 600;
    color: var(--text-meta);
  }
  .state.ok {
    color: var(--ok-text, var(--text));
  }
  code {
    font-family: var(--mono);
    font-size: 11.5px;
  }
  .people {
    margin-top: 14px;
  }
  h4 {
    margin: 0 0 6px;
    font-size: 12px;
    color: var(--text-label);
    font-weight: 600;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  li {
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    padding: 7px 9px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: flex-start;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    flex-wrap: wrap;
  }
  .who {
    font-family: var(--mono);
    font-size: 12.5px;
    font-weight: 600;
  }
  .ago {
    margin-left: auto;
    color: var(--text-meta);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .sub {
    font-size: 12px;
    color: var(--text-meta);
  }
  .what {
    margin-right: auto;
  }
  .tag {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 8px;
    background: var(--surface-overlay);
    color: var(--text-2, var(--text));
  }
  .tag.warn {
    background: color-mix(in srgb, var(--warn) 22%, transparent);
    color: var(--text);
  }
  .reason {
    margin: 0;
    font-size: 12px;
    color: var(--text-meta);
  }
</style>
