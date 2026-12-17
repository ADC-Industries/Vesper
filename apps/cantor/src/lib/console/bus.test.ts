import { describe, expect, it } from "vitest";
import {
  GEQ_BANDS,
  MATRIX_ORDER,
  alwaysMetered,
  canMeter,
  loudnessCmd,
  loudnessResetCmd,
  lufsText,
  busDragCmd,
  busEqPoints,
  busTogglePointCmd,
  editorBuses,
  geqBandCmd,
  geqGainOfY,
  geqLabel,
  geqOnCmd,
  geqPath,
  geqResponseDb,
  geqStep,
  geqYOfGain,
  hasGeq,
  heldSources,
  matrixSourceCmd,
  matrixSummary,
  readBus,
  readSources,
  sourceCode,
  sourceLevel,
  sourceName,
  sourceOfName,
  stepBus,
} from "./bus";
import { levelsOf } from "./meters";
import { OFF_DB } from "./law";

const band = (shape: string, freq: number, gain = 0) => ({ on: true, shape, freq, gain, q: 0.707 });
const flat = () => [band("low_shelf", 100), band("peak", 250), band("peak", 500), band("peak", 1000), band("peak", 2500), band("peak", 4000), band("peak", 6000), band("high_shelf", 10000)];
const bus = (name: string, extra: Record<string, unknown> = {}) => ({ name, color: "", eq_on: true, eq: flat(), mute: false, fader: 0, ...extra });
const src = (on: boolean, level: number) => ({ on, level, pre: null, pan: null });

function desk() {
  return {
    settings: {
      main: bus("Main", { geq: { on: true, gains: Array.from({ length: 31 }, (_, k) => (k === 20 ? -6 : k === 3 ? 40 : 0)) }, comp: { on: true, threshold: -12 }, limiter: { on: true, ceiling: -2 } }),
      aux: [bus("Wedge DS", { pre: true, stereo: false }), bus("", { loudness: true })],
      groups: [bus("Drums", { geq: { on: true, gains: [] } })],
      matrix: [bus("Lobby", { sources: [src(true, -3), src(false, 0), src(true, -6)] }), bus("Cry room")],
      fx: [bus("Verb")],
      stream: bus("Stream"),
      monitor: bus("Headphones", { fader: -8 }),
    },
  };
}

describe("reading a bus", () => {
  it("reads its settings, a missing one as the default", () => {
    const m = readBus(desk(), "main", 1)!;
    expect(m.name).toBe("Main");
    expect(m.comp.on).toBe(true);
    expect(m.comp.threshold).toBe(-12);
    expect(m.comp.ratio).toBe(3);
    expect(m.limiter).toEqual({ on: true, ceiling: -2, release: 50 });
    expect(m.eq).toHaveLength(8);
    // The graphic EQ: 31 bands, each within ±15 dB.
    expect(m.geq!.on).toBe(true);
    expect(m.geq!.gains).toHaveLength(31);
    expect(m.geq!.gains[20]).toBe(-6);
    expect(m.geq!.gains[3]).toBe(15);
    expect(readBus(desk(), "aux", 2)!.name).toBe("Aux 2");
    expect(readBus(desk(), "aux", 1)!.pre).toBe(true);
    expect(readBus(desk(), "headphones", 1)!.fader).toBe(-8);
    expect(readBus(desk(), "aux", 3)).toBeNull();
    expect(readBus(null, "main", 1)).toBeNull();
  });

  it("gives a graphic EQ only to the main, aux, matrix and headphone buses", () => {
    expect(["main", "aux", "matrix", "headphones"].every((k) => hasGeq(k as never))).toBe(true);
    expect(["group", "fx", "stream"].some((k) => hasGeq(k as never))).toBe(false);
    // A group the desk sends a `geq` for still has none here.
    expect(readBus(desk(), "group", 1)!.geq).toBeNull();
    expect(readBus(desk(), "matrix", 2)!.geq).toEqual({ on: false, gains: Array(31).fill(0) });
  });

  it("lists a matrix's sources in the engine's order, every one", () => {
    expect(MATRIX_ORDER).toHaveLength(33);
    expect(MATRIX_ORDER[0]).toEqual({ kind: "main", index: 1 });
    expect(MATRIX_ORDER[16]).toEqual({ kind: "aux", index: 16 });
    expect(MATRIX_ORDER[17]).toEqual({ kind: "group", index: 1 });
    expect(MATRIX_ORDER[32]).toEqual({ kind: "fx", index: 8 });
    const s = readBus(desk(), "matrix", 1)!.sources;
    expect(s).toHaveLength(33);
    expect(s[0]).toEqual({ i: 0, kind: "main", index: 1, on: true, level: -3 });
    expect(s[2]).toEqual({ i: 2, kind: "aux", index: 2, on: true, level: -6 });
    expect(s[30]!.on).toBe(false);
    expect(readBus(desk(), "aux", 1)!.sources).toEqual([]);
    // Saved names put a source in its place by name.
    const named = readSources({ sources: [src(true, -1), src(true, -2)], source_names: ["group 2", "fx 1"] });
    expect(named[0]).toMatchObject({ kind: "group", index: 2, level: -1 });
    expect(named[1]).toMatchObject({ kind: "fx", index: 1, level: -2 });
    expect(sourceOfName("aux 3")).toEqual({ kind: "aux", index: 3 });
    expect(sourceOfName("Main")).toEqual({ kind: "main", index: 1 });
    expect(sourceOfName("bus 2")).toBeNull();
    expect(heldSources(desk(), 1)).toBe(3);
    expect(heldSources(desk(), 2)).toBe(0);
  });
});

