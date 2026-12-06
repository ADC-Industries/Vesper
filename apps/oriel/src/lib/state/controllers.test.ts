import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ShowState } from "$protocol";
import type { ControllersConfig, Docs } from "../controllers/mapping";
import type { ControllersSnapshot } from "../tauri";

// The desktop shell, recording what is sent to the MIDI outputs.
const sent = vi.hoisted(() => ({ midi: [] as { port: string; bytes: number[] }[] }));
vi.mock("../tauri", () => ({
  isTauri: () => false,
  controllersList: async () => null,
  controllersSave: async () => null,
  midiListen: async () => {},
  midiSend: async (port: string, bytes: number[]) => void sent.midi.push({ port, bytes }),
  onControllers: async () => () => {},
  streamdeckBrightness: async () => {},
  streamdeckSetKeys: async () => {},
}));
vi.mock("../pages/show/presCache.svelte", () => ({ presCache: { docs: new Map() } }));
vi.mock("./prefs", () => ({ creds: { pref: () => null, setPref: () => {} } }));
vi.mock("./session.svelte", () => ({ session: { macros: [], looks: [], clearGroups: [], run: async () => {} } }));
vi.mock("./showDocs.svelte", () => ({ showDocsState: { messageDocs: [], propDocs: [] } }));
vi.mock("./timers.svelte", () => ({ timersState: { timerDocs: [] } }));

const { controllers } = await import("./controllers.svelte");

// The state's private glue, driven as the shell's events and the redraw effect would.
type Glue = {
  setSnapshot(s: ControllersSnapshot): void;
  push(snap: ControllersSnapshot, config: ControllersConfig, pages: Record<string, number>, live: ShowState | null, docs: Docs, flashing: Set<string>): void;
};
const glue = controllers as unknown as Glue;

const PORT = "Example Pads MIDI 1";
const snap = (feedback: boolean | null): ControllersSnapshot => ({
  decks: [],
  midi: feedback === null ? [] : [{ name: PORT, feedback, listening: true }],
  deckProblem: null,
  midiProblem: null,
});
// A pad mapped to a look, and that look live: the pad is lit.
const CONFIG: ControllersConfig = {
  version: 1,
  decks: {},
  midi: [{ port: PORT, kind: "note", channel: 10, number: 36, binding: { action: { type: "look", id: "look-1" } } }],
};
const LIVE = { activeLook: "look-1" } as unknown as ShowState;
const DOCS: Docs = { macros: [], looks: [], clearGroups: [], timers: [], messages: [], props: [] };
const ON = [0x99, 36, 127];

function plug(s: ControllersSnapshot) {
  glue.setSnapshot(s);
  glue.push(s, CONFIG, {}, LIVE, DOCS, new Set());
}

describe("MIDI pad lights (review 10, finding 8)", () => {
  beforeEach(() => {
    plug(snap(null));
    sent.midi.length = 0;
  });

  it("lights a pad once, and again after its controller is unplugged and plugged in", () => {
    plug(snap(true));
    expect(sent.midi).toEqual([{ port: PORT, bytes: ON }]);
    // Redrawn with nothing changed: nothing more sent.
    glue.push(controllers.snapshot, CONFIG, {}, LIVE, DOCS, new Set());
    expect(sent.midi.length).toBe(1);
    // Unplugged, then back (dark): the light is sent again.
    plug(snap(null));
    expect(sent.midi.length).toBe(1);
    plug(snap(true));
    expect(sent.midi).toEqual([
      { port: PORT, bytes: ON },
      { port: PORT, bytes: ON },
    ]);
  });

  it("lights it again when only its output went away and came back", () => {
    plug(snap(true));
    plug(snap(false));
    plug(snap(true));
    expect(sent.midi).toEqual([
      { port: PORT, bytes: ON },
      { port: PORT, bytes: ON },
    ]);
  });
});

describe("MIDI pad press flash", () => {
  // A pad mapped to Next (no state of its own): lit only by a press flash.
  const NEXT: ControllersConfig = {
    version: 1,
    decks: {},
    midi: [{ port: PORT, kind: "note", channel: 10, number: 37, binding: { action: { type: "next" } } }],
  };
  const KEY = `midi|${PORT}|note|10|37`;
  const PAD_ON = [0x99, 37, 127];

  beforeEach(() => {
    plug(snap(null));
    sent.midi.length = 0;
  });

  it("flashes a pressed pad by default", () => {
    const s = snap(true);
    glue.setSnapshot(s);
    glue.push(s, NEXT, {}, null, DOCS, new Set([KEY]));
    expect(sent.midi).toEqual([{ port: PORT, bytes: PAD_ON }]);
  });

  it("doesn't flash it with the press flash Off, but still lights an active state", () => {
    const s = snap(true);
    glue.setSnapshot(s);
    glue.push(s, { ...NEXT, flash: "off" }, {}, null, DOCS, new Set([KEY]));
    expect(sent.midi).toEqual([{ port: PORT, bytes: [0x99, 37, 0] }]);
    // An active state (the look live) still lights a pad with the flash Off.
    glue.push(s, { ...CONFIG, flash: "off" }, {}, LIVE, DOCS, new Set());
    expect(sent.midi).toEqual([
      { port: PORT, bytes: [0x99, 37, 0] },
      { port: PORT, bytes: ON },
    ]);
  });
});
