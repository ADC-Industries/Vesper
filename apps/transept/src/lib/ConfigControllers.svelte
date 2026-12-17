<script lang="ts">
  // Config ▸ Controllers (desktop app), Oriel's Settings ▸ Controllers for the switcher: the
  // Stream Decks and MIDI inputs plugged into this computer, and what their keys and pads do. A
  // deck's keys are drawn as they look on the deck (tally included); click one, or press Learn
  // and then the key on the deck, to give it an action. MIDI messages are learned the same way.
  // Mappings stay on this computer (Export… / Import… carry them to another). In a browser: a
  // note that this needs the app.
  import { onMount } from "svelte";
  import { session } from "./session.svelte";
  import { canOperate } from "./switcher";
  import { Button, Segmented, Slider, StatusDot } from "@vesper/ui";
  import ControllerAction from "./ControllerAction.svelte";
  import { controllers } from "./controllers.svelte";
  import { addPage, deckMapping, FLASH_COLORS, flashShown, MAX_PAGES, midiLabel, removePage, setKey, type DeckInfo, type FlashColor } from "@vesper/client/controllers";
  import { actionLabel, flashHint, keyFaces, type Binding, type MidiBinding } from "./controllerActions";

  // While the page is open every MIDI input is listened to (learning from any of them).
  onMount(() => {
    controllers.pageOpen = true;
    return () => (controllers.pageOpen = false);
  });

  let snap = $derived(controllers.snapshot);
  let cfg = $derived(controllers.config);
  let world = $derived(controllers.world());
  let sel = $derived(controllers.selected);
  let canRun = $derived(canOperate(session.role));
  let flashRing = $derived(FLASH_COLORS.find((f) => f.value === (cfg.flash ?? "green"))?.ring ?? null);
  let fileInput = $state<HTMLInputElement | null>(null);
  let note = $state<string | null>(null);
  let error = $state<string | null>(null);

  function faces(deck: DeckInfo) {
    const m = deckMapping(cfg, deck);
    const p = controllers.pageOf(deck);
    return keyFaces(deck, m.pages[p] ?? {}, p, m.pages.length, world, controllers.keysOf(deck.id, controllers.flashing), cfg.flash, controllers.keysOf(deck.id, controllers.holding));
  }
  function setFlash(v: FlashColor) {
    const next = { ...cfg };
    if (v === "green") delete next.flash;
    else next.flash = v;
    controllers.setConfig(next);
  }
  function selectKey(deck: DeckInfo, key: number) {
    controllers.selected = { kind: "key", deck: deck.id, page: controllers.pageOf(deck), key };
  }
  function setBinding(deck: DeckInfo, page: number, key: number, b: Binding | null) {
    controllers.setConfig(setKey(cfg, deck, page, key, b));
  }
  function setMidi(index: number, b: Binding | null) {
    const midi = [...cfg.midi];
    if (b) midi[index] = { ...midi[index]!, binding: b };
    else {
      midi.splice(index, 1);
      controllers.selected = null;
    }
    controllers.setConfig({ ...cfg, midi });
  }
  function setMidiPort(index: number, port: string | null) {
    const midi = [...cfg.midi];
    midi[index] = { ...midi[index]!, port };
    controllers.setConfig({ ...cfg, midi });
  }
  function pages(deck: DeckInfo) {
    return deckMapping(cfg, deck).pages.length;
  }
  function brightness(deck: DeckInfo, v: number) {
    const m = deckMapping(cfg, deck);
    controllers.setConfig({ ...cfg, decks: { ...cfg.decks, [deck.id]: { ...m, model: deck.model, brightness: v } } });
  }
  function keyLabel(deck: DeckInfo, key: number) {
    const b = deckMapping(cfg, deck).pages[controllers.pageOf(deck)]?.[String(key)];
    return `Key ${key + 1}${b ? `: ${b.label || actionLabel(b.action, world)}` : ""}`;
  }
  function midiPortLabel(b: MidiBinding) {
    return b.port ?? "Any input";
  }
  async function exportFile() {
    error = null;
    try {
      const p = await controllers.exportFile();
      note = p ? `Saved to ${p}` : null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
  async function importFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const f = input.files?.[0];
    input.value = "";
    if (!f) return;
    error = controllers.importText(await f.text());
    note = error ? null : `Imported ${f.name}`;
  }
</script>

{#if !controllers.available}
  <section class="card" data-testid="controllers-web">
    <h2>Stream Deck and MIDI</h2>
    <p class="meta">Stream Decks and MIDI controllers plug into the computer that runs Transept: they need the Vesper Transept desktop app (Windows or Linux), not a browser.</p>
  </section>
{:else}
  <section class="card" data-testid="controllers-connected">
    <div class="head">
      <h2>Connected</h2>
      <Button size="sm" variant={controllers.learning ? "primary" : "secondary"} onclick={() => (controllers.learning = !controllers.learning)} data-testid="controllers-learn">
        {controllers.learning ? "Press a key or pad…" : "Learn"}
      </Button>
    </div>
    {#if !snap.decks.length && !snap.midi.length}
      <span class="meta">No Stream Deck or MIDI controller found. Plug one in: it shows here within a few seconds.</span>
    {/if}
    {#each snap.decks as d (d.id)}
      <div class="dev"><StatusDot status="ok" /><span class="name">{d.model}</span><span class="meta">{d.cols * d.rows + d.buttons} keys · serial {d.serial}</span></div>
    {/each}
    {#each snap.midi as m (m.name)}
      <div class="dev"><StatusDot status={m.listening ? "ok" : "off"} /><span class="name">{m.name}</span><span class="meta">MIDI input{m.feedback ? " · pad lights" : ""}{m.listening ? "" : " · not open"}</span></div>
    {/each}
    {#if snap.deckProblem}
      <span class="err" role="alert">{snap.deckProblem}</span>
      <span class="meta">On Linux, Transept's .deb lets the signed-in user open Stream Decks (a udev rule); with the AppImage, add the rule by hand (docs/PACKAGING.md), then unplug and plug the deck in again.</span>
    {/if}
    {#if snap.midiProblem}<span class="err" role="alert">{snap.midiProblem}</span>{/if}
    {#if flashShown(snap)}
      <div class="row flash" data-testid="controllers-flash">
        <span class="lab">Press flash</span>
        <Segmented size="sm" label="Press flash" options={FLASH_COLORS.map((f) => ({ value: f.value, label: f.label }))} value={cfg.flash ?? "green"} onchange={setFlash} />
        {#if flashRing}<span class="swatch" style:--ring={flashRing} aria-hidden="true"></span>{/if}
      </div>
      <span class="meta" data-testid="controllers-flash-hint">{flashHint(snap)}</span>
    {/if}
    <span class="meta">Learn: the next key pressed on a Stream Deck, or the next pad, key or knob moved on a MIDI controller, is selected here instead of doing its action.</span>
    {#if snap.midi.length}<span class="meta">Outside this page Transept opens only the MIDI inputs it has mappings for, so other programs can use the rest.</span>{/if}
    {#if !canRun}<span class="meta" data-testid="controllers-viewer">Keys and pads switch only for operators and admins: this window can't switch.</span>{/if}
  </section>

  {#each snap.decks as d (d.id)}
    {@const page = controllers.pageOf(d)}
    {@const n = pages(d)}
    {@const fs = faces(d)}
    <section class="card" data-testid="controllers-deck">
      <div class="head">
        <h2>{d.model}</h2>
        {#if n > 1}
          <Segmented size="sm" label="Page" options={Array.from({ length: n }, (_, i) => ({ value: i, label: String(i + 1) }))} value={page} onchange={(v) => controllers.setPage(d, v)} />
        {/if}
        <span class="spacer"></span>
        <Button size="sm" disabled={n >= MAX_PAGES} onclick={() => controllers.setConfig(addPage(cfg, d))}>Add page</Button>
        {#if n > 1}
          <Button
            size="sm"
            onclick={() => {
              controllers.setConfig(removePage(cfg, d, page));
              controllers.setPage(d, Math.max(0, page - 1));
              controllers.selected = null;
            }}>Remove page {page + 1}</Button
          >
        {/if}
      </div>
      <div class="deck" style:--cols={d.cols} data-testid="controllers-keys">
        {#each fs as f (f.key)}
          <button
            type="button"
            class="key {f.highlight}"
            style:--ring={f.ring}
            class:sel={sel?.kind === "key" && sel.deck === d.id && sel.key === f.key && sel.page === page}
            class:held={controllers.held.has(`${d.id}:${f.key}`)}
            class:empty={!f.label && !f.color}
            style:background={f.color ?? undefined}
            aria-label={keyLabel(d, f.key)}
            title={keyLabel(d, f.key)}
            onclick={() => selectKey(d, f.key)}
          >
            <span class="kl">{f.label}</span>
            {#if f.detail}<span class="kd">{f.detail}</span>{/if}
          </button>
        {/each}
        {#each Array.from({ length: d.buttons }, (_, i) => d.cols * d.rows + i) as k (k)}
          {@const b = deckMapping(cfg, d).pages[page]?.[String(k)]}
          <button
            type="button"
            class="key touch"
            class:sel={sel?.kind === "key" && sel.deck === d.id && sel.key === k && sel.page === page}
            aria-label={keyLabel(d, k)}
            title={keyLabel(d, k)}
            onclick={() => selectKey(d, k)}><span class="kl">{b ? b.label || actionLabel(b.action, world) : ""}</span></button
          >
        {/each}
      </div>
      {#if sel?.kind === "key" && sel.deck === d.id}
        {@const b = deckMapping(cfg, d).pages[sel.page]?.[String(sel.key)] ?? null}
        {@const s = sel}
        <h3>Key {sel.key + 1}{n > 1 ? ` · page ${sel.page + 1}` : ""}</h3>
        <ControllerAction binding={b} {world} deck pageCount={n} onchange={(nb) => setBinding(d, s.page, s.key, nb)} />
      {:else}
        <span class="meta">Click a key (or press Learn, then the key on the deck) to choose what it does.</span>
      {/if}
      {#if d.keyPx > 0}
        <div class="row bright">
          <span class="lab">Brightness</span>
          <Slider label="Brightness" min={10} max={100} step={5} width={180} value={deckMapping(cfg, d).brightness ?? 70} format={(v) => `${v} %`} onchange={(v) => brightness(d, v)} />
        </div>
      {/if}
    </section>
  {/each}

  <section class="card" data-testid="controllers-midi">
    <div class="head"><h2>MIDI</h2></div>
    {#if !cfg.midi.length}
      <span class="meta">Nothing learned yet. Press Learn, then a pad, key or knob on a MIDI controller.</span>
    {:else}
      <div class="mlist">
        {#each cfg.midi as m, i (i)}
          <button type="button" class="mrow" class:sel={sel?.kind === "midi" && sel.index === i} onclick={() => (controllers.selected = { kind: "midi", index: i })}>
            <span class="meta">{midiPortLabel(m)}</span>
            <span>{midiLabel(m)}</span>
            <span class="act">{m.binding.label || actionLabel(m.binding.action, world)}</span>
          </button>
        {/each}
      </div>
    {/if}
    {#if sel?.kind === "midi" && cfg.midi[sel.index]}
      {@const m = cfg.midi[sel.index]!}
      {@const idx = sel.index}
      <h3>{midiLabel(m)}</h3>
      <div class="row">
        <span class="lab">From</span>
        <Segmented
          size="sm"
          label="From"
          options={[
            { value: "this", label: m.port ?? "This input" },
            { value: "any", label: "Any input" },
          ]}
          value={m.port === null ? "any" : "this"}
          onchange={(v) => setMidiPort(idx, v === "any" ? null : (snap.midi[0]?.name ?? m.port))}
        />
      </div>
      <ControllerAction binding={m.binding} {world} onchange={(nb) => setMidi(idx, nb)} />
      {#if m.kind === "cc"}<span class="meta">A button sending control change: pressed when it goes to 64 or more, let go below 64.</span>{/if}
    {/if}
  </section>

  <section class="card" data-testid="controllers-file">
    <h2>This computer's mappings</h2>
    <span class="meta">Kept on this computer only (they belong to the controllers plugged into it). Export them to a file to take them to another computer; importing replaces this computer's mappings, and a deck that isn't plugged in here takes over a connected deck of the same model.</span>
    <div class="row">
      <Button size="sm" onclick={exportFile}>Export…</Button>
      <Button size="sm" onclick={() => fileInput?.click()}>Import…</Button>
      <input bind:this={fileInput} type="file" accept=".json,application/json" hidden onchange={importFile} />
    </div>
    {#if note}<span class="meta">{note}</span>{/if}
    {#if error}<span class="err" role="alert">{error}</span>{/if}
  </section>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .spacer {
    flex: 1;
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  h3 {
    margin: 6px 0 0;
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .dev {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name {
    font-weight: 600;
  }
  .deck {
    display: grid;
    grid-template-columns: repeat(var(--cols), 72px);
    gap: 8px;
    padding: 12px;
    width: max-content;
    max-width: 100%;
    overflow-x: auto;
    border-radius: 14px;
    background: #0d0e11;
    border: 1px solid var(--line-strong);
  }
  .key {
    width: 72px;
    height: 72px;
    padding: 4px 3px;
    border-radius: 10px;
    border: 0;
    background: #22252b;
    color: #fff;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    font-size: 10.5px;
    font-weight: 600;
    line-height: 1.15;
    text-align: center;
    overflow: hidden;
    cursor: pointer;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.06);
  }
  .key.empty {
    background: #050506;
  }
  .key.active {
    box-shadow: inset 0 0 0 4px #2fbf71;
  }
  .key.live {
    box-shadow: inset 0 0 0 4px #e5484d;
  }
  .key.flash {
    box-shadow: inset 0 0 0 4px var(--ring, #2fbf71);
  }
  .swatch {
    width: 16px;
    height: 16px;
    border-radius: 4px;
    background: #22252b;
    box-shadow: inset 0 0 0 3px var(--ring);
  }
  .key.sel {
    outline: 2px solid var(--accent-ring);
    outline-offset: 2px;
  }
  .key.held {
    transform: scale(0.94);
  }
  .key.touch {
    height: 28px;
    grid-column: span 2;
    width: auto;
    border-radius: 6px;
  }
  .kl {
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    overflow-wrap: break-word;
    hyphens: auto;
  }
  .kd {
    font-size: 9px;
    font-weight: 500;
    opacity: 0.75;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .lab {
    min-width: 120px;
    color: var(--text-label);
  }
  .bright {
    margin-top: 4px;
  }
  .mlist {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: var(--r);
    overflow: hidden;
  }
  .mrow {
    display: grid;
    grid-template-columns: minmax(120px, 1fr) minmax(140px, 1fr) minmax(140px, 1.4fr);
    gap: 12px;
    padding: 7px 10px;
    border: 0;
    border-bottom: 1px solid var(--line-soft);
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: var(--fs);
    cursor: pointer;
  }
  .mrow:last-child {
    border-bottom: 0;
  }
  .mrow:hover {
    background: var(--surface-raised);
  }
  .mrow.sel {
    background: var(--accent-sel);
  }
  .act {
    color: var(--text-strong);
  }
  .meta {
    color: var(--text-meta);
  }
  p.meta {
    margin: 0;
  }
  .err {
    color: var(--danger-text);
  }
</style>
