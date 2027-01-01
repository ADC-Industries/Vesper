import { describe, expect, it } from "vitest";
import {
  AUX_SEND_FLOOR,
  EFFECT_PARAMS,
  activeFx,
  auxSendCmd,
  auxSendFlip,
  auxSendLevel,
  auxTargets,
  readAuxSends,
  addTap,
  bpmText,
  effectCmd,
  formatOf,
  fxMode,
  fxModes,
  fxReturnTo,
  fxSendCmd,
  WET_HINT,
  insertCmd,
  isMixParam,
  lateText,
  modeCmds,
  moveOp,
  paramsQuery,
  pluginSetCmd,
  readChannelFx,
  readEffect,
  readFxBus,
  readFxBuses,
  readInserts,
  readParams,
  readPlugins,
  tapTempo,
  toMainCmd,
} from "./fx";
import { LATE_HOLD_MS, LATE_WRAP, Meters, busPlace, lateNow, levelsOf, trackLate } from "./meters";

const fxBus = (name: string, effect: unknown, extra: Record<string, unknown> = {}) => ({ name, fader: -6, mute: false, effect, inserts: [], ...extra });
const desk = {
  settings: {
    channels: [
      { name: "Lead", fx_sends: [{ on: true, level: -14 }, { on: false, level: -144, tap: "pre_eq" }], denoise: true, deesser: { on: true, freq: 7000, threshold: -28, range: 8, split: false }, limiter: { on: false }, inserts: [{ key: "clap:/p/Tidy.clap#com.example.tidy", name: "Tidy", bypass: true }], insert_point: "pre", link: true },
      { name: "Lead R", fx_sends: [] },
    ],
    fx: [
      fxBus("Vocal reverb", { kind: "reverb", size: 0.7, damping: 0.4, predelay: 30, width: 1 }),
      fxBus("Delay", { kind: "delay", time: 500, feedback: 0.4, tone: 6000, pingpong: true }),
      fxBus("", { kind: "none" }),
      fxBus("Plug", { kind: "none" }, { inserts: [{ key: "vst3:/v/Space.vst3#ABC", name: "", bypass: false }] }),
    ],
    matrix: [
      { sources: Array.from({ length: 33 }, (_, i) => ({ on: i === 25, level: -6 })) },
      { sources: [], source_names: ["main", "fx 2"] },
      { sources: Array.from({ length: 33 }, (_, i) => ({ on: i === 26, level: -144 })) },
    ],
  },
};

