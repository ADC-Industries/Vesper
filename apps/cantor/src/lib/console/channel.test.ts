import { describe, expect, it } from "vitest";
import {
  at,
  auxSendCmd,
  bandShapes,
  chControls,
  compOut,
  compPath,
  copyChannelCmd,
  deskInputs,
  dragCmd,
  eqBandCmd,
  eqPoints,
  freqOfX,
  freqText,
  gainOfY,
  gainText,
  gateOut,
  memberCmd,
  newPresetName,
  preampCmd,
  rackSends,
  readChannel,
  readPresets,
  resetChannelCmd,
  rtaPath,
  sendLevel,
  sendMeterKey,
  thresholdX,
  togglePointCmd,
  xOfFreq,
  yOfGain,
  type Ctl,
} from "./channel";
import { readDesk, safeNames } from "./desk";
import { Meters, rtaOf, splitKey } from "./meters";

const band = (shape: string, freq: number, gain = 0) => ({ on: true, shape, freq, gain, q: 0.707 });
const flat = () => [band("low_shelf", 100), band("peak", 250), band("peak", 500), band("peak", 1000), band("peak", 2500), band("peak", 4000), band("peak", 6000), band("high_shelf", 10000)];

/** A synthetic desk: four channels, two auxes (the second pre-fader), one preamp. */
function desk() {
  const ch = (name: string, extra: Record<string, unknown> = {}) => ({
    name,
    color: "",
    trim: 0,
    polarity: false,
    delay: 0,
    hpf: 0,
    lpf: 0,
    gate: { on: false },
    eq_on: true,
    eq: flat(),
    comp: { on: false },
    sends: [{ on: true, level: -6 }, { on: false, level: 0 }],
    stream: { on: true, level: 0 },
    groups: [false, true],
    dca: [true],
    mute_groups: [false],
    ...extra,
  });
  return {
    settings: {
      channels: [
        ch("Synth A", {
          trim: 4.5,
          polarity: true,
          delay: 12,
          hpf: 90,
          hpf_last: 90,
          lpf_last: 15000,
          gate: { on: true, mode: "ducker", threshold: -30, range: 20, key: 3, key_hpf: 200 },
          comp: { on: true, threshold: -18, ratio: 4, knee: 3, detect: "rms", auto_release: true },
          sends: [{ on: true, level: -6, tap: "pre_eq" }, { on: true, level: -3, pan: 0.5 }],
          safe: true,
          link: true,
          iem: true,
        }),
        ch("Synth B"),
        ch("Synth C", { source: 7, main: false }),
        ch("Synth D", { gate: { mode: "nonsense" } }),
      ],
      aux: [{ name: "Wedge 1", pre: false }, { name: "Wedge 2", pre: true, stereo: true }],
      main: { name: "Main", safe: true },
      groups: [{ name: "Band", safe: false }],
      presets: ["Old place"],
    },
    preamp: [{ gain_db: 32, phantom: true, invert: false }, null],
    presets: ["Voice", "Kick"],
    input_sources: [{ input: 1, origin: { device: "Box A", channel: "Mic 1" } }, { input: 70, label: "Far input" }],
  };
}

