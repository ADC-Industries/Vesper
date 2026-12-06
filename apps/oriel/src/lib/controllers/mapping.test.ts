import { describe, expect, it } from "vitest";
import type { PlaylistDetail, ShowState } from "$protocol";
import {
  actionLabel,
  actionMissing,
  addPage,
  adoptDecks,
  commandFor,
  deckMapping,
  emptyConfig,
  feedbackBytes,
  findMidi,
  flashes,
  flashHint,
  flashShown,
  hexColor,
  highlightOf,
  keyFaces,
  learnMidi,
  midiLabel,
  midiPorts,
  midiTrigger,
  newAction,
  pageAfter,
  readConfig,
  removePage,
  setKey,
  writeConfig,
  type ControllerAction,
  type DeckInfo,
  type DispatchContext,
  type Docs,
  type FlashColor,
  type MidiMessage,
} from "./mapping";

const MK2: DeckInfo = { id: "0080-SYNTH001", model: "Stream Deck MK.2", productId: 0x80, serial: "SYNTH001", cols: 5, rows: 3, buttons: 0, keyPx: 72 };
const MINI: DeckInfo = { id: "0063-SYNTH002", model: "Stream Deck Mini", productId: 0x63, serial: "SYNTH002", cols: 3, rows: 2, buttons: 0, keyPx: 80 };

const DOCS: Docs = {
  macros: [{ id: "m1", name: "Walk-in", color: "#336699" }],
  looks: [
    { id: "l1", name: "Lyrics Only" },
    { id: "l2", name: "Full" },
  ],
  clearGroups: [{ id: "g1", name: "Lyrics Off", color: null }],
  timers: [{ id: "t1", name: "Countdown" }],
  messages: [{ id: "msg1", name: "Parking" }],
  props: [{ id: "p1", name: "Logo Bug" }],
};

const PRES = "11111111-0000-4000-8000-000000000001";
const PL = "22222222-0000-4000-8000-000000000001";

function state(over: Record<string, unknown> = {}): ShowState {
  return {
    layers: { videoInput: null, media: null, foreground: null, slide: null, announcements: null, props: [], messages: [], audio: null },
    activeLook: null,
    timers: [],
    stageMessage: null,
    cursor: null,
    ...over,
  } as unknown as ShowState;
}

const live = (slideIndex: number, sectionName: string, playlist: { playlist: string; item: string } | null = null) => ({
  presentation: PRES,
  presentationName: "Morning Song",
  slide: `s${slideIndex}`,
  slideIndex,
  section: `sec-${sectionName}`,
  sectionName,
  playlist,
});

const SLIDES = [
  { index: 0, sectionName: "Verse 1", sectionStart: true },
  { index: 1, sectionName: "Verse 1", sectionStart: false },
  { index: 2, sectionName: "Chorus", sectionStart: true },
  { index: 3, sectionName: "Bridge", sectionStart: true },
];

const PLAYLIST = {
  id: PL,
  name: "Sunday",
  parent: null,
  purpose: "presentations",
  items: [
    { id: "h", displayName: "Songs", enabled: true, kind: { type: "header" }, presentation: null },
    { id: "i1", displayName: "One", enabled: true, kind: { type: "presentation" }, presentation: null },
    { id: "i2", displayName: "Two", enabled: false, kind: { type: "presentation" }, presentation: null },
    { id: "i3", displayName: "Three", enabled: true, kind: { type: "presentation" }, presentation: null },
  ],
} as unknown as PlaylistDetail;

function ctx(st: ShowState | null, open: ReturnType<DispatchContext["openPresentation"]> = null): DispatchContext & { sent: unknown[] } {
  const sent: unknown[] = [];
  return {
    sent,
    run: (c) => sent.push(c),
    state: () => st,
    slides: (id) => (id === PRES ? SLIDES : null),
    openPresentation: () => open,
    playlist: (id) => (id === null || id === PL ? PLAYLIST : null),
  };
}