describe("the bus editor's commands", () => {
  it("addresses each kind of bus", () => {
    expect(geqBandCmd("main", 1, 2, 3.3)).toEqual({ cmd: "bus", body: { bus: "main", geq: { gains: [null, null, 3.5] } } });
    expect(geqBandCmd("aux", 4, 0, -20)).toEqual({ cmd: "bus", body: { bus: 4, geq: { gains: [-15] } } });
    expect(geqBandCmd("headphones", 1, 0, 1)).toEqual({ cmd: "bus", body: { bus: "headphones", geq: { gains: [1] } } });
    expect(geqOnCmd("matrix", 2, false)).toEqual({ cmd: "matrix", body: { matrix: 2, geq: { on: false } } });
  });

  it("drags and switches a bus's EQ bands (a bus has no cuts)", () => {
    const b = readBus(desk(), "aux", 1)!;
    const pts = busEqPoints(b);
    expect(pts.map((p) => p.id)).toEqual(["b1", "b2", "b3", "b4", "b5", "b6"]);
    const c = busDragCmd("aux", 1, { band: 3 }, 0.5, 0.5);
    expect(c.cmd).toBe("bus");
    const body = c.body as { bus: number; eq: unknown[] };
    expect(body.bus).toBe(1);
    expect(body.eq.slice(0, 3)).toEqual([null, null, null]);
    expect(body.eq[3]).toMatchObject({ gain: 0 });
    expect((body.eq[3] as { freq: number }).freq).toBeGreaterThan(500);
    expect(busTogglePointCmd("group", 2, b.eq, { band: 0 })).toEqual({ cmd: "group", body: { group: 2, eq: [{ on: false }] } });
  });

  it("sets a matrix's source by place, or the whole list when the desk holds fewer", () => {
    const s = readBus(desk(), "matrix", 1)!.sources;
    expect(matrixSourceCmd(1, s, s[2]!, { level: -9 }, 3)).toEqual({ cmd: "matrix", body: { matrix: 1, sources: [null, null, { level: -9 }] } });
    const whole = matrixSourceCmd(1, s, s[20]!, { on: true, level: -4 }, 3);
    const list = (whole.body as { sources: { on: boolean; level: number }[] }).sources;
    expect(list).toHaveLength(33);
    expect(list[0]).toEqual({ on: true, level: -3 });
    expect(list[20]).toEqual({ on: true, level: -4 });
    expect(list[21]).toEqual({ on: false, level: 0 });
    expect(sourceLevel(-6)).toEqual({ on: true, level: -6 });
    expect(sourceLevel(OFF_DB)).toEqual({ on: false, level: OFF_DB });
  });
});

describe("the graphic EQ", () => {
  it("steps by half a dB within ±15", () => {
    expect(geqStep(3.3)).toBe(3.5);
    expect(geqStep(-99)).toBe(-15);
    expect(geqStep(16)).toBe(15);
    expect(geqGainOfY(0)).toBe(15);
    expect(geqGainOfY(0.5)).toBe(0);
    expect(geqGainOfY(1)).toBe(-15);
    expect(geqYOfGain(15)).toBe(0);
    expect(geqYOfGain(-7.5)).toBe(0.75);
    expect(GEQ_BANDS).toHaveLength(31);
    expect(geqLabel(31.5)).toBe("31.5");
    expect(geqLabel(1000)).toBe("1k");
    expect(geqLabel(12500)).toBe("12.5k");
  });

  it("draws its response: flat while off, a cut at its band", () => {
    const g = { on: true, gains: GEQ_BANDS.map((f) => (f === 2000 ? -6 : 0)) };
    expect(geqResponseDb(g, 2000)).toBeCloseTo(-6, 0);
    expect(Math.abs(geqResponseDb(g, 200))).toBeLessThan(0.3);
    expect(geqResponseDb({ ...g, on: false }, 2000)).toBe(0);
    const off = geqPath({ on: false, gains: g.gains });
    expect(off.startsWith("M0 100")).toBe(true);
    expect(new Set(off.match(/ \d+(?= |$)/g)).size).toBe(1);
  });
});