describe("FX buses", () => {
  it("reads each bus's effect, plugins and mode", () => {
    const b1 = readFxBus(desk, 1)!;
    expect(b1.mode).toBe("reverb");
    expect(b1.effect.size).toBe(0.7);
    expect(b1.effect.predelay).toBe(30);
    expect(readFxBus(desk, 2)!.effect.pingpong).toBe(true);
    const b3 = readFxBus(desk, 3)!;
    expect(b3.name).toBe("FX 3");
    expect(b3.mode).toBe("off");
    const b4 = readFxBus(desk, 4)!;
    expect(b4.mode).toBe("plugin");
    expect(b4.inserts[0]).toEqual({ key: "vst3:/v/Space.vst3#ABC", name: "Space", bypass: false, format: "VST3" });
    expect(readFxBus(desk, 9)).toBeNull();
    expect(readFxBus(null, 1)).toBeNull();
    expect(readFxBuses(desk).map((b) => b.mode)).toEqual(["reverb", "delay", "off", "plugin"]);
    expect(activeFx(readFxBuses(desk)).map((b) => b.index)).toEqual([1, 2, 4]);
  });

  it("reads an odd effect defensively", () => {
    const e = readEffect({ kind: "flanger", time: "x" });
    expect(e.kind).toBe("none");
    expect(e.time).toBe(375);
    expect(fxMode({ kind: "chorus" }, [{}])).toBe("chorus");
    expect(fxMode({ kind: "none" }, [])).toBe("off");
  });

  it("offers Plugin only where the server lists plugins or the bus runs one", () => {
    expect(fxModes(false, "reverb").map((m) => m.id)).toEqual(["off", "reverb", "delay", "chorus"]);
    expect(fxModes(true, "off").map((m) => m.id)).toContain("plugin");
    expect(fxModes(false, "plugin").map((m) => m.id)).toContain("plugin");
  });

  it("keeps each control in the engine's range", () => {
    for (const list of Object.values(EFFECT_PARAMS)) for (const p of list) expect(p.reset).toBeGreaterThanOrEqual(p.min), expect(p.reset).toBeLessThanOrEqual(p.max);
    const delay = Object.fromEntries(EFFECT_PARAMS.delay.map((p) => [p.field, p]));
    expect([delay.time!.min, delay.time!.max]).toEqual([1, 2000]);
    expect(delay.feedback!.max).toBe(0.95);
  });

  it("knows where a return is heard: main, and the matrices taking it", () => {
    expect(fxReturnTo(desk, 1)).toEqual({ main: true, matrices: [1] });
    // Matrix 2 names its sources: "fx 2" is its second, and off there; matrix 3's FX 2 is at −∞.
    expect(fxReturnTo(desk, 2).matrices).toEqual([]);
    expect(fxReturnTo(desk, 5).matrices).toEqual([]);
  });

  it("builds the effect and mode commands", () => {
    expect(effectCmd(2, { time: 250 })).toEqual({ cmd: "fx", body: { fx: 2, effect: { time: 250 } } });
    expect(modeCmds(3, "chorus", [])).toEqual([{ cmd: "fx", body: { fx: 3, effect: { kind: "chorus" } } }]);
    expect(modeCmds(4, "plugin", [{}])).toEqual([{ cmd: "fx", body: { fx: 4, effect: { kind: "none" } } }]);
    // Off takes the plugins away too, last first.
    expect(modeCmds(4, "off", [{}, {}])).toEqual([
      { cmd: "fx", body: { fx: 4, effect: { kind: "none" } } },
      { cmd: "insert", body: { fx: 4, op: "remove", index: 1 } },
      { cmd: "insert", body: { fx: 4, op: "remove", index: 0 } },
    ]);
  });
});

describe("a channel's effects", () => {
  it("reads its sends (8, with tap points), inserts and plugins", () => {
    const f = readChannelFx(desk, 1)!;
    expect(f.sends).toHaveLength(8);
    expect(f.sends[0]).toEqual({ on: true, level: -14, tap: "post_fader", pan: null });
    expect(f.sends[1]!.tap).toBe("pre_eq");
    expect(f.noise).toEqual({ on: true, kind: "speech", amount: 100, learned: false, learning: false });
    expect(f.deesser).toEqual({ on: true, freq: 7000, threshold: -28, range: 8, split: false });
    expect(f.limiter).toEqual({ on: false, ceiling: -1, release: 50 });
    expect(f.insertPoint).toBe("pre");
    expect(f.inserts[0]!.bypass).toBe(true);
    expect(f.inserts[0]!.format).toBe("CLAP");
    expect(f.pluginChannel).toBe(1);
    expect(readChannelFx(desk, 3)).toBeNull();
  });

  it("shows a pair's second channel its first's plugins", () => {
    const f = readChannelFx(desk, 2)!;
    expect(f.pairSecond).toBe(true);
    expect(f.pluginChannel).toBe(1);
    expect(f.inserts.map((p) => p.name)).toEqual(["Tidy"]);
  });

  it("sends one FX send's change only", () => {
    expect(fxSendCmd(5, 3, { on: true, level: -10 })).toEqual({ cmd: "channel", body: { n: 5, fx_sends: [null, null, { on: true, level: -10 }] } });
    expect(fxSendCmd(5, 1, { tap: "pre_fader" })).toEqual({ cmd: "channel", body: { n: 5, fx_sends: [{ tap: "pre_fader" }] } });
  });
});

