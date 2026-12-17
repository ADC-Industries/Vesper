<script lang="ts">
  // Routing (the owner's design, CantorRouting). Inputs: the desk's channels (rows) against the
  // inputs they can play (columns, grouped by where the sound comes from: each IDN device, Local,
  // Phones talk); a click gives the channel that input; the IEM column marks the channels in the
  // in-ear flow. Mixes ▸ outputs: the desk's buses (rows) against the named output endpoints
  // (columns, many to many), each with who listens, its delay (0–500 ms) and its level; the IEM
  // flow panel beside. Admins change it; operators see it.
  import { onMount } from "svelte";
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import Headphones from "lucide-svelte/icons/headphones";
  import Check from "lucide-svelte/icons/check";
  import type { CantorCommand } from "$protocol";
  import Tabs from "@vesper/ui/Tabs.svelte";
  import Button from "@vesper/ui/Button.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import { session } from "../session.svelte";
  import { toasts } from "../toasts.svelte";
  import { meterBar, meters, socketUrl, withSession } from "../console/meters";
  import {
    DESK_OUTPUT,
    MAX_DELAY_MS,
    addEndpointCmds,
    colWidth,
    carryCmds,
    dbText,
    delayCmds,
    endpointLoudness,
    endpointMeterKey,
    endpointNameProblem,
    iemCmd,
    inputLabel,
    listenerKind,
    readIem,
    readInputs,
    readMixes,
    sourceCmd,
    type EndpointView,
  } from "./routing";

  let { readOnly = false }: { readOnly?: boolean } = $props();

  type Tab = "in" | "out";
  let tab = $state<Tab>("in");
  let inputs = $derived(readInputs(session.desk));
  let busSources = $derived(session.busSources);
  let mixes = $derived(readMixes(session.desk, busSources));
  /** Who else hears an output's outputs, as shown: the desk's own output only while it matters
   *  (somebody listens to it and this output is delayed, so they hear the delay too). */
  function shownShared(e: EndpointView): string[] {
    const desk = mixes.deskListeners.length > 0 && e.delay > 0;
    return e.sharedWith.filter((n) => n !== DESK_OUTPUT || desk);
  }
  let iem = $derived(readIem(session.desk));
  let busy = $state(false);

  /** Runs commands (`anyone`: also for operators, e.g. Identify; else admins only). */
  async function run(cmds: CantorCommand[], what: string, anyone = false) {
    if ((readOnly && !anyone) || !cmds.length) return;
    busy = true;
    try {
      await session.command(cmds);
    } catch (e) {
      toasts.error(what, e);
    } finally {
      busy = false;
    }
  }

  function carry(e: EndpointView, bus: string, on: boolean) {
    const r = carryCmds(mixes, busSources, e, bus, on);
    if (!r) return;
    if ("error" in r) toasts.push("warning", r.error);
    else void run(r.cmds, `${e.name} didn't change`);
  }

  // Adding and renaming endpoints.
  let adding = $state(false);
  let newName = $state("");
  let newBus = $state("main");
  let addProblem = $derived(endpointNameProblem(newName, mixes.endpoints.map((e) => e.name)));
  async function add() {
    if (addProblem) return;
    await run(addEndpointCmds(mixes, busSources, newName, newBus), "The output wasn't added");
    adding = false;
    newName = "";
  }
  let renaming = $state<string | null>(null);
  let renameTo = $state("");
  function rename(e: EndpointView) {
    const problem = endpointNameProblem(
      renameTo,
      mixes.endpoints.filter((x) => x.id !== e.id).map((x) => x.name),
    );
    if (problem) return toasts.push("warning", problem);
    renaming = null;
    if (renameTo.trim() !== e.name) void run([{ cmd: "endpoint", body: { id: e.id, name: renameTo.trim() } }], "The output wasn't renamed");
  }
  let removing = $state<string | null>(null);

  // Identify: the listeners of an endpoint (or one of them) show where they are.
  function identify(e: EndpointView, receiver?: string) {
    void run([{ cmd: "identify_receiver", body: receiver ? { output: e.id, receiver } : { output: e.id } }], "Identify didn't reach it", true);
    toasts.push("info", receiver ? `${receiver} shows where it is for 10 s` : `${e.name}'s listeners show where they are for 10 s`);
  }

  // Levels: the endpoints' meters (their first output's bus) and the loudness of the metered
  // buses they carry (main, the stream bus, any bus with Loudness on).
  let tick = $state(0);
  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    meters.start(() => withSession(socketUrl(conn.rest.url("/cantor/meters", {}, true)), conn.rest.sessionHeader()["X-Vesper-Session"]));
    const t = setInterval(() => tick++, 300);
    return () => {
      clearInterval(t);
      meters.stop();
    };
  });
  function level(key: string | null): number {
    void tick;
    return key ? meters.level(key) : -Infinity;
  }
  /** A loudness reading as the desk gave it (no meter fall-back). */
  function reading(key: string): number {
    void tick;
    return meters.reading(key);
  }

  const familyStart = (i: number) => i === 0 || mixes.buses[i - 1]?.family !== mixes.buses[i]?.family;