describe("controller mappings", () => {
  it("assigns keys per deck and page, adds and removes pages", () => {
    let c = emptyConfig();
    c = setKey(c, MK2, 0, 4, { action: { type: "next" } });
    c = addPage(c, MK2);
    c = setKey(c, MK2, 1, 0, { action: { type: "look", id: "l1" }, color: "#112233" });
    expect(deckMapping(c, MK2).pages).toEqual([{ "4": { action: { type: "next" } } }, { "0": { action: { type: "look", id: "l1" }, color: "#112233" } }]);
    expect(deckMapping(c, MK2).model).toBe("Stream Deck MK.2");
    // Cleared.
    c = setKey(c, MK2, 0, 4, null);
    expect(deckMapping(c, MK2).pages[0]).toEqual({});
    // Removing a page keeps the others; the last page stays (empty).
    c = removePage(c, MK2, 0);
    expect(deckMapping(c, MK2).pages).toHaveLength(1);
    expect(deckMapping(c, MK2).pages[0]!["0"]!.action.type).toBe("look");
    c = removePage(c, MK2, 0);
    expect(deckMapping(c, MK2).pages).toEqual([{}]);
    // At most ten pages.
    for (let i = 0; i < 12; i++) c = addPage(c, MK2);
    expect(deckMapping(c, MK2).pages).toHaveLength(10);
    // Another deck isn't touched.
    expect(deckMapping(c, MINI).pages).toEqual([{}]);
  });

  it("moves between pages", () => {
    expect(pageAfter({ type: "page", op: "next" }, 0, 3)).toBe(1);
    expect(pageAfter({ type: "page", op: "next" }, 2, 3)).toBe(0);
    expect(pageAfter({ type: "page", op: "prev" }, 0, 3)).toBe(2);
    expect(pageAfter({ type: "page", op: "go", page: 1 }, 0, 3)).toBe(1);
    expect(pageAfter({ type: "page", op: "go", page: 7 }, 0, 3)).toBe(2);
    expect(pageAfter({ type: "page", op: "next" }, 0, 1)).toBe(0);
  });

  it("exports and imports, leaving out what it doesn't understand", () => {
    let c = setKey(emptyConfig(), MK2, 0, 0, { action: { type: "macro", id: "m1" }, label: "Start", color: "#AABBCC" });
    c = { ...c, midi: [{ port: "Pads", kind: "note", channel: 1, number: 36, binding: { action: { type: "next" } } }] };
    const back = readConfig(writeConfig(c));
    expect(back).toEqual({ ...c, decks: { [MK2.id]: { model: MK2.model, pages: [{ "0": { action: { type: "macro", id: "m1" }, label: "Start", color: "#aabbcc" } }] } } });
    expect(readConfig("not json")).toBeNull();
    expect(readConfig(JSON.stringify({ version: 2, decks: {}, midi: [] }))).toBeNull();
    expect(readConfig(null)).toBeNull();
    const messy = readConfig(
      JSON.stringify({
        version: 1,
        decks: { x: { model: "Stream Deck XL", pages: [{ "0": { action: { type: "fly" } }, "1": { action: { type: "next" } }, nope: { action: { type: "next" } } }], brightness: 140 } },
        midi: [
          { port: null, kind: "cc", channel: 2, number: 7, binding: { action: { type: "volume", target: "master" } } },
          { port: "P", kind: "note", channel: 17, number: 1, binding: { action: { type: "next" } } },
          { port: "P", kind: "sysex", channel: 1, number: 1, binding: { action: { type: "next" } } },
        ],
      }),
    )!;
    expect(messy.decks.x).toEqual({ model: "Stream Deck XL", pages: [{ "1": { action: { type: "next" } } }], brightness: 100 });
    expect(messy.midi).toHaveLength(1);
    expect(messy.midi[0]!.port).toBeNull();
  });

  it("gives an imported deck's mapping to a connected deck of the same model", () => {
    const other = { ...MK2, id: "0080-OTHER" };
    const file = setKey(setKey(emptyConfig(), other, 0, 1, { action: { type: "prev" } }), { ...MINI, id: "0063-GONE" }, 0, 0, { action: { type: "clearAll" } });
    const adopted = adoptDecks(file, [MK2]);
    expect(Object.keys(adopted.decks).sort()).toEqual(["0063-GONE", MK2.id]);
    expect(adopted.decks[MK2.id]!.pages[0]!["1"]!.action).toEqual({ type: "prev" });
    // A deck that has its own mapping in the file keeps it.
    const own = setKey(file, MK2, 0, 9, { action: { type: "next" } });
    const kept = adoptDecks(own, [MK2]);
    expect(kept.decks[MK2.id]!.pages[0]!["9"]).toBeTruthy();
    expect(kept.decks["0080-OTHER"]).toBeTruthy();
  });

  it("learns MIDI messages and finds them again", () => {
    const pad: MidiMessage = { kind: "noteOn", channel: 10, number: 36, value: 99 };
    const r = learnMidi(emptyConfig(), "Pads", pad, { type: "next" })!;
    expect(r.index).toBe(0);
    expect(r.config.midi[0]).toEqual({ port: "Pads", kind: "note", channel: 10, number: 36, binding: { action: { type: "next" } } });
    // Learning the same pad again selects it.
    expect(learnMidi(r.config, "Pads", { ...pad, value: 3 }, { type: "prev" })!.config).toBe(r.config);
    // Found from its input (not from another, unless bound to any input).
    expect(findMidi(r.config, "Pads", pad)?.number).toBe(36);
    expect(findMidi(r.config, "Keys", pad)).toBeNull();
    const any = { ...r.config, midi: [{ ...r.config.midi[0]!, port: null }] };
    expect(findMidi(any, "Keys", pad)).not.toBeNull();
    // Another channel or number: nothing.
    expect(findMidi(r.config, "Pads", { ...pad, channel: 1 })).toBeNull();
    expect(midiLabel(r.config.midi[0]!)).toBe("Note C1 (36) · ch 10");
    expect(midiLabel({ kind: "cc", channel: 1, number: 7 })).toBe("CC 7 · ch 1");
    expect(midiLabel({ kind: "program", channel: 2, number: 0 })).toBe("Program 1 · ch 2");
    // Only the inputs the mappings use are opened (all while learning, or for an any-input one).
    expect(midiPorts(emptyConfig(), false)).toEqual([]);
    expect(midiPorts(r.config, false)).toEqual(["Pads"]);
    expect(midiPorts(r.config, true)).toBeNull();
    expect(midiPorts(any, false)).toBeNull();
  });

  it("presses on note on, program change and a control change crossing 64; faders take the value", () => {
    const note = { port: "P", kind: "note" as const, channel: 1, number: 1, binding: { action: { type: "next" } as ControllerAction } };
    expect(midiTrigger(note, { kind: "noteOn", channel: 1, number: 1, value: 1 }, undefined)).toEqual({ press: true });
    expect(midiTrigger(note, { kind: "noteOff", channel: 1, number: 1, value: 0 }, undefined)).toBeNull();
    const ccButton = { ...note, kind: "cc" as const };
    expect(midiTrigger(ccButton, { kind: "cc", channel: 1, number: 1, value: 127 }, 0)).toEqual({ press: true });
    expect(midiTrigger(ccButton, { kind: "cc", channel: 1, number: 1, value: 127 }, 127)).toBeNull();
    expect(midiTrigger(ccButton, { kind: "cc", channel: 1, number: 1, value: 0 }, 127)).toBeNull();
    const fader = { ...ccButton, binding: { action: { type: "volume", target: "master" } as ControllerAction } };
    expect(midiTrigger(fader, { kind: "cc", channel: 1, number: 1, value: 127 }, 120)).toEqual({ fader: 1 });
    expect(commandFor(fader.binding.action, ctx(null), 0.75)).toEqual({ type: "setVolume", target: "master", db: 0 });
    expect(commandFor({ type: "volume", target: "audio" }, ctx(null), 0)).toMatchObject({ type: "setVolume", target: "layer", layer: "audio" });
    expect(feedbackBytes(note, true)).toEqual([0x90, 1, 127]);
    expect(feedbackBytes({ ...note, channel: 3 }, false)).toEqual([0x92, 1, 0]);
    expect(feedbackBytes({ ...note, kind: "program" }, true)).toBeNull();
  });

  it("sends each action's session command", () => {
    const c = ctx(state({ layers: { ...state().layers, slide: live(1, "Verse 1", { playlist: PL, item: "i1" }) } }));
    const cmd = (a: ControllerAction) => commandFor(a, c);
    expect(cmd({ type: "next" })).toEqual({ type: "next" });
    expect(cmd({ type: "prev" })).toEqual({ type: "prev" });
    expect(cmd({ type: "slide", index: 3 })).toEqual({ type: "triggerSlide", presentation: PRES, index: 3, playlistItem: { playlist: PL, item: "i1" } });
    expect(cmd({ type: "section", name: "chorus" })).toMatchObject({ type: "triggerSlide", presentation: PRES, index: 2 });
    expect(cmd({ type: "section", name: "Coda" })).toBeNull();
    expect(cmd({ type: "macro", id: "m1" })).toEqual({ type: "triggerMacro", macro: "m1" });
    expect(cmd({ type: "clearAll" })).toEqual({ type: "clearAll" });
    expect(cmd({ type: "clearLayer", layer: "props" })).toEqual({ type: "clearLayer", layer: "props" });
    expect(cmd({ type: "clearGroup", id: "g1" })).toEqual({ type: "clearGroup", id: "g1" });
    expect(cmd({ type: "look", id: "l2" })).toEqual({ type: "setLook", look: "l2" });
    expect(cmd({ type: "timer", id: "t1", op: "toggle" })).toEqual({ type: "timerStart", timer: "t1" });
    expect(cmd({ type: "timer", id: "t1", op: "reset" })).toEqual({ type: "timerReset", timer: "t1" });
    expect(cmd({ type: "message", id: "msg1", op: "toggle" })).toEqual({ type: "messageShow", message: "msg1" });
    expect(cmd({ type: "message", id: "msg1", op: "hide" })).toEqual({ type: "messageHide", message: "msg1" });
    expect(cmd({ type: "prop", id: "p1" })).toEqual({ type: "propToggle", prop: "p1" });
    expect(cmd({ type: "stageMessage", text: "Wrap up", op: "toggle" })).toEqual({ type: "stageMessage", text: "Wrap up" });
    expect(cmd({ type: "stageMessage", text: "", op: "show" })).toBeNull();
    expect(cmd({ type: "stageMessage", text: "x", op: "hide" })).toEqual({ type: "stageMessageClear" });
    expect(cmd({ type: "page", op: "next" })).toBeNull();
    // Playlist items: the disabled one and the header are skipped.
    expect(cmd({ type: "playlistItem", dir: "next" })).toEqual({ type: "triggerPlaylistItem", playlist: PL, item: "i3" });
    expect(cmd({ type: "playlistItem", dir: "prev" })).toBeNull();
    // Nothing named: nothing sent.
    expect(cmd({ type: "macro", id: "" })).toBeNull();
  });

  it("toggles from the live state", () => {
    const st = state({
      timers: [{ id: "t1", state: "running" }],
      layers: { ...state().layers, messages: [{ message: "msg1", name: "Parking", text: "", tokens: [], visible: true }] },
      stageMessage: { text: "Wrap up", flash: false },
    });
    const c = ctx(st);
    expect(commandFor({ type: "timer", id: "t1", op: "toggle" }, c)).toEqual({ type: "timerStop", timer: "t1" });
    expect(commandFor({ type: "message", id: "msg1", op: "toggle" }, c)).toEqual({ type: "messageHide", message: "msg1" });
    expect(commandFor({ type: "stageMessage", text: "Wrap up", op: "toggle" }, c)).toEqual({ type: "stageMessageClear" });
  });

  it("uses the open presentation and playlist when nothing is live", () => {
    const c = ctx(state(), { id: PRES, playlistItem: { playlist: PL, item: "i3" } });
    expect(commandFor({ type: "slide", index: 0 }, c)).toEqual({ type: "triggerSlide", presentation: PRES, index: 0, playlistItem: { playlist: PL, item: "i3" } });
    expect(commandFor({ type: "playlistItem", dir: "prev" }, c)).toEqual({ type: "triggerPlaylistItem", playlist: PL, item: "i1" });
    // Nothing open at all: the first item of the open playlist; no slide to go to.
    const none = ctx(state());
    expect(commandFor({ type: "playlistItem", dir: "next" }, none)).toEqual({ type: "triggerPlaylistItem", playlist: PL, item: "i1" });
    expect(commandFor({ type: "slide", index: 0 }, none)).toBeNull();
  });

  it("highlights what is on and labels the keys", () => {
    const st = state({
      activeLook: "l1",
      layers: { ...state().layers, slide: live(2, "Chorus"), props: [{ prop: "p1", name: "Logo Bug" }] },
      timers: [{ id: "t1", state: "running" }],
      cursor: { ...live(3, "Bridge") },
    });
    expect(highlightOf({ type: "look", id: "l1" }, st)).toBe("active");
    expect(highlightOf({ type: "look", id: "l2" }, st)).toBe("none");
    expect(highlightOf({ type: "prop", id: "p1" }, st)).toBe("active");
    expect(highlightOf({ type: "timer", id: "t1", op: "toggle" }, st)).toBe("active");
    expect(highlightOf({ type: "slide", index: 2 }, st)).toBe("live");
    expect(highlightOf({ type: "section", name: "Chorus" }, st)).toBe("live");
    expect(highlightOf({ type: "macro", id: "m1" }, st)).toBe("none");
    expect(highlightOf({ type: "look", id: "l1" }, null)).toBe("none");

    let c = setKey(emptyConfig(), MINI, 0, 0, { action: { type: "next" } });
    c = setKey(c, MINI, 0, 1, { action: { type: "prev" } });
    c = setKey(c, MINI, 0, 2, { action: { type: "look", id: "l1" } });
    c = setKey(c, MINI, 0, 3, { action: { type: "macro", id: "m1" } });
    c = setKey(c, MINI, 0, 4, { action: { type: "page", op: "next" }, label: "More" });
    const faces = keyFaces(MINI, deckMapping(c, MINI).pages[0]!, 0, 2, DOCS, st, (id) => (id === PRES ? SLIDES : null));
    expect(faces).toHaveLength(6);
    expect(faces[0]).toEqual({ key: 0, label: "Next", detail: "Bridge", color: null, highlight: "none" });
    expect(faces[1]!.detail).toBe("Verse 1");
    expect(faces[2]).toMatchObject({ label: "Lyrics Only", highlight: "active" });
    expect(faces[3]).toMatchObject({ label: "Walk-in", color: "#336699" });
    expect(faces[4]).toMatchObject({ label: "More", detail: "1 / 2" });
    expect(faces[5]).toEqual({ key: 5, label: "", highlight: "none" });
  });

  it("flashes the keys of actions with no state when pressed", () => {
    expect(flashes({ type: "macro", id: "m1" })).toBe(true);
    expect(flashes({ type: "next" })).toBe(true);
    expect(flashes({ type: "clearAll" })).toBe(true);
    expect(flashes({ type: "slide", index: 0 })).toBe(true);
    expect(flashes({ type: "timer", id: "t1", op: "reset" })).toBe(true);
    expect(flashes({ type: "timer", id: "t1", op: "toggle" })).toBe(false);
    expect(flashes({ type: "message", id: "x", op: "hide" })).toBe(true);
    expect(flashes({ type: "look", id: "l1" })).toBe(false);
    expect(flashes({ type: "page", op: "next" })).toBe(false);
    expect(flashes({ type: "volume", target: "master" })).toBe(false);

    const st = state({ layers: { ...state().layers, slide: live(2, "Chorus") } });
    let c = setKey(emptyConfig(), MINI, 0, 0, { action: { type: "macro", id: "m1" } });
    c = setKey(c, MINI, 0, 1, { action: { type: "slide", index: 2 } });
    c = setKey(c, MINI, 0, 2, { action: { type: "look", id: "l1" } });
    c = setKey(c, MINI, 0, 3, { action: { type: "next" } });
    const page = deckMapping(c, MINI).pages[0]!;
    const slides = () => null;
    const still = keyFaces(MINI, page, 0, 1, DOCS, st, slides);
    expect(still.map((f) => f.highlight)).toEqual(["none", "live", "none", "none", "none", "none"]);
    // Pressed just now: the macro key and next have the press flash's ring (green unless set);
    // the live slide stays red; a look (which has its own state) and an unbound key don't flash.
    const pressed = keyFaces(MINI, page, 0, 1, DOCS, st, slides, new Set([0, 1, 2, 3, 4]));
    expect(pressed.map((f) => f.highlight)).toEqual(["flash", "live", "none", "flash", "none", "none"]);
    expect(pressed.map((f) => f.ring)).toEqual(["#2fbf71", undefined, undefined, "#2fbf71", undefined, undefined]);
  });

  it("shows the Press flash setting with a Stream Deck or a MIDI controller with pad lights", () => {
    const pads = { name: "Example Pads MIDI 1", feedback: true };
    const keysOnly = { name: "Example Keys MIDI 1" };
    expect(flashShown({ decks: [], midi: [] })).toBe(false);
    expect(flashShown({ decks: [], midi: [keysOnly] })).toBe(false);
    expect(flashShown({ decks: [], midi: [keysOnly, pads] })).toBe(true);
    expect(flashShown({ decks: [MINI], midi: [] })).toBe(true);
    // The explanation follows what is plugged in.
    expect(flashHint({ decks: [], midi: [pads] })).toMatch(/^A MIDI pad's light flashes/);
    expect(flashHint({ decks: [MINI], midi: [] })).not.toContain("MIDI");
    expect(flashHint({ decks: [MINI], midi: [pads] })).toContain("a MIDI pad's light flashes too");
  });

  it("draws the press flash in the colour chosen, or not at all when off", () => {
    let c = setKey(emptyConfig(), MINI, 0, 0, { action: { type: "macro", id: "m1" } });
    c = setKey(c, MINI, 0, 1, { action: { type: "next" } });
    const page = deckMapping(c, MINI).pages[0]!;
    const pressed = new Set([0, 1]);
    const faces = (flash?: FlashColor) => keyFaces(MINI, page, 0, 1, DOCS, null, () => null, pressed, flash).slice(0, 2);
    expect(faces("blue")).toMatchObject([
      { highlight: "flash", ring: "#3b8cff" },
      { highlight: "flash", ring: "#3b8cff" },
    ]);
    expect(faces("white")[0]).toMatchObject({ highlight: "flash", ring: "#ffffff" });
    expect(faces("amber")[0]).toMatchObject({ highlight: "flash", ring: "#f5a623" });
    for (const f of faces("off")) {
      expect(f.highlight).toBe("none");
      expect(f.ring).toBeUndefined();
    }
    expect(faces()[0]).toMatchObject({ highlight: "flash", ring: "#2fbf71" });
    // Kept with this computer's mappings (an unknown value is left out: green).
    expect(readConfig(writeConfig({ ...c, flash: "amber" }))?.flash).toBe("amber");
    expect(readConfig(JSON.stringify({ ...c, flash: "purple" }))?.flash).toBeUndefined();
    expect(readConfig(writeConfig(c))?.flash).toBeUndefined();
  });

  it("names actions and notices missing documents", () => {
    expect(actionLabel({ type: "timer", id: "t1", op: "start" }, DOCS)).toBe("Start Countdown");
    expect(actionLabel({ type: "timer", id: "t1", op: "toggle" }, DOCS)).toBe("Countdown");
    expect(actionLabel({ type: "clearLayer", layer: "slide" }, DOCS)).toBe("Clear Slide");
    expect(actionLabel({ type: "slide", index: 0 }, DOCS)).toBe("Slide 1");
    expect(actionLabel({ type: "page", op: "go", page: 2 }, DOCS)).toBe("Page 3");
    expect(actionLabel({ type: "macro", id: "gone" }, DOCS)).toBe("Macro");
    expect(actionMissing({ type: "macro", id: "gone" }, DOCS)).toBe(true);
    expect(actionMissing({ type: "macro", id: "m1" }, DOCS)).toBe(false);
    expect(actionMissing({ type: "next" }, DOCS)).toBe(false);
    expect(newAction("look", DOCS)).toEqual({ type: "look", id: "l1" });
    expect(newAction("timer", DOCS)).toEqual({ type: "timer", id: "t1", op: "toggle" });
    expect(hexColor({ r: 1, g: 0.5, b: 0 })).toBe("#ff8000");
    expect(hexColor(undefined)).toBeNull();
  });
});