describe("plugins", () => {
  it("builds the chain's commands for a channel and an FX bus", () => {
    expect(insertCmd({ channel: 3 }, { op: "add", key: "clap:/a#b" })).toEqual({ cmd: "insert", body: { channel: 3, op: "add", key: "clap:/a#b" } });
    expect(insertCmd({ fx: 2 }, { op: "bypass", index: 0, on: true })).toEqual({ cmd: "insert", body: { fx: 2, op: "bypass", index: 0, on: true } });
    expect(pluginSetCmd({ channel: 3 }, 1, 7, 0.5)).toEqual({ cmd: "plugin_set", body: { channel: 3, index: 1, param: 7, value: 0.5 } });
    expect(moveOp(0, 2, 3)).toEqual({ op: "move", index: 0, to: 2 });
    expect(moveOp(1, 1, 3)).toBeNull();
    expect(moveOp(0, 3, 3)).toBeNull();
    expect(paramsQuery({ channel: 4 }, 1)).toBe("channel=4&index=1");
    expect(paramsQuery({ fx: 2 }, 0)).toBe("fx=2&index=0");
  });

  it("reads the plugin list and parameters as the server answers them", () => {
    const list = readPlugins([{ key: "clap:/x.clap#ex.verb", name: "Ex Verb", vendor: "Example", format: "clap" }, { name: "no key" }]);
    expect(list).toEqual([{ key: "clap:/x.clap#ex.verb", name: "Ex Verb", vendor: "Example", format: "clap" }]);
    expect(readPlugins({ plugins: [{ key: "vst3:/y#Z" }] })[0]).toEqual({ key: "vst3:/y#Z", name: "vst3:/y#Z", vendor: "", format: "VST3" });
    const params = readParams([{ id: 7, name: "Mix", min: 0, max: 1, default: 0.5, value: 2, text: "100 %" }, { name: "no id" }]);
    expect(params).toEqual([{ id: 7, name: "Mix", min: 0, max: 1, default: 0.5, value: 1, text: "100 %" }]);
    expect(formatOf("vst3:/a#b")).toBe("VST3");
  });

  it("reads plugins running late from the meters (no `channel_late`)", () => {
    const m = levelsOf([
      { name: "late", cols: 3, values: [0, 4, 0] },
      { name: "bus_late", cols: 43, values: Array.from({ length: 43 }, (_, i) => (i === 37 ? 9 : i === 0 ? 2 : 0)) },
      { name: "channel_late", cols: 2, values: [5, 5] },
    ]);
    expect(m.get("late:2")).toBe(4);
    expect(m.get("late:1")).toBe(0);
    expect(m.get("buslate:0")).toBe(2);
    expect(m.get(`buslate:${busPlace("fx", 5)}`)).toBe(9);
    expect([...m.keys()].filter((k) => k.startsWith("late:"))).toEqual(["late:1", "late:2", "late:3"]);
    expect(lateText(0)).toBe("");
    expect(lateText(1)).toMatch(/^1 late block just now:/);
    expect(lateText(4)).toMatch(/^4 late blocks just now: .*passes dry/);
    expect(lateText(4, true)).toMatch(/plain sends pass/);
  });

  it("warns only while a late count grows, and clears a few seconds after", () => {
    // The first reading is the baseline: a count that is not zero doesn't warn.
    let t = trackLate(undefined, 250, 0);
    expect(lateNow(t, 0)).toBe(false);
    t = trackLate(t, 250, 500);
    expect(lateNow(t, 500)).toBe(false);
    // It grows: a warning, with the blocks added.
    t = trackLate(t, 253, 1000);
    expect(lateNow(t, 1000)).toBe(true);
    expect(t.added).toBe(3);
    t = trackLate(t, 255, 1500);
    expect(t.added).toBe(5);
    // Steady again: the warning stays a while, then clears.
    t = trackLate(t, 255, 2000);
    expect(lateNow(t, 1500 + LATE_HOLD_MS - 1)).toBe(true);
    expect(lateNow(t, 1500 + LATE_HOLD_MS)).toBe(false);
    // Growing again later counts afresh; through the wire's wrap too.
    t = trackLate(t, LATE_WRAP - 1, 9000);
    expect(t.added).toBe(LATE_WRAP - 1 - 255);
    t = trackLate(t, 1, 20000);
    expect(lateNow(t, 20000)).toBe(true);
    expect(t.added).toBe(2);
  });

  it("gives a meters' late warning by key, and none after the socket drops", () => {
    const m = new Meters();
    m.take(new Map([["late:13", 40], ["buslate:37", 0]]), 0);
    expect(m.lateNow("late:13", 0)).toBe(0);
    m.take(new Map([["late:13", 44], ["buslate:37", 0]]), 500);
    expect(m.lateNow("late:13", 600)).toBe(4);
    expect(m.lateNow("buslate:37", 600)).toBe(0);
    expect(m.lateNow("late:13", 500 + LATE_HOLD_MS)).toBe(0);
    m.take(new Map([["late:13", 45]]), 1000);
    m.silence();
    expect(m.lateNow("late:13", 1000)).toBe(0);
    // A count never enters the levels.
    expect(m.value("late:13")).toBe(0);
  });

  it("switches an FX return into main or out of it, and hints at wet plugins", () => {
    expect(toMainCmd(3, false)).toEqual({ cmd: "fx", body: { fx: 3, to_main: false } });
    expect(toMainCmd(3, true)).toEqual({ cmd: "fx", body: { fx: 3, to_main: true } });
    const desk = { settings: { fx: [fxBus("Verb", { kind: "reverb" }, { to_main: false }), fxBus("Delay", { kind: "delay" })], matrix: [] } };
    expect(readFxBus(desk, 1)?.toMain).toBe(false);
    expect(readFxBus(desk, 2)?.toMain).toBe(true);
    expect(fxReturnTo(desk, 1).main).toBe(false);
    expect(fxReturnTo(desk, 2).main).toBe(true);
    for (const n of ["Mix", "Dry/Wet", "Wet", "dry level", "Blend"]) expect(isMixParam(n), n).toBe(true);
    for (const n of ["Threshold", "Mixer gain", "Output"]) expect(isMixParam(n), n).toBe(false);
    expect(WET_HINT).toMatch(/fully wet/);
  });
});

