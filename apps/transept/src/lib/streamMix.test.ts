import { describe, expect, it, vi } from "vitest";
import type { TranseptSoundSource } from "$protocol";
import {
  CANTOR_VERTICAL_BUS,
  MAX_DB,
  MIN_DB,
  canTapMore,
  dbText,
  dbToPos,
  deskBusName,
  deskBusOptions,
  limiterWith,
  meterHeight,
  meterZone,
  posToDb,
  soloText,
  sourceChoices,
  sourceName,
  throttle,
  toggledSources,
} from "./streamMix";

const src = (id: string, kind: TranseptSoundSource["kind"], extra: Partial<TranseptSoundSource> = {}): TranseptSoundSource => ({
  id,
  kind,
  firstChannel: 0,
  levelDb: 0,
  muted: false,
  solo: false,
  ...extra,
});

const named = {
  cameras: [{ id: "c1", name: "Wide" }],
  inputs: [
    { id: "i1", name: "Band feed", source: { kind: "network" as const, source: "DESK (Mix)" } },
    { id: "i2", name: "Logo", source: { kind: "colour" as const, colour: "#000000" } },
  ],
};

describe("fader travel", () => {
  it("puts 0 dB where the design does and round-trips", () => {
    expect(dbToPos(0)).toBe(80);
    expect(dbToPos(-10)).toBe(58);
    expect(dbToPos(MIN_DB)).toBe(0);
    expect(dbToPos(-200)).toBe(0);
    expect(dbToPos(40)).toBe(100);
    expect(dbToPos(Number.NaN)).toBe(0);
    for (const db of [-30, -20, -12.5, -6, -1, 3, 5, MAX_DB]) expect(posToDb(dbToPos(db))).toBeCloseTo(db, 1);
  });

  it("snaps near 0 dB and ends at the floor", () => {
    expect(posToDb(80.3)).toBe(0);
    expect(posToDb(0)).toBe(MIN_DB);
    expect(posToDb(-5)).toBe(MIN_DB);
    expect(posToDb(120)).toBe(MAX_DB);
  });

  it("writes levels for people", () => {
    expect(dbText(0)).toBe("0 dB");
    expect(dbText(-6)).toBe("−6.0 dB");
    expect(dbText(3.25)).toBe("+3.3 dB");
    expect(dbText(MIN_DB)).toBe("−∞");
  });
});

describe("meters", () => {
  it("scale like the fader and colour by peak", () => {
    expect(meterHeight(undefined)).toBe(0);
    expect(meterHeight(0)).toBe(80);
    expect(meterHeight(-60)).toBe(0);
    expect(meterZone(-20)).toBe("ok");
    expect(meterZone(-6)).toBe("hot");
    expect(meterZone(-1)).toBe("clip");
    expect(meterZone(undefined)).toBe("ok");
  });
});

describe("sources", () => {
  it("are named from the status", () => {
    expect(sourceName(src("vesper", "vesper"), named)).toBe("Vesper");
    expect(sourceName(src("camera:c1", "camera", { target: "c1" }), named)).toBe("Wide");
    expect(sourceName(src("camera:gone", "camera", { target: "gone" }), named)).toBe("Removed camera");
    expect(sourceName(src("card", "card"), named)).toBe("Sound card");
    expect(sourceName(src("card", "card", { device: "hw:CARD=Desk,DEV=0" }), named)).toBe("Sound card");
  });

  it("say who is soloed", () => {
    expect(soloText([src("vesper", "vesper")], named)).toBeNull();
    expect(soloText([src("vesper", "vesper", { solo: true })], named)).toBe("Vesper soloed");
    expect(soloText([src("vesper", "vesper", { solo: true }), src("camera:c1", "camera", { target: "c1", solo: true })], named)).toBe("2 soloed");
  });

  it("offer Vesper, the cameras and the network inputs", () => {
    const keys = sourceChoices(named).map((c) => c.key);
    expect(keys).toEqual(["vesper", "camera:c1", "input:i1"]);
  });

  it("are turned on and off in place, the card with its settings", () => {
    const cur = [src("vesper", "vesper"), src("camera:c1", "camera", { target: "c1" })];
    expect(toggledSources(cur, { key: "vesper", kind: "vesper" }, false)).toEqual([{ kind: "camera", target: "c1", firstChannel: 0 }]);
    expect(toggledSources(cur, { key: "input:i1", kind: "input", target: "i1" }, true)).toEqual([
      { kind: "vesper", firstChannel: 0 },
      { kind: "camera", target: "c1", firstChannel: 0 },
      { kind: "input", target: "i1", firstChannel: 0 },
    ]);
    const withCard = [src("card", "card", { device: "a" }), ...cur];
    // The card's device changed: back in its place with the new settings.
    expect(toggledSources(withCard, { key: "card", kind: "card" }, true, { device: "b", firstChannel: 2 })[0]).toEqual({ kind: "card", device: "b", firstChannel: 2 });
  });

  it("carry the sound of at most 7 cameras and inputs", () => {
    const seven = Array.from({ length: 7 }, (_, k) => src(`camera:${k}`, "camera", { target: String(k) }));
    expect(canTapMore(seven.slice(0, 6))).toBe(true);
    expect(canTapMore(seven)).toBe(false);
  });
});

describe("throttle", () => {
  it("sends at most once per period and ends on the newest value", () => {
    vi.useFakeTimers();
    let now = 0;
    const sent: number[] = [];
    const t = throttle<number>(100, (v) => sent.push(v), () => now);
    t.push(1);
    t.push(2);
    t.push(3);
    expect(sent).toEqual([1]);
    now = 100;
    vi.advanceTimersByTime(100);
    expect(sent).toEqual([1, 3]);
    t.push(4);
    t.flush();
    expect(sent).toEqual([1, 3, 4]);
    t.flush();
    expect(sent).toEqual([1, 3, 4]);
    vi.useRealTimers();
  });
});

describe("Cantor's desk buses", () => {
  it("names desk buses for people", () => {
    expect(deskBusName("stream")).toBe("Stream bus");
    expect(deskBusName("main")).toBe("Main");
    expect(deskBusName("matrix:2")).toBe("Matrix 2");
    expect(deskBusName("group:3")).toBe("Group 3");
    expect(deskBusName("aux:12")).toBe("Aux 12");
    expect(deskBusName("odd")).toBe("odd");
  });

  it("offers the matrix mixes first, then main, the groups and the auxes", () => {
    const o = deskBusOptions();
    expect(o).toHaveLength(8 + 1 + 8 + 16);
    expect(o[0]).toEqual({ value: CANTOR_VERTICAL_BUS, label: "Matrix 1" });
    expect(o[8]!.value).toBe("main");
    expect(o.at(-1)!.value).toBe("aux:16");
    expect(o.some((b) => b.value === "stream")).toBe(false);
  });

  it("changes one part of the output limiter, its ceiling in range", () => {
    const off = { on: false, ceilingDb: -1 };
    expect(limiterWith(off, { on: true })).toEqual({ on: true, ceilingDb: -1 });
    expect(limiterWith(off, { ceilingDb: -3.04 })).toEqual({ on: false, ceilingDb: -3 });
    expect(limiterWith(off, { ceilingDb: 9 }).ceilingDb).toBe(0);
    expect(limiterWith(off, { ceilingDb: -90 }).ceilingDb).toBe(-24);
  });
});
