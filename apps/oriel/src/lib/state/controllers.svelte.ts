// Settings ▸ Controllers at run time (desktop app): the desktop shell's Stream Decks and MIDI
// inputs, this computer's mappings (kept in local storage like Oriel's other per-computer
// preferences; not in the Codex backup: they belong to the decks plugged into this PC), and the
// glue: a key press or MIDI message runs its action through the session (the same commands the
// Show page sends), and each deck's keys are redrawn from the live show state (labels, colours,
// highlights), as MIDI pads' lights are.
//
// The mapping logic is plain TypeScript in `controllers/mapping.ts`.

import type { ShowState } from "$protocol";
import {
  adoptDecks,
  commandFor,
  deckMapping,
  emptyConfig,
  feedbackBytes,
  findMidi,
  FLASH_MS,
  flashes,
  hexColor,
  highlightOf,
  keyFaces,
  learnMidi,
  midiKind,
  midiTrigger,
  pageAfter,
  readConfig,
  writeConfig,
  type Binding,
  type ControllersConfig,
  type DeckInfo,
  type DispatchContext,
  type Docs,
  type MidiBinding,
  type MidiMessage,
} from "../controllers/mapping";
import { controllersList, controllersSave, isTauri, midiListen, midiSend, onControllers, streamdeckBrightness, streamdeckSetKeys, type ControllersSnapshot } from "../tauri";
import { presCache } from "../pages/show/presCache.svelte";
import { midiPorts } from "../controllers/mapping";
import { creds } from "./prefs";
import { session } from "./session.svelte";
import { showDocsState } from "./showDocs.svelte";
import { timersState } from "./timers.svelte";

/** The local-storage preference (this computer only). */
export const CONTROLLERS_PREF = "controllers";

/** What the editor has selected: a deck key (on a page) or a learned MIDI message. */
export type ControllerSelection = { kind: "key"; deck: string; page: number; key: number } | { kind: "midi"; index: number };

const EMPTY: ControllersSnapshot = { decks: [], midi: [], deckProblem: null, midiProblem: null };

class ControllersState {
  readonly available = isTauri();
  snapshot = $state.raw<ControllersSnapshot>(EMPTY);
  config = $state.raw<ControllersConfig>(readConfig(creds.pref(CONTROLLERS_PREF)) ?? emptyConfig());
  /** Each deck's page now (by deck ID). */
  pages = $state<Record<string, number>>({});
  /** The next key press or MIDI message selects (or learns) instead of running its action. */
  learning = $state(false);
  selected = $state.raw<ControllerSelection | null>(null);
  /** The live show state (followed while connected). */
  live = $state.raw<ShowState | null>(null);
  /** Keys held down now ("deck:key"), shown pressed in the editor. */
  held = $state.raw<Set<string>>(new Set());
  /** Keys ("deck:key") and pads (their light's key) lit for a moment after a press, for an
   *  action with no state of its own (a macro, next slide, a clear, …). */
  flashing = $state.raw<Set<string>>(new Set());
  /** Settings ▸ Controllers is open: every MIDI input is listened to (to learn from any). */
  pageOpen = $state(false);

  private started = false;
  private sentFaces = new Map<string, string>();
  private sentBrightness = new Map<string, number>();
  /** Each pad light sent (by its key), with the input it belongs to. */
  private sentLights = new Map<string, { port: string; on: boolean }>();
  private sentListen: string | null = null;
  private lastCc = new Map<string, number>();
  private flashTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private faderTimers = new Map<string, { timer: ReturnType<typeof setTimeout>; value: number }>();

  /** The documents labels and the editor's lists come from (the active collection's). */
  docs(): Docs {
    return {
      macros: session.macros.map((m) => ({ id: m.id, name: m.name ?? "Macro", color: hexColor(m.color) })),
      looks: session.looks.map((l) => ({ id: l.id, name: l.name ?? "Look" })),
      clearGroups: session.clearGroups.map((g) => ({ id: g.id, name: g.name ?? "Clear group", color: hexColor(g.tint) })),
      timers: timersState.timerDocs.map((t) => ({ id: t.id, name: t.name ?? "Timer" })),
      messages: showDocsState.messageDocs.map((m) => ({ id: m.id, name: m.name ?? "Message" })),
      props: showDocsState.propDocs.map((p) => ({ id: p.id, name: p.name ?? "Prop" })),
    };
  }