describe("the per-bus meter places", () => {
  it("numbers the 43 places as the engine does", () => {
    expect(busPlace("main")).toBe(0);
    expect(busPlace("aux", 1)).toBe(1);
    expect(busPlace("aux", 16)).toBe(16);
    expect(busPlace("group", 1)).toBe(17);
    expect(busPlace("group", 8)).toBe(24);
    expect(busPlace("matrix", 1)).toBe(25);
    expect(busPlace("matrix", 8)).toBe(32);
    expect(busPlace("fx", 1)).toBe(33);
    expect(busPlace("fx", 8)).toBe(40);
    expect(busPlace("stream")).toBe(41);
    expect(busPlace("headphones")).toBe(42);
    expect(busPlace("aux", 17)).toBeNull();
    expect(busPlace("fx", 0)).toBeNull();
    expect(busPlace("dca", 1)).toBeNull();
  });
});

describe("tap tempo", () => {
  it("sets the delay from the taps since the last gap", () => {
    expect(tapTempo([1000])).toBeNull();
    expect(tapTempo([1000, 1500])).toBe(500);
    expect(tapTempo([0, 500, 1000, 1500, 2000])).toBe(500);
    // A gap over 2 s starts again.
    expect(tapTempo([0, 400, 5000, 5600])).toBe(600);
    expect(tapTempo([0, 3000])).toBeNull();
    expect(bpmText(500)).toBe("120 BPM");
  });

  it("keeps at most five taps and drops them after a gap", () => {
    let taps: number[] = [];
    for (const t of [0, 500, 1000, 1500, 2000, 2500]) taps = addTap(taps, t);
    expect(taps).toEqual([500, 1000, 1500, 2000, 2500]);
    expect(addTap(taps, 9000)).toEqual([9000]);
  });
});

