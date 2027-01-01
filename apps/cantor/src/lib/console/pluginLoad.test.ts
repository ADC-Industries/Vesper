import { describe, expect, it } from "vitest";
import { readDesk } from "./desk";
import { heaviest, loadOf, loadTitle, pctText, pluginLoads, totalLoad } from "./pluginLoad";

// 48 samples at 48 kHz: 1000 µs a block, so 10 µs is 1%.
const desk = (strips: unknown) => ({
  block: 48,
  rate: 48000,
  plugins_load_pct: 52.5,
  plugins: { strips },
  settings: { channels: [{ name: "Lead vocal" }, { name: "Keys" }], fx: [{ name: "Hall" }] },
});
const list = [
  { strip: "channel 1", late_blocks: 0, plugins: [
    { index: 0, name: "Example Comp", block_us: 45, block_worst_us: 210, over_share: 0 },
    { index: 1, name: "Example Tuner", block_us: 420, block_worst_us: 900, over_share: 3 },
  ] },
  { strip: "fx 1", plugins: [{ key: "vst3:example", block_us: 60 }] },
];

describe("what the plugins cost", () => {
  it("reads each one's share of a block", () => {
    const loads = pluginLoads(desk(list));
    expect(loads.map((l) => [l.strip, l.index, l.name, l.pct, l.worstPct, l.heavy])).toEqual([
      ["channel 1", 0, "Example Comp", 4.5, 21, false],
      ["channel 1", 1, "Example Tuner", 42, 90, true],
      ["fx 1", 0, "vst3:example", 6, null, false],
    ]);
    expect(loadOf(loads, { channel: 1 }, 1)?.name).toBe("Example Tuner");
    expect(loadOf(loads, { fx: 1 }, 0)?.pct).toBe(6);
    expect(loadOf(loads, { channel: 2 }, 0)).toBeUndefined();
    expect(totalLoad(desk(list))).toBe(52.5);
  });

  it("takes strips by name too, and nothing it can't read", () => {
    const byName = { "channel 1": list[0], "fx 1": [{ name: "Example Hall", block_us: 60 }] };
    expect(pluginLoads(desk(byName)).map((l) => l.strip)).toEqual(["channel 1", "channel 1", "fx 1"]);
    for (const bad of [null, undefined, 3, [null, { strip: "channel 1" }, { plugins: [{ block_us: 1 }] }, { strip: "fx 1", plugins: [{ name: "x" }] }]]) {
      expect(pluginLoads(desk(bad))).toEqual([]);
    }
    expect(pluginLoads(null)).toEqual([]);
    expect(pluginLoads({ plugins: { strips: list } })).toEqual([]);
    expect(totalLoad({ plugins_load_pct: null })).toBeNull();
  });

  it("lists the heaviest by the strip's name", () => {
    const d = desk(list);
    const top = heaviest(pluginLoads(d), readDesk(d), 2);
    expect(top.map((l) => [l.where, l.name])).toEqual([
      ["Channel 1 (Lead vocal)", "Example Tuner"],
      ["FX 1 (Hall)", "vst3:example"],
    ]);
    // One that isn't run (bypassed, asleep) takes nothing: not listed.
    expect(heaviest(pluginLoads(desk([{ strip: "main", plugins: [{ name: "Off", block_us: 0 }] }])), null)).toEqual([]);
  });

  it("puts it in words", () => {
    expect([pctText(42.4), pctText(4.56), pctText(0.04), pctText(0)]).toEqual(["42%", "4.6%", "under 0.1%", "0%"]);
    const [comp, tuner] = pluginLoads(desk(list));
    expect(loadTitle(comp!)).toBe("Takes 4.5% of the time the desk has for each block of sound, up to 21% in the last seconds.");
    expect(loadTitle(tuner!)).toBe("Takes 42% of the time the desk has for each block of sound, up to 90% in the last seconds, too much 3 times.");
  });
});