  /** What `dispatch` and the keys need from the session. */
  readonly ctx: DispatchContext = {
    run: (c) => session.run(c),
    state: () => this.live,
    slides: (id) => presCache.docs.get(id)?.slides ?? (session.open?.presentation.id === id ? session.open.slides : null),
    openPresentation: () => {
      const o = session.open;
      return o && !o.prop && !o.theme && !o.stageLayout ? { id: o.presentation.id, playlistItem: o.playlistItem } : null;
    },
    playlist: (id) => {
      const pl = session.playlist;
      return pl && (id === null || pl.id === id) ? pl : null;
    },
  };

  /** Starts following the shell's controllers (once, at start-up; nothing in a browser). */
  start() {
    if (!this.available || this.started) return;
    this.started = true;
    void onControllers({
      changed: (s) => this.setSnapshot(s),
      key: (e) => this.onKey(e.device, e.key, e.down),
      midi: (e) => this.onMidi(e.port, e.message),
    });
    void controllersList()
      .then((s) => s && this.setSnapshot(s))
      .catch(() => {});
    $effect.root(() => {
      // The live show state, from the connection's store.
      $effect(() => {
        const conn = session.conn;
        if (!conn) {
          this.live = null;
          return;
        }
        return conn.show.subscribe((s) => (this.live = s?.state ?? null));
      });
      // Keys and lights redrawn when the state, the documents, the mappings or the pages change.
      $effect(() => {
        this.push(this.snapshot, this.config, this.pages, this.live, this.docs(), this.flashing);
      });
      // The MIDI inputs opened.
      $effect(() => {
        const ports = midiPorts(this.config, this.pageOpen || this.learning);
        const json = JSON.stringify(ports);
        if (json === this.sentListen) return;
        this.sentListen = json;
        void midiListen(ports).catch(() => {});
      });
    });
  }

  private setSnapshot(s: ControllersSnapshot) {
    // A deck unplugged: drawn again in full when it comes back.
    for (const id of [...this.sentFaces.keys()]) if (!s.decks.some((d) => d.id === id)) this.sentFaces.delete(id);
    for (const id of [...this.sentBrightness.keys()]) if (!s.decks.some((d) => d.id === id)) this.sentBrightness.delete(id);
    // A MIDI controller unplugged or plugged in again (its output gone, or back): its pads' lights
    // sent again in full (the controller came back dark).
    const lit = (x: ControllersSnapshot) => new Set(x.midi.filter((p) => p.feedback).map((p) => p.name));
    const [before, now] = [lit(this.snapshot), lit(s)];
    for (const [k, l] of [...this.sentLights]) if (!before.has(l.port) || !now.has(l.port)) this.sentLights.delete(k);
    this.snapshot = s;
  }

  /** The page a deck shows now (within its pages). */
  pageOf(deck: DeckInfo): number {
    const n = deckMapping(this.config, deck).pages.length;
    return Math.min(n - 1, Math.max(0, this.pages[deck.id] ?? 0));
  }

  /** A deck's keys lit by a press now (key indexes). */
  flashingKeys(deckId: string, flashing: Set<string> = this.flashing): Set<number> {
    const out = new Set<number>();
    const prefix = `${deckId}:`;
    for (const f of flashing) if (f.startsWith(prefix)) out.add(Number(f.slice(prefix.length)));
    return out;
  }

  /** Lights a key or pad for `FLASH_MS` (a press again while lit only keeps it lit longer, so
   *  quick presses send nothing more to the deck). */
  private flash(id: string) {
    const t = this.flashTimers.get(id);
    if (t) clearTimeout(t);
    else this.flashing = new Set(this.flashing).add(id);
    this.flashTimers.set(
      id,
      setTimeout(() => {
        this.flashTimers.delete(id);
        const next = new Set(this.flashing);
        next.delete(id);
        this.flashing = next;
      }, FLASH_MS),
    );
  }

  private push(snap: ControllersSnapshot, config: ControllersConfig, _pages: Record<string, number>, live: ShowState | null, docs: Docs, flashing: Set<string>) {
    for (const deck of snap.decks) {
      const m = deckMapping(config, deck);
      const p = this.pageOf(deck);
      if (deck.keyPx > 0) {
        const faces = keyFaces(deck, m.pages[p] ?? {}, p, m.pages.length, docs, live, this.ctx.slides, this.flashingKeys(deck.id, flashing), config.flash);
        const json = JSON.stringify(faces);
        if (this.sentFaces.get(deck.id) !== json) {
          this.sentFaces.set(deck.id, json);
          void streamdeckSetKeys(deck.id, faces).catch(() => {});
        }
      }
      const b = m.brightness ?? 70;
      if (this.sentBrightness.get(deck.id) !== b) {
        this.sentBrightness.set(deck.id, b);
        void streamdeckBrightness(deck.id, b).catch(() => {});
      }
    }
    // MIDI pad lights: a learned note or control change of an input with an output of its name.
    for (const mb of config.midi) {
      if (!mb.port || !snap.midi.some((p) => p.name === mb.port && p.feedback)) continue;
      const k = midiLightKey(mb);
      // Press flash Off: a pad lights only for an active state.
      const on = highlightOf(mb.binding.action, live) !== "none" || (config.flash !== "off" && flashing.has(k));
      if (this.sentLights.get(k)?.on === on) continue;
      const bytes = feedbackBytes(mb, on);
      if (!bytes) continue;
      this.sentLights.set(k, { port: mb.port, on });
      void midiSend(mb.port, bytes).catch(() => {});
    }
  }