describe("an FX return's sends into the aux buses", () => {
  const withSends = {
    settings: {
      fx: [fxBus("Vocal reverb", { kind: "reverb" }, { aux_sends: [{ on: true, level: -6 }, null, { on: false, level: -12 }] }), fxBus("Delay", { kind: "delay" })],
      matrix: [],
    },
  };

  it("reads 16 sends, one the desk holds nothing for off at −∞", () => {
    const b = readFxBus(withSends, 1)!;
    expect(b.auxSends).toHaveLength(16);
    expect(b.auxSends[0]).toEqual({ on: true, level: -6 });
    expect(b.auxSends[1]).toEqual({ on: false, level: -144 });
    expect(b.auxSends[2]).toEqual({ on: false, level: -12 });
    expect(readFxBus(withSends, 2)!.auxSends.every((a) => !a.on && a.level === -144)).toBe(true);
    expect(readAuxSends("nope")).toHaveLength(16);
  });

  it("changes one send as a merge patch of the engine's `aux_sends`", () => {
    expect(auxSendCmd(1, 3, { on: true, level: -6 })).toEqual({ cmd: "fx", body: { fx: 1, aux_sends: [null, null, { on: true, level: -6 }] } });
    expect(auxSendCmd(2, 1, { level: -10 })).toEqual({ cmd: "fx", body: { fx: 2, aux_sends: [{ level: -10 }] } });
  });

  it("brings a send switched on at −∞ up to −10 dB", () => {
    expect(auxSendFlip({ on: false, level: -144 }, true)).toEqual({ on: true, level: -10 });
    expect(auxSendFlip(undefined, true)).toEqual({ on: true, level: -10 });
    expect(auxSendFlip({ on: false, level: -4 }, true)).toEqual({ on: true });
    // The desk's untouched send is off at 0 dB: it comes up at −10, not at unity.
    expect(auxSendFlip({ on: false, level: 0 }, true)).toEqual({ on: true, level: -10 });
    expect(auxSendFlip(readAuxSends([{ on: false, level: 0, pan: null, pre: null }])[0], true)).toEqual({ on: true, level: -10 });
    // An on send at 0 dB switched off keeps its level.
    expect(auxSendFlip({ on: true, level: 0 }, false)).toEqual({ on: false });
    expect(auxSendFlip({ on: true, level: -4 }, false)).toEqual({ on: false });
  });

  it("takes the slider's bottom as −∞, else half dBs up to +10", () => {
    expect(auxSendLevel(AUX_SEND_FLOOR)).toBe(-144);
    expect(auxSendLevel(-70)).toBe(-144);
    expect(auxSendLevel(-6.3)).toBe(-6.5);
    expect(auxSendLevel(12)).toBe(10);
  });

  it("names each aux as the desk does and marks the wedges", () => {
    const t = auxTargets(["Wedge DS", "Wedge SR", "", "Lobby feed"], [1, 2]);
    expect(t).toHaveLength(16);
    expect(t.slice(0, 4)).toEqual([
      { index: 1, name: "Wedge DS", wedge: true },
      { index: 2, name: "Wedge SR", wedge: true },
      { index: 3, name: "Aux 3", wedge: false },
      { index: 4, name: "Lobby feed", wedge: false },
    ]);
    expect(t[15]).toEqual({ index: 16, name: "Aux 16", wedge: false });
  });
});