</script>

<section class="page" data-testid="page-routing" aria-label="Routing">
  <div class="bar">
    <Tabs
      idPrefix="routing"
      label="Routing"
      bind:value={tab}
      tabs={[
        { value: "in", label: "Inputs → channels" },
        { value: "out", label: "Mixes → outputs" },
      ]}
    />
    <span class="help">
      {#if tab === "in"}
        Click a cell to give a channel that input. Sources come from IDN on this site; Local is this server's own sound.
      {:else}
        Click a cell to send a mix to an output; one mix may go to many outputs, one output may carry many mixes.
      {/if}
    </span>
    {#if readOnly}<span class="ro" data-testid="routing-readonly">A site admin changes these; operators see them.</span>{/if}
  </div>

  {#if tab === "in"}
    <div class="scroll" role="tabpanel" id="routing-panel-in" aria-labelledby="routing-tab-in">
      <table class="grid" data-testid="routing-inputs">
        <thead>
          <tr>
            <th class="corner" rowspan="2">Channel</th>
            <th class="iemh" rowspan="2" title="In the in-ear (IEM) flow">IEM</th>
            {#each inputs.groups as g (g.id)}
              <th class="group {g.kind}" colspan={g.inputs.length} title={g.name}>{g.name}</th>
            {/each}
          </tr>
          <tr>
            {#each inputs.groups as g (g.id)}
              {#each g.inputs as c, i (c.input)}
                <th class="col" class:first={i === 0} style:min-width={`${colWidth(g.inputs.length)}px`} title={`${c.label} (desk input ${c.input})${c.talkers?.length ? ` · talking: ${c.talkers.join(", ")}` : ""}`}>
                  <span>{c.short}</span>
                </th>
              {/each}
            {/each}
          </tr>
        </thead>
        <tbody>
          {#each inputs.rows as r (r.n)}
            <tr class:parked={r.parked}>
              <th class="rowh" scope="row" title={inputLabel(inputs, r.input)}>
                <span class="sw" style:background={r.color || "var(--line-strong)"}></span>
                <span class="num">{r.n}</span>
                <span class="nm">{r.name}</span>
                {#if r.pairSecond}<span class="tag" title="The second of a stereo pair">pair</span>{/if}
              </th>
              <td class="iemc">
                <button
                  type="button"
                  class="iem"
                  class:on={r.iem}
                  aria-pressed={r.iem}
                  aria-label={`${r.name}: in the in-ear flow`}
                  disabled={readOnly || busy}
                  onclick={() => void run([iemCmd(r.n, !r.iem)], `${r.name} didn't change`)}>IEM</button
                >
              </td>
              {#each inputs.groups as g (g.id)}
                {#each g.inputs as c, i (c.input)}
                  <td class:first={i === 0}>
                    <button
                      type="button"
                      class="cell"
                      class:on={r.input === c.input}
                      aria-pressed={r.input === c.input}
                      aria-label={`${r.name} plays ${c.label}`}
                      disabled={readOnly || busy}
                      onclick={() => r.input !== c.input && void run([sourceCmd(r.n, c.input)], `${r.name} didn't change`)}
                    >
                      {#if r.input === c.input}<span class="dot"></span>{/if}
                    </button>
                  </td>
                {/each}
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <footer class="foot">
      {inputs.rows.filter((r) => !r.parked).length} channels on the desk · {inputs.groups
        .filter((g) => g.kind === "device")
        .map((g) => g.name)
        .join(" · ") || "no IDN sources routed yet (Config ▸ Inputs & outputs adds them)"} · {iem.channels.length} channels in the in-ear flow
    </footer>
  {:else}
    <div class="mixes" role="tabpanel" id="routing-panel-out" aria-labelledby="routing-tab-out">
      <div class="scroll">
        <table class="grid out" data-testid="routing-mixes">
          <thead>
            <tr>
              <th class="corner mixcorner">
                <!-- Adding an output lives in the corner: it stays in view however far the endpoints scroll. -->
                <div class="addcol" data-testid="add-endpoint-cell">
                  {#if adding}
                    <form
                      class="addform"
                      onsubmit={(ev) => {
                        ev.preventDefault();
                        void add();
                      }}
                    >
                      <!-- svelte-ignore a11y_autofocus -->
                      <input class="field" bind:value={newName} placeholder="Name (e.g. Lobby)" aria-label="New output's name" autofocus maxlength="40" />
                      <Select label="Carries" bind:value={newBus} options={mixes.buses.map((b) => ({ value: b.id, label: b.name }))} />
                      {#if newName && addProblem}<span class="err">{addProblem}</span>{/if}
                      <div class="eprow">
                        <Button size="sm" onclick={() => (adding = false)}>Cancel</Button>
                        <Button size="sm" variant="primary" type="submit" disabled={!!addProblem || busy}>Add</Button>
                      </div>
                    </form>
                  {:else}
                    <Button size="sm" icon={Plus} disabled={readOnly} onclick={() => (adding = true)} data-testid="add-endpoint">Add output</Button>
                  {/if}
                </div>
                <span class="mixlabel">Mix</span>
              </th>
              {#each mixes.endpoints as e (e.id)}
                <th class="ep" data-testid={`endpoint-${e.name}`}>
                  {#if renaming === e.id}
                    <form
                      onsubmit={(ev) => {
                        ev.preventDefault();
                        rename(e);
                      }}
                    >
                      <!-- svelte-ignore a11y_autofocus -->
                      <input class="field" bind:value={renameTo} aria-label="Output name" autofocus maxlength="40" onblur={() => rename(e)} />
                    </form>
                  {:else}
                    <button type="button" class="epname" disabled={readOnly} title={e.source || e.name} onclick={() => ((renaming = e.id), (renameTo = e.name))}>{e.name}</button>
                  {/if}
                  <div class="listeners">
                    {#each e.listeners as l (l.name)}
                      <button type="button" class="lst" title={`${listenerKind(l.kind)}${l.transport ? ` · ${l.transport}` : ""} — click: show where it is`} onclick={() => identify(e, l.name)}>
                        <span class="k">{listenerKind(l.kind)}</span>{l.name}
                      </button>
                    {:else}
                      <span class="none">Nobody listening</span>
                    {/each}
                  </div>
                  <label class="delay" title={e.sharesDesk ? "Delays every output of this endpoint, and the desk's own output with them: it holds the only outputs carrying its bus" : "Delays every output of this endpoint (delay speakers, a late picture)"}>
                    <span>Delay</span>
                    <input
                      type="number"
                      min="0"
                      max={MAX_DELAY_MS}
                      step="1"
                      value={Math.round(e.delay)}
                      disabled={readOnly || busy || !e.outputs.length}
                      aria-label={`${e.name} delay, ms`}
                      data-testid={`delay-${e.name}`}
                      onchange={(ev) => void run(delayCmds(e, Number((ev.currentTarget as HTMLInputElement).value)), `${e.name}'s delay didn't change`)}
                    />
                    <span>ms{e.mixedDelay ? " (mixed)" : ""}</span>
                  </label>
                  {#if shownShared(e).length}<div class="shared">Outputs shared with {shownShared(e).join(", ")}</div>{/if}
                  <div class="lvl" title="Level (peak); loudness where it carries the main mix, the stream bus or a bus with Loudness on (its editor)">
                    <span class="mbar"><span class="mfill" use:meterBar={endpointMeterKey(mixes, e) ?? "none"}></span></span>
                    <span class="db">{dbText(level(endpointMeterKey(mixes, e)))} dB</span>
                    {#each endpointLoudness(e, mixes.buses) as l (l.key)}<span class="lufs" title={l.title} data-testid={`lufs-${e.name}-${l.key}`}>{dbText(reading(l.key))} {l.label}</span>{/each}
                  </div>
                  <div class="eprow">
                    <button type="button" class="mini" disabled={!e.listeners.length} onclick={() => identify(e)}>Identify</button>
                    {#if removing === e.id}
                      <button type="button" class="mini danger" onclick={() => ((removing = null), void run([{ cmd: "endpoint_remove", body: { id: e.id } }], "The output wasn't removed"))}>Remove {e.name}?</button>
                    {:else}
                      <button type="button" class="mini" aria-label={`Remove ${e.name}`} disabled={readOnly} onclick={() => (removing = e.id)}><Trash size={12} /></button>
                    {/if}
                  </div>
                </th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each mixes.buses as b, i (b.id)}
              <tr class:famstart={familyStart(i)}>
                <th class="rowh" scope="row">
                  <span class="fam">{b.family}</span>
                  <span class="nm">{b.name}</span>
                </th>
                {#each mixes.endpoints as e (e.id)}
                  {@const on = e.buses.includes(b.id)}
                  <td>
                    <button
                      type="button"
                      class="cell"
                      class:on
                      aria-pressed={on}
                      aria-label={`${b.name} to ${e.name}`}
                      disabled={readOnly || busy}
                      onclick={() => carry(e, b.id, !on)}
                    >
                      {#if on}<Check size={14} />{/if}
                    </button>
                  </td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
        {#if !mixes.endpoints.length}
          <p class="empty">No named outputs yet. Add one for each place the sound goes: the PA, a lobby, a hearing loop, the stream.</p>
        {/if}
      </div>
      <aside class="iempanel" data-testid="iem-panel">
        <h3><Headphones size={16} /> In-ear flow</h3>
        <p>Not a bus and not a mix. Every channel marked IEM is taken after its processing, before its fader, and they leave the desk together as one network flow, so traffic doesn't grow with more listeners.</p>
        <p>Phones on Wi-Fi get a compressed copy (about 20–40 ms later); wired listeners get it as it is.</p>
        <dl>
          <dt>Channels</dt>
          <dd>{iem.channels.length ? iem.channels.join(", ") : "None marked yet (Inputs tab, IEM)"}</dd>
          <dt>Phones listening</dt>
          <dd>{iem.phones}</dd>
          <dt>Musicians' mixes</dt>
          <dd>{iem.mixes}</dd>
        </dl>
        <p class="meta">The desk's own output (every bus, as patched) is heard by {mixes.deskListeners.length ? mixes.deskListeners.map((l) => l.name).join(", ") : "nobody right now"}.</p>
      </aside>
    </div>
  {/if}
</section>

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 14px;
    border-bottom: 1px solid var(--line);
    background: var(--surface-panel);
  }
  .help {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .ro {
    margin-left: auto;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: auto;
  }
  .grid {
    border-collapse: separate;
    border-spacing: 0;
    font-size: 12px;
  }
  thead th {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--surface-panel);
  }
  thead tr:nth-child(2) th {
    top: 26px;
  }
  .corner {
    left: 0;
    z-index: 3 !important;
    text-align: left;
    padding: 6px 10px;
    min-width: 200px;
    color: var(--text-label);
    border-bottom: 1px solid var(--line);
  }
  .iemh {
    left: 200px;
    z-index: 3 !important;
    width: 40px;
    color: var(--text-label);
    border-bottom: 1px solid var(--line);
  }
  .group {
    height: 26px;
    padding: 0 6px;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 60px;
    border-left: 2px solid var(--line-strong);
    color: var(--text);
    font-weight: 600;
  }
  .group.device {
    background: #1e2533;
  }
  .group.local {
    background: #251f36;
  }
  .group.phones {
    background: #2e2617;
  }
  .group.unrouted {
    color: var(--text-meta);
  }
  .col {
    height: 74px;
    width: 30px;
    min-width: 30px;
    vertical-align: bottom;
    padding: 4px 0;
    border-left: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    color: var(--text-2);
    font-weight: 500;
  }
  .col span {
    writing-mode: vertical-rl;
    transform: rotate(180deg);
    white-space: nowrap;
    display: inline-block;
    max-height: 66px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .first {
    border-left: 2px solid var(--line-strong) !important;
  }
  .rowh {
    position: sticky;
    left: 0;
    z-index: 1;
    background: var(--surface-app);
    text-align: left;
    padding: 0 10px;
    height: 30px;
    min-width: 200px;
    max-width: 200px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    border-bottom: 1px solid var(--line);
    font-weight: 500;
    display: table-cell;
  }
  .sw {
    display: inline-block;
    width: 4px;
    height: 16px;
    border-radius: 2px;
    vertical-align: middle;
    margin-right: 6px;
  }
  .num {
    color: var(--text-meta);
    width: 22px;
    display: inline-block;
  }
  .tag {
    margin-left: 6px;
    font-size: 10px;
    color: var(--text-meta);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-xs);
    padding: 0 3px;
  }
  .parked .rowh .nm {
    color: var(--text-meta);
  }
  td {
    padding: 0;
    border-left: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  .iemc {
    position: sticky;
    left: 200px;
    z-index: 1;
    background: var(--surface-app);
    text-align: center;
    width: 40px;
  }
  .iem {
    font-size: 9px;
    font-weight: 700;
    padding: 2px 4px;
    border-radius: var(--r-xs);
    border: 1px solid var(--line-strong);
    background: transparent;
    color: var(--text-meta);
    cursor: pointer;
  }
  .iem.on {
    background: #1f4d4a;
    border-color: #2e8a86;
    color: #bff0ec;
  }
  .cell {
    width: 100%;
    min-width: 30px;
    height: 30px;
    border: 0;
    background: transparent;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-strong);
    padding: 0;
  }
  .cell:hover:not(:disabled) {
    background: var(--accent-sel-2);
  }
  .cell:disabled {
    cursor: default;
  }
  .cell.on {
    background: var(--accent-sel);
  }
  .dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-ring);
  }
  .foot {
    flex: none;
    padding: 6px 14px;
    border-top: 1px solid var(--line);
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .mixes {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .out .corner {
    min-width: 170px;
  }
  .out .rowh {
    min-width: 170px;
    max-width: 170px;
  }
  .ep {
    vertical-align: top;
    text-align: left;
    min-width: 168px;
    max-width: 168px;
    padding: 8px;
    border-left: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    font-weight: 400;
  }
  .epname {
    font-weight: 700;
    font-size: 13px;
    color: var(--text);
    background: none;
    border: 0;
    padding: 0;
    cursor: text;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .field {
    width: 100%;
    box-sizing: border-box;
    font-size: 12px;
  }
  .listeners {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 6px 0;
    min-height: 34px;
  }
  .lst {
    text-align: left;
    background: none;
    border: 0;
    padding: 0;
    color: var(--text-2);
    font-size: 11.5px;
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .lst .k {
    color: var(--text-meta);
    font-size: 10px;
    margin-right: 4px;
    text-transform: uppercase;
  }
  .none {
    color: var(--text-meta);
    font-size: 11.5px;
  }
  .delay {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    color: var(--text-label);
  }
  .delay input {
    width: 58px;
    font-size: 12px;
  }
  .shared {
    margin-top: 4px;
    font-size: 10.5px;
    color: var(--live);
  }
  .lvl {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 6px;
    font-size: 11px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .mbar {
    position: relative;
    width: 8px;
    height: 22px;
    background: var(--surface-well);
    border-radius: 2px;
    overflow: hidden;
  }
  .mfill {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    background: linear-gradient(to top, var(--ok) 70%, var(--live) 88%, var(--danger));
  }
  .lufs {
    color: var(--info-text);
  }
  .eprow {
    display: flex;
    gap: 6px;
    margin-top: 6px;
    align-items: center;
  }
  .mini {
    font-size: 11px;
    padding: 3px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
  }
  .mini:disabled {
    color: var(--text-disabled);
    cursor: default;
  }
  .mini.danger {
    background: var(--danger-bg);
    border-color: var(--danger);
  }
  .mixcorner {
    vertical-align: top;
    padding: 8px 10px;
  }
  .addcol {
    margin-bottom: 10px;
  }
  .mixlabel {
    display: block;
  }
  .addform {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .err {
    color: var(--danger-text);
    font-size: 11px;
  }
  .famstart .rowh,
  .famstart td {
    border-top: 2px solid var(--line-strong);
  }
  .fam {
    color: var(--text-meta);
    font-size: 10px;
    text-transform: uppercase;
    width: 52px;
    display: inline-block;
  }
  .empty {
    color: var(--text-meta);
    padding: 12px 14px;
    margin: 0;
  }
  .iempanel {
    flex: none;
    width: 300px;
    border-left: 1px solid var(--line);
    background: var(--surface-panel);
    padding: 14px;
    overflow: auto;
    font-size: 12.5px;
    color: var(--text-2);
  }
  .iempanel h3 {
    margin: 0 0 8px;
    font-size: 14px;
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .iempanel p {
    margin: 0 0 8px;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 10px;
    margin: 8px 0;
  }
  dt {
    color: var(--text-label);
  }
  dd {
    margin: 0;
  }
  .meta {
    color: var(--text-meta);
  }
</style>