describe("a channel in full", () => {
  it("reads the engine's settings, defaults for what is missing", () => {
    const c = readChannel(desk(), 1)!;
    expect(c).toMatchObject({ n: 1, name: "Synth A", source: 1, link: true, pairSecond: false, safe: true, trim: 4.5, polarity: true, delay: 12, hpf: 90, hpfLast: 90, lpfLast: 15000, iem: true, main: true });
    expect(c.gate).toMatchObject({ on: true, mode: "ducker", threshold: -30, range: 20, key: 3, keyHpf: 200, keyLpf: 0 });
    expect(c.comp).toMatchObject({ on: true, threshold: -18, ratio: 4, knee: 3, detect: "rms", autoRelease: true, mix: 100 });
    expect(c.preamp).toEqual({ gainDb: 32, phantom: true, invert: false });
    // Taps: its own; else `pre`, else the bus's.
    expect(c.sends.map((s) => s.tap)).toEqual(["pre_eq", "pre_fader"]);
    expect(c.sends[1]!.pan).toBe(0.5);
    expect(c.stream.tap).toBe("post_fader");
    const b = readChannel(desk(), 2)!;
    expect(b.pairSecond).toBe(true);
    expect(b.link).toBe(false);
    expect(b.preamp).toBeNull();
    expect(readChannel(desk(), 3)!.source).toBe(7);
    expect(readChannel(desk(), 3)!.main).toBe(false);
    expect(readChannel(desk(), 4)!.gate.mode).toBe("gate");
    expect(readChannel(desk(), 5)).toBeNull();
    expect(readChannel(desk(), 0)).toBeNull();
    expect(readChannel(null, 1)).toBeNull();
  });

  it("lists the presets and the desk inputs", () => {
    expect(readPresets(desk())).toEqual(["Voice", "Kick"]);
    expect(readPresets({ settings: { presets: ["A", 3, ""] } })).toEqual(["A"]);
    expect(readPresets(null)).toEqual([]);
    const ins = deskInputs(desk(), 4);
    expect(ins.length).toBe(70);
    expect(ins[0]).toEqual({ input: 1, text: "Box A · Mic 1" });
    expect(ins[1]!.text).toBe("");
    expect(ins[69]).toEqual({ input: 70, text: "Far input" });
    expect(deskInputs(null).length).toBe(64);
  });

  it("builds the engine's commands", () => {
    expect(at(2, { on: true })).toEqual([null, null, { on: true }]);
    expect(eqBandCmd(3, 1, { gain: 3 })).toEqual({ cmd: "channel", body: { n: 3, eq: [null, { gain: 3 }] } });
    expect(auxSendCmd(3, 2, { tap: "post_eq" })).toEqual({ cmd: "channel", body: { n: 3, sends: [null, { tap: "post_eq" }] } });
    expect(preampCmd(2, { phantom: true })).toEqual({ cmd: "preamp", body: { n: 2, phantom: true } });
    expect(memberCmd(4, "dca", 3, true)).toEqual({ cmd: "channel", body: { n: 4, dca: [null, null, true] } });
    expect(copyChannelCmd(1, 5)).toEqual({ cmd: "copy_channel", body: { from: 1, n: 5 } });
    expect(resetChannelCmd(5)).toEqual({ cmd: "channel_reset", body: { n: 5 } });
    expect(sendLevel(-6)).toEqual({ on: true, level: -6 });
    expect(sendLevel(-144)).toEqual({ on: false, level: -144 });
  });

  it("names a new preset within the engine's 64 characters", () => {
    expect(newPresetName("Lead Vox", ["Kick"])).toBe("Lead Vox");
    expect(newPresetName("Lead Vox", ["Lead Vox", "Lead Vox 2"])).toBe("Lead Vox 3");
    expect(newPresetName("  ", [])).toBe("Preset");
    const long = "x".repeat(70);
    const n = newPresetName(long, ["x".repeat(64)]);
    expect([...n].length).toBeLessThanOrEqual(64);
    expect(n.endsWith(" 2")).toBe(true);
  });

  it("puts words to values", () => {
    expect(freqText(80)).toBe("80 Hz");
    expect(freqText(1250)).toBe("1.3 kHz");
    expect(freqText(2000)).toBe("2 kHz");
    expect(freqText(12000)).toBe("12 kHz");
    expect(gainText(3)).toBe("+3.0 dB");
    expect(gainText(-4.5)).toBe("−4.5 dB");
    expect(gainText(0)).toBe("0.0 dB");
  });
});

describe("the EQ graph", () => {
  it("maps frequency and gain both ways", () => {
    expect(xOfFreq(20)).toBe(0);
    expect(xOfFreq(20000)).toBeCloseTo(1);
    expect(freqOfX(xOfFreq(1000))).toBeCloseTo(1000);
    expect(yOfGain(0)).toBe(0.5);
    expect(gainOfY(yOfGain(6))).toBe(6);
    expect(gainOfY(0)).toBe(15);
    expect(gainOfY(1)).toBe(-15);
  });

  it("has a point for the cuts and six bands; a drag sets frequency and gain", () => {
    const c = readChannel(desk(), 1)!;
    const pts = eqPoints(c);
    expect(pts.map((p) => p.id)).toEqual(["lc", "b1", "b2", "b3", "b4", "b5", "b6", "hc"]);
    expect(pts[0]!.on).toBe(true);
    expect(pts[7]!.on).toBe(false);
    expect(pts[7]!.x).toBeCloseTo(xOfFreq(15000));
    const cmd = dragCmd(1, pts[3]!, xOfFreq(2000), yOfGain(4));
    expect(cmd).toEqual({ cmd: "channel", body: { n: 1, eq: [null, null, { freq: 2000, gain: 4 }] } });
    // The cuts keep to their ranges.
    expect(dragCmd(1, pts[0]!, 1, 0.5)).toEqual({ cmd: "channel", body: { n: 1, hpf: 400 } });
    expect(dragCmd(1, pts[7]!, 0, 0.5)).toEqual({ cmd: "channel", body: { n: 1, lpf: 2000 } });
    // Double-click: on or off.
    expect(togglePointCmd(1, c, pts[0]!)).toEqual({ cmd: "channel", body: { n: 1, hpf_on: false } });
    expect(togglePointCmd(1, c, pts[7]!)).toEqual({ cmd: "channel", body: { n: 1, lpf_on: true } });
    expect(togglePointCmd(1, c, pts[1]!)).toEqual({ cmd: "channel", body: { n: 1, eq: [{ on: false }] } });
  });

  it("offers the design's shapes, plus a band's own", () => {
    expect(bandShapes("peak").map((s) => s.label)).toEqual(["LShv", "PEQ", "HShv"]);
    expect(bandShapes("veq").map((s) => s.label)).toEqual(["LShv", "PEQ", "HShv", "VEQ"]);
  });

  it("draws the RTA's bands, skipping silence", () => {
    expect(rtaPath([])).toBe("");
    const d = rtaPath([-90, -45, 0, null]);
    expect(d.match(/M/g)!.length).toBe(2);
    expect(d).toContain("V100.0");
    expect(d).toContain("V0.0");
  });
});