  // ---- input ----------------------------------------------------------------------------------

  private onKey(deckId: string, key: number, down: boolean) {
    const id = `${deckId}:${key}`;
    const held = new Set(this.held);
    if (down) held.add(id);
    else held.delete(id);
    this.held = held;
    if (!down) return;
    const deck = this.snapshot.decks.find((d) => d.id === deckId);
    if (!deck) return;
    const page = this.pageOf(deck);
    if (this.learning) {
      this.learning = false;
      this.selected = { kind: "key", deck: deckId, page, key };
      return;
    }
    const b = deckMapping(this.config, deck).pages[page]?.[String(key)];
    if (!b) return;
    if (b.action.type === "page") {
      const n = deckMapping(this.config, deck).pages.length;
      this.pages = { ...this.pages, [deckId]: pageAfter(b.action, page, n) };
      return;
    }
    if (flashes(b.action)) this.flash(id);
    const c = commandFor(b.action, this.ctx);
    if (c) void session.run(c);
  }

  private onMidi(port: string, m: MidiMessage) {
    const ccKey = `${port}|${m.channel}|${m.number}`;
    const lastValue = m.kind === "cc" ? this.lastCc.get(ccKey) : undefined;
    if (m.kind === "cc") this.lastCc.set(ccKey, m.value);
    if (this.learning) {
      if (m.kind === "noteOff" || !midiKind(m)) return;
      const r = learnMidi(this.config, port, m, m.kind === "cc" ? { type: "volume", target: "master" } : { type: "next" });
      if (!r) return;
      this.learning = false;
      this.setConfig(r.config);
      this.selected = { kind: "midi", index: r.index };
      return;
    }
    const b = findMidi(this.config, port, m);
    if (!b) return;
    const t = midiTrigger(b, m, lastValue);
    if (!t) return;
    if ("fader" in t) {
      this.fader(ccKey, b.binding, t.fader);
      return;
    }
    if (flashes(b.binding.action)) this.flash(midiLightKey(b));
    const c = commandFor(b.binding.action, this.ctx);
    if (c) void session.run(c);
  }

  /** A fader's value sent at most every 60 ms (the last value always). */
  private fader(key: string, b: Binding, value: number) {
    const pending = this.faderTimers.get(key);
    if (pending) {
      pending.value = value;
      return;
    }
    const send = (v: number) => {
      const c = commandFor(b.action, this.ctx, v);
      if (c) void session.run(c);
    };
    send(value);
    const entry = {
      value,
      timer: setTimeout(() => {
        this.faderTimers.delete(key);
        if (entry.value !== value) send(entry.value);
      }, 60),
    };
    this.faderTimers.set(key, entry);
  }

  // ---- editing --------------------------------------------------------------------------------

  setConfig(c: ControllersConfig) {
    this.config = c;
    creds.setPref(CONTROLLERS_PREF, JSON.stringify(c));
  }

  setPage(deck: DeckInfo, page: number) {
    this.pages = { ...this.pages, [deck.id]: page };
  }

  /** Export…: the mappings as a JSON file. Returns where it was saved (null: cancelled). */
  async exportFile(): Promise<string | null> {
    return controllersSave(writeConfig(this.config), "oriel-controllers.json");
  }

  /** Import: a file's mappings replace this computer's (decks not plugged in here go to a
   *  connected deck of the same model). Returns an error to show, or null. */
  importText(text: string): string | null {
    const c = readConfig(text);
    if (!c) return "That file isn't an Oriel controllers export.";
    this.setConfig(adoptDecks(c, this.snapshot.decks));
    this.selected = null;
    this.sentLights.clear();
    return null;
  }
}

/** A MIDI pad's light, by its input and message (also its `flashing` entry). */
function midiLightKey(mb: MidiBinding): string {
  return `midi|${mb.port}|${mb.kind}|${mb.channel}|${mb.number}`;
}

export const controllers = new ControllersState();
