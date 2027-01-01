import { describe, expect, it } from "vitest";
import { learnCmd, noiseCmd, noiseHelp, readNoise } from "./noise";

describe("noise suppression", () => {
  it("reads a strip's kind, amount and room", () => {
    const desk = { strips: [{ kind: "channel", index: 3, learned: true, learning: false }, { kind: "stream", index: 1, learned: false, learning: true }] };
    expect(readNoise(desk, { kind: "channel", index: 3 }, { denoise: true, denoise_kind: "low_delay", denoise_amount: 70 })).toEqual({ on: true, kind: "low_delay", amount: 70, learned: true, learning: false });
    expect(readNoise(desk, { kind: "stream", index: 1 }, {})).toEqual({ on: false, kind: "speech", amount: 100, learned: false, learning: true });
    // Without the strip's own word: by the room kept in its settings.
    expect(readNoise({}, { kind: "main", index: 1 }, { denoise_print: "0a1b" }).learned).toBe(true);
    expect(readNoise(null, { kind: "main", index: 1 }, { denoise_print: "" }).learned).toBe(false);
  });

  it("addresses a channel and each kind of bus", () => {
    expect(noiseCmd({ kind: "channel", index: 5 }, { denoise_kind: "low_delay" })).toEqual({ cmd: "channel", body: { n: 5, denoise_kind: "low_delay" } });
    expect(noiseCmd({ kind: "matrix", index: 2 }, { denoise: true })).toEqual({ cmd: "matrix", body: { matrix: 2, denoise: true } });
    expect(learnCmd({ kind: "channel", index: 5 }, "start")).toEqual({ cmd: "denoise_learn", body: { channel: 5, step: "start" } });
    expect(learnCmd({ kind: "stream", index: 1 }, "stop")).toEqual({ cmd: "denoise_learn", body: { bus: "stream", step: "stop" } });
    expect(learnCmd({ kind: "aux", index: 4 }, "clear")).toEqual({ cmd: "denoise_learn", body: { bus: 4, step: "clear" } });
    expect(learnCmd({ kind: "fx", index: 1 }, "clear")).toEqual({ cmd: "denoise_learn", body: { fx: 1, step: "clear" } });
  });

  it("says what gets later", () => {
    expect(noiseHelp("speech", "channel")).toContain("Adds 20 ms; the other channels are delayed alike.");
    expect(noiseHelp("low_delay", "aux")).toContain("Only this mix is about 5 ms later.");
    expect(noiseHelp("low_delay", "stream")).toContain("leaves the room as it is");
  });
});
