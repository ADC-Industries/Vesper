// Settings ▸ Controllers at run time (desktop app): the shell's Stream Decks and MIDI inputs (the
// shared `vesper-controllers` crate), this computer's mappings (local storage: they belong to the
// controllers plugged into this PC), and the glue: a key press or MIDI pad runs its switcher
// action (the Switcher page's own requests; fade to black, going live and stopping wait for a
// ~0.5 s hold), and each deck's keys are redrawn from the switcher (tally on the preview and
// program keys, the live and recording state), as MIDI pads' lights are.
//
// The actions are plain TypeScript in `controllerActions.ts`; the mapping model is
// `@vesper/client/controllers`.

import { isTauri } from "@vesper/client";
import {
  adoptDecks,
  controllersList,
  controllersSave,
  deckMapping,
  feedbackBytes,
  findMidi,
  FLASH_MS,
  learnMidi,
  midiKind,
  midiLightKey,
  midiListen,
  midiPorts,
  midiRelease,
  midiSend,
  midiTrigger,
  NO_CONTROLLERS,
  onControllers,
  pageAfter,
  streamdeckBrightness,
  streamdeckSetKeys,
  writeConfig,
  type ControllersSnapshot,
  type DeckInfo,
  type MidiMessage,
} from "@vesper/client/controllers";
import * as act from "./actions";
import * as captions from "./captionsActions";
import { globalVisible } from "./libraryActions";
import { emptyConfig, flashes, HOLD_MS, keyFaces, keyState, needsHold, readConfig, requestFor, type ControllersConfig, type Request, type TranseptAction, type World } from "./controllerActions";
import { creds } from "./creds";
import { session } from "./session.svelte";
import { streams } from "./streams.svelte";
import { canOperate } from "./switcher";
import { toasts } from "./toasts.svelte";

/** The local-storage preference (this computer only). */
export const CONTROLLERS_PREF = "controllers";

/** What the editor has selected: a deck key (on a page) or a learned MIDI message. */
export type ControllerSelection = { kind: "key"; deck: string; page: number; key: number } | { kind: "midi"; index: number };

class ControllersState {
  readonly available = isTauri();
  snapshot = $state.raw<ControllersSnapshot>(NO_CONTROLLERS);
  config = $state.raw<ControllersConfig>(readConfig(creds.pref(CONTROLLERS_PREF)) ?? emptyConfig());
  /** Each deck's page now (by deck ID). */
  pages = $state<Record<string, number>>({});
  /** The next key press or MIDI message selects (or learns) instead of running its action. */
  learning = $state(false);
  selected = $state.raw<ControllerSelection | null>(null);
  /** Keys held down now ("deck:key"), shown pressed in the editor. */
  held = $state.raw<Set<string>>(new Set());
  /** Keys and pads lit for a moment after a press (cut, a preset…). */
  flashing = $state.raw<Set<string>>(new Set());
  /** Keys and pads whose held action is under way (an amber ring until it goes or is let go). */
  holding = $state.raw<Set<string>>(new Set());
  /** Settings ▸ Controllers is open: every MIDI input is listened to (to learn from any). */
  pageOpen = $state(false);

  private started = false;
  private sentFaces = new Map<string, string>();
  private sentBrightness = new Map<string, number>();
  private sentLights = new Map<string, { port: string; on: boolean }>();
  private sentListen: string | null = null;
  private lastCc = new Map<string, number>();
  private flashTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private holdTimers = new Map<string, ReturnType<typeof setTimeout>>();