describe("words and stepping", () => {
  const names = { main: "Main", aux: ["Wedge DS"], groups: ["Drums"], fx: ["Verb"] };

  it("names the sources and sums a matrix up", () => {
    expect(sourceName({ kind: "aux", index: 1 }, names)).toBe("Wedge DS");
    expect(sourceName({ kind: "aux", index: 5 }, names)).toBe("Aux 5");
    expect(sourceCode({ kind: "fx", index: 2 })).toBe("FX2");
    expect(sourceCode({ kind: "main", index: 1 })).toBe("LR");
    const s = readBus(desk(), "matrix", 1)!.sources;
    expect(matrixSummary(s, names)).toBe("Main −3 dB, Aux 2 −6 dB");
    expect(matrixSummary(readBus(desk(), "matrix", 2)!.sources, names)).toBe("Nothing");
  });

  it("steps through every bus, wrapping round", () => {
    const list = editorBuses({ aux: [1, 2], groups: [1], fx: [1], matrix: [1, 2] });
    expect(list.map((b) => `${b.kind}${b.index}`)).toEqual(["main1", "stream1", "aux1", "aux2", "group1", "fx1", "matrix1", "matrix2", "headphones1"]);
    expect(stepBus(list, "main", 1, -1)).toEqual({ kind: "headphones", index: 1 });
    expect(stepBus(list, "headphones", 1, 1)).toEqual({ kind: "main", index: 1 });
    expect(stepBus(list, "aux", 2, 1)).toEqual({ kind: "group", index: 1 });
    expect(stepBus([], "main", 1, 1)).toBeNull();
  });

  it("reads the buses' gain reduction from the meters", () => {
    const m = levelsOf([{ name: "bus_gr", cols: 2, values: [3, 1, null, -5, 0, 0] }]);
    expect(m.get("busgr:0")).toBe(3);
    expect(m.get("busgr:1")).toBe(5);
    expect(m.get("busgr:2")).toBe(0);
  });
});

describe("loudness per bus", () => {
  it("reads whether a bus is metered: main and the stream bus always, another once its loudness is on", () => {
    expect(readBus(desk(), "main", 1)!.loudness).toBe(true);
    expect(readBus(desk(), "stream", 1)!.loudness).toBe(true);
    expect(readBus(desk(), "aux", 1)!.loudness).toBe(false);
    expect(readBus(desk(), "aux", 2)!.loudness).toBe(true);
    expect(readBus(desk(), "fx", 1)!.loudness).toBe(false);
    expect(readBus(desk(), "headphones", 1)!.loudness).toBe(false);
  });

  it("offers the switch on the auxes, groups, matrix mixes and FX returns", () => {
    expect((["aux", "group", "matrix", "fx", "headphones"] as const).every(canMeter)).toBe(true);
    expect((["main", "stream"] as const).some(canMeter)).toBe(false);
    expect(alwaysMetered("main") && alwaysMetered("stream") && !alwaysMetered("aux")).toBe(true);
  });

  it("switches it with the bus's own command, and resets with the desk's one reset", () => {
    expect(loudnessCmd("aux", 3, true)).toEqual({ cmd: "bus", body: { bus: 3, loudness: true } });
    expect(loudnessCmd("group", 2, false)).toEqual({ cmd: "group", body: { group: 2, loudness: false } });
    expect(loudnessCmd("matrix", 1, true)).toEqual({ cmd: "matrix", body: { matrix: 1, loudness: true } });
    expect(loudnessCmd("fx", 4, true)).toEqual({ cmd: "fx", body: { fx: 4, loudness: true } });
    expect(loudnessCmd("headphones", 1, true)).toEqual({ cmd: "bus", body: { bus: "headphones", loudness: true } });
    expect(loudnessResetCmd()).toEqual({ cmd: "loudness_reset", body: {} });
  });

  it("says a reading in words", () => {
    expect(lufsText(-23.04)).toBe("−23.0");
    expect(lufsText(-Infinity)).toBe("—");
    expect(lufsText(-120)).toBe("—");
  });
});