describe("the dynamics", () => {
  it("gates, expands and ducks", () => {
    const g = { mode: "gate" as const, threshold: -40, range: 30, ratio: 2 };
    expect(gateOut(g, -20)).toBe(-20);
    expect(gateOut(g, -50)).toBe(-80);
    expect(gateOut({ ...g, mode: "expander" }, -50)).toBe(-60);
    expect(gateOut({ ...g, mode: "expander" }, -79)).toBe(-109);
    expect(gateOut({ ...g, mode: "ducker" }, -20)).toBe(-50);
    expect(gateOut({ ...g, mode: "ducker" }, -50)).toBe(-50);
  });

  it("compresses over the threshold, softly within the knee", () => {
    const c = { threshold: -20, ratio: 4, knee: 0 };
    expect(compOut(c, -30)).toBe(-30);
    expect(compOut(c, 0)).toBe(-15);
    const soft = { ...c, knee: 6 };
    expect(compOut(soft, -20)).toBeLessThan(-20);
    expect(compOut(soft, -20)).toBeGreaterThan(-21);
    expect(compOut(soft, -10)).toBe(compOut(c, -10));
    expect(compPath(c).startsWith("M0 100.0")).toBe(true);
    expect(thresholdX(-40, -80)).toBe(50);
    expect(thresholdX(10, -80)).toBe(100);
  });
});

describe("the rack's sends and meters", () => {
  it("shows the sends that are on first, six at most", () => {
    const c = readChannel(desk(), 1)!;
    const s = rackSends(c, ["Wedge 1", "Wedge 2"]);
    expect(s.map((x) => x.code)).toEqual(["A1", "A2", "ST"]);
    const off = rackSends({ sends: Array.from({ length: 16 }, () => ({ on: false, level: 0, tap: "post_fader" as const, pan: null })), stream: { on: false, level: 0, tap: "post_fader", pan: null } }, []);
    expect(off.map((x) => x.code)).toEqual(["A1", "A2", "A3", "A4", "A5", "A6"]);
  });

  it("keys a send's meter on where it is taken", () => {
    expect(sendMeterKey(3, { on: true, level: -6, tap: "post_fader" })).toBe("ch:3+-6");
    expect(sendMeterKey(3, { on: true, level: -6.24, tap: "pre_fader" })).toBe("chin:3+-6.2");
    expect(sendMeterKey(3, { on: false, level: -6, tap: "pre_fader" })).toBeNull();
    expect(splitKey("ch:3+-6")).toEqual(["ch:3", -6]);
    expect(splitKey("chgr:3")).toEqual(["chgr:3", 0]);
    const m = new Meters();
    m.take(new Map([["ch:3", -10]]));
    // Shown levels settle in the animation loop; read the raw key through an offset of 0.
    expect(m.level("ch:3+-6")).toBe(m.level("ch:3") - 6);
  });

  it("asks for the RTA of the latest channel still wanted", () => {
    const m = new Meters();
    const got: [unknown, number | null][] = [];
    m.onRta((b, n) => got.push([b, n]));
    const a = m.wantRta(3);
    const b = m.wantRta(5);
    expect(m.rtaNow).toBe(5);
    m.takeRta([-20]);
    expect(got.at(-1)).toEqual([[-20], 5]);
    b();
    expect(m.rtaNow).toBe(3);
    a();
    expect(m.rtaNow).toBeNull();
    const before = got.length;
    m.takeRta([-20]);
    expect(got.length).toBe(before);
    expect(rtaOf([{ name: "ch", cols: 1, values: [1] }])).toBeNull();
    expect(rtaOf([{ name: "rta", cols: 2, values: [-10, null] }])).toEqual([-10, null]);
  });
});

describe("controls and recall safes", () => {
  it("keys a channel's controls and flips switches as shown", () => {
    const sent: [string, unknown, number | undefined][] = [];
    const shown = new Map<string, number>([["ch:2:mute", 1]]);
    const ctl: Ctl = {
      send: (k, c, v) => sent.push([k, c, v]),
      run: async () => true,
      shown: (k, d) => shown.get(k) ?? d,
      shownOn: (k, d) => (shown.has(k) ? shown.get(k) === 1 : d),
      admin: true,
    };
    const c = chControls(ctl, 2);
    expect(c.on("mute", false)).toBe(true);
    c.flip("mute", false, (v) => ({ cmd: "channel", body: { n: 2, mute: v } }));
    expect(sent[0]).toEqual(["ch:2:mute", { cmd: "channel", body: { n: 2, mute: false } }, 0]);
    c.patch("trim", { trim: 3 }, 3);
    expect(sent[1]).toEqual(["ch:2:trim", { cmd: "channel", body: { n: 2, trim: 3 } }, 3]);
  });

  it("names what a recall leaves as it is", () => {
    const d = readDesk(desk())!;
    expect(d.channels[0]!.safe).toBe(true);
    expect(d.main.safe).toBe(true);
    expect(safeNames(d)).toEqual(["Synth A", "Main"]);
  });
});