  /** The switcher now (labels, keys, requests). */
  world(): World {
    return { status: session.transept, streams: streams.status, destinations: streams.settings?.destinations ?? [] };
  }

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
      // Keys and lights redrawn when the switcher, the mappings or the pages change.
      $effect(() => {
        this.push(this.snapshot, this.config, this.pages, this.world(), this.flashing, this.holding);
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
    for (const id of [...this.sentFaces.keys()]) if (!s.decks.some((d) => d.id === id)) this.sentFaces.delete(id);
    for (const id of [...this.sentBrightness.keys()]) if (!s.decks.some((d) => d.id === id)) this.sentBrightness.delete(id);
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

  /** A deck's keys in `set` ("deck:key" entries) as key indexes. */
  keysOf(deckId: string, set: Set<string>): Set<number> {
    const out = new Set<number>();
    const prefix = `${deckId}:`;
    for (const f of set) if (f.startsWith(prefix)) out.add(Number(f.slice(prefix.length)));
    return out;
  }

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

  private push(snap: ControllersSnapshot, config: ControllersConfig, _pages: Record<string, number>, w: World, flashing: Set<string>, holding: Set<string>) {
    for (const deck of snap.decks) {
      const m = deckMapping(config, deck);
      const p = this.pageOf(deck);
      if (deck.keyPx > 0) {
        const faces = keyFaces(deck, m.pages[p] ?? {}, p, m.pages.length, w, this.keysOf(deck.id, flashing), config.flash, this.keysOf(deck.id, holding));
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
      const on = keyState(mb.binding.action, w).highlight !== "none" || holding.has(k) || (config.flash !== "off" && flashing.has(k));
      if (this.sentLights.get(k)?.on === on) continue;
      const bytes = feedbackBytes(mb, on);
      if (!bytes) continue;
      this.sentLights.set(k, { port: mb.port, on });
      void midiSend(mb.port, bytes).catch(() => {});
    }
  }

  // ---- input ----------------------------------------------------------------------------------

  /** A key or pad went down (`id`: its "deck:key" or pad light key). */
  private press(id: string, a: TranseptAction) {
    if (!session.conn || !canOperate(session.role)) return;
    if (needsHold(a)) {
      if (this.holdTimers.has(id)) return;
      this.holding = new Set(this.holding).add(id);
      this.holdTimers.set(
        id,
        setTimeout(() => {
          this.endHold(id);
          void this.run(a);
        }, HOLD_MS),
      );
      return;
    }
    if (flashes(a)) this.flash(id);
    void this.run(a);
  }

  /** A key or pad let go: a hold not yet complete is cancelled. */
  private release(id: string) {
    this.endHold(id);
  }

  private endHold(id: string) {
    const t = this.holdTimers.get(id);
    if (!t) return;
    clearTimeout(t);
    this.holdTimers.delete(id);
    const next = new Set(this.holding);
    next.delete(id);
    this.holding = next;
  }

  /** Runs an action through the Switcher's own requests (failures are their toasts). */
  async run(a: TranseptAction) {
    const r = requestFor(a, this.world());
    if ("none" in r) {
      if (r.none) toasts.push("warning", r.none);
      return;
    }
    await runRequest(r);
  }

  private onKey(deckId: string, key: number, down: boolean) {
    const id = `${deckId}:${key}`;
    const held = new Set(this.held);
    if (down) held.add(id);
    else held.delete(id);
    this.held = held;
    if (!down) {
      this.release(id);
      return;
    }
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
    this.press(id, b.action);
  }

  private onMidi(port: string, m: MidiMessage) {
    const ccKey = `${port}|${m.channel}|${m.number}`;
    const lastValue = m.kind === "cc" ? this.lastCc.get(ccKey) : undefined;
    if (m.kind === "cc") this.lastCc.set(ccKey, m.value);
    if (this.learning) {
      if (m.kind === "noteOff" || !midiKind(m)) return;
      const r = learnMidi<TranseptAction>(this.config, port, m, { type: "cut" });
      if (!r) return;
      this.learning = false;
      this.setConfig(r.config);
      this.selected = { kind: "midi", index: r.index };
      return;
    }
    const b = findMidi(this.config, port, m);
    if (!b) return;
    const id = midiLightKey(b);
    if (midiRelease(m, lastValue)) {
      this.release(id);
      return;
    }
    const t = midiTrigger(false, m, lastValue);
    if (!t) return;
    // A program change has no release: it can't hold, so it doesn't run a held action.
    if (m.kind === "program" && needsHold(b.binding.action)) return;
    this.press(id, b.binding.action);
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
    return controllersSave(writeConfig(this.config), "transept-controllers.json");
  }

  /** Import: a file's mappings replace this computer's. Returns an error to show, or null. */
  importText(text: string): string | null {
    const c = readConfig(text);
    if (!c) return "That file isn't a Transept controllers export.";
    this.setConfig(adoptDecks(c, this.snapshot.decks));
    this.selected = null;
    this.sentLights.clear();
    return null;
  }
}

/** Makes a request with the Switcher page's own calls. */
export async function runRequest(r: Request): Promise<void> {
  switch (r.kind) {
    case "preview":
      return act.toPreview(r.scene);
    case "cut":
      return act.cut();
    case "take":
      return act.take();
    case "ftb":
      return act.fadeToBlack(r.on);
    case "preset":
      return act.recallPreset(r.camera, r.number);
    case "goLive":
      await streams.goLive(r.destinations);
      return;
    case "stopLive":
      await streams.stop();
      return;
    case "record":
      await (r.on ? streams.startRecording() : streams.stopRecording());
      return;
    case "captions":
      await captions.setOn(r.on);
      return;
    case "globalLayer":
      await globalVisible(r.id, r.on);
      return;
  }
}

export const controllers = new ControllersState();
