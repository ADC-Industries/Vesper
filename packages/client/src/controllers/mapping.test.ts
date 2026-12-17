import { describe, expect, it } from "vitest";
import { flashHint, midiLightKey, midiRelease, midiTrigger, pageLabel, readConfig, setKey, type DeckInfo } from "./mapping";

const DECK: DeckInfo = { id: "0080-T1", model: "Stream Deck MK.2", productId: 0x80, serial: "T1", cols: 5, rows: 3, buttons: 0, keyPx: 72 };

describe("controllers core", () => {
  it("a press, a fader and a release from MIDI messages", () => {
    expect(midiTrigger(false, { kind: "noteOn", channel: 1, number: 36, value: 90 }, undefined)).toEqual({ press: true });
    expect(midiTrigger(false, { kind: "cc", channel: 1, number: 20, value: 127 }, 0)).toEqual({ press: true });
    expect(midiTrigger(false, { kind: "cc", channel: 1, number: 20, value: 127 }, 100)).toBeNull();
    expect(midiTrigger(true, { kind: "cc", channel: 1, number: 7, value: 127 }, 0)).toEqual({ fader: 1 });
    expect(midiTrigger(true, { kind: "noteOn", channel: 1, number: 36, value: 90 }, undefined)).toBeNull();
    expect(midiRelease({ kind: "noteOff", channel: 1, number: 36, value: 0 }, undefined)).toBe(true);
    expect(midiRelease({ kind: "noteOn", channel: 1, number: 36, value: 0 }, undefined)).toBe(true);
    expect(midiRelease({ kind: "noteOn", channel: 1, number: 36, value: 64 }, undefined)).toBe(false);
    expect(midiRelease({ kind: "cc", channel: 1, number: 20, value: 0 }, 127)).toBe(true);
    expect(midiRelease({ kind: "cc", channel: 1, number: 20, value: 0 }, 0)).toBe(false);
    expect(midiRelease({ kind: "program", channel: 1, number: 3 }, undefined)).toBe(false);
  });

  it("an app's own action types only are read back", () => {
    const c = setKey({ version: 1, decks: {}, midi: [] }, DECK, 0, 4, { action: { type: "cut" } });
    const text = JSON.stringify(setKey(c, DECK, 0, 5, { action: { type: "next" } }));
    expect(readConfig(text, new Set(["cut"]))!.decks[DECK.id]!.pages[0]).toEqual({ "4": { action: { type: "cut" } } });
    expect(readConfig(text, new Set(["next"]))!.decks[DECK.id]!.pages[0]).toEqual({ "5": { action: { type: "next" } } });
  });

  it("page labels, pad light keys and the press flash's hint with the app's examples", () => {
    expect(pageLabel({ op: "go", page: 2 })).toBe("Page 3");
    expect(pageLabel({ op: "prev" })).toBe("Previous Page");
    expect(midiLightKey({ port: "Pads", kind: "note", channel: 1, number: 36 })).toBe("midi|Pads|note|1|36");
    expect(flashHint({ decks: [DECK], midi: [] }, "cut, a preset…")).toContain("(cut, a preset…)");
  });
});
