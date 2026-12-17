import { describe, expect, it, vi } from "vitest";
import { OFF_DB, SCALE, TICKS, ballistics, dbText, dbToTravel, meterHeight, nudgeDb, travelToDb } from "./law";
import { readDesk, readLayers, soloNames } from "./desk";
import {
  busCmd,
  busDest,
  busPage,
  channelLevel,
  channelLevelCmd,
  copyName,
  layersOf,
  mixName,
  mixOf,
  newSnapshotName,
  nudgePan,
  panText,
  sameMix,
  stepStrip,
} from "./commands";
import { eqActive, eqPath, responseDb } from "./eqCurve";
import { Meters, decodeMeters, levelsOf, withSession, socketUrl } from "./meters";
import { CommandQueue } from "./queue";
import { snapshotMenu } from "./snapshots";
import { iemLine, sourcesLine } from "./status";

const band = (shape: string, freq: number, gain = 0) => ({ on: true, shape, freq, gain, q: 0.707 });
const flat = () => [band("low_shelf", 100), band("peak", 250), band("peak", 500), band("peak", 1000), band("peak", 2500), band("peak", 4000), band("peak", 6000), band("high_shelf", 10000)];
const send = (on = false, level = 0) => ({ on, level, pan: null, pre: null });
const bus = (name: string, extra: Record<string, unknown> = {}) => ({ name, color: "", eq_on: true, eq: flat(), mute: false, fader: 0, listen: false, effect: { kind: "none" }, ...extra });

/** A desk state shaped as the engine's (synthetic). */
function deskFixture() {
  const channels = Array.from({ length: 32 }, (_, i) => ({
    name: i === 0 ? "Kick" : i === 12 ? "Lead Vox" : "",
    color: i === 0 ? "#3b5ba0" : "",
    fader: i === 12 ? -4.5 : 0,
    mute: i === 3,
    pan: i === 12 ? -0.3 : 0,
    solo: i === 12,
    link: i === 30,
    gate: { on: i === 0 },
    comp: { on: i === 12 },
    limiter: { on: false },
    deesser: { on: false },
    eq_on: true,
    eq: flat(),
    hpf: i === 12 ? 120 : 0,
    lpf: 0,
    sends: Array.from({ length: 16 }, (_, k) => (k === 0 && i === 12 ? send(true, -8) : send())),
    fx_sends: Array.from({ length: 8 }, (_, k) => (k === 1 && i === 12 ? send(true, -14) : send())),
    stream: send(true, -3),
    dca: Array.from({ length: 16 }, (_, k) => k === 2 && (i === 12 || i === 13)),
    mute_groups: Array.from({ length: 8 }, (_, k) => k === 3 && i === 12),
    iem: i < 4,
  }));
  return {
    settings: {
      channels,
      main: bus("Main", { fader: -2 }),
      aux: Array.from({ length: 16 }, (_, k) => bus(k === 0 ? "Wedge DS" : "", { listen: k === 1 })),
      groups: Array.from({ length: 8 }, () => bus("")),
      matrix: Array.from({ length: 8 }, () => bus("")),
      fx: Array.from({ length: 8 }, (_, k) => bus(k === 0 ? "Vocal reverb" : "", { effect: { kind: k === 0 ? "reverb" : "none" } })),
      dca: Array.from({ length: 16 }, (_, k) => ({ name: k === 2 ? "Vocals" : "", fader: 0, mute: false, color: "" })),
      mute_groups: Array.from({ length: 8 }, (_, k) => ({ name: k === 3 ? "Vocals" : "", on: k === 3 })),
      monitor: bus("Headphones", { fader: -8 }),
      stream: bus("Stream"),
      talkback: { on: false },
      solo_afl: true,
    },
    strips: [
      { kind: "channel", index: 1, input: 1, meter: { ch: 0 } },
      { kind: "main", index: 1, meter: { bus_gr: 0, out: [0, 1] }, outputs: [1, 2] },
      { kind: "aux", index: 1, meter: { bus_gr: 1, out: [2, 3] }, outputs: [3, 4] },
      { kind: "headphones", index: 1, meter: { bus_gr: 42, out: [34, 35] }, outputs: [19, 20] },
      { kind: "stream", index: 1, meter: { bus_gr: 41, out: [84, 85] }, outputs: [] },
    ],
    active: Array.from({ length: 32 }, (_, i) => i !== 27),
    preamp: [{ phantom: true }, null],
    input_sources: [
      { input: 1, kind: "idn", label: "", via: "BOX (Stage)", via_channel: 1, origin: { kind: "network_device", device: "Stage box A", channel: "Mic 1" } },
      { input: 2, kind: "idn", label: "", via: "BOX (Stage)", via_channel: 2, origin: { kind: "network_device", device: "Stage box A", channel: "Mic 2" } },
      { input: 63, kind: null, label: "", via: "HOST (Vesper)" },
    ],
    snapshot: { name: "Sunday", changed: true },
    snapshots: ["Sunday", "Rehearsal"],
    any_solo: true,
    dsp_load_pct: 31,
    iem: { channels: [0, 1, 2, 3], phones: [{}, {}] },
    layers: [{ name: "Vocals", strips: [13, 14, "dca:3", "nonsense"] }],
  };
}

describe("fader law", () => {
  it("maps the printed marks both ways", () => {
    expect(dbToTravel(0)).toBe(80);
    expect(dbToTravel(10)).toBe(100);
    expect(dbToTravel(-10)).toBe(58);
    expect(dbToTravel(OFF_DB)).toBe(0);
    expect(travelToDb(80)).toBe(0);
    expect(travelToDb(0)).toBe(OFF_DB);
    expect(travelToDb(100)).toBe(10);
    for (const db of [-60, -45, -27.5, -3, 4.2]) expect(travelToDb(dbToTravel(db))).toBeCloseTo(db, 5);
    expect(dbToTravel(-200)).toBe(0);
    expect(dbToTravel(-100)).toBeGreaterThan(0);
  });
  it("reads out like the desk", () => {
    expect(dbText(0)).toBe("0.0");
    expect(dbText(4.46)).toBe("+4.5");
    expect(dbText(-12)).toBe("−12.0");
    expect(dbText(-25.4)).toBe("−25");
    expect(dbText(OFF_DB)).toBe("−∞");
  });
  it("nudges from off, and to off at the bottom", () => {
    expect(nudgeDb(OFF_DB, 1)).toBe(-60);
    expect(nudgeDb(OFF_DB, -1)).toBe(OFF_DB);
    expect(nudgeDb(-90.5, -1)).toBe(OFF_DB);
    expect(nudgeDb(9.5, 1)).toBe(10);
    expect(nudgeDb(-3, 0.1)).toBe(-2.9);
  });
  it("draws its scale and the meters' scale", () => {
    expect(SCALE[0]).toEqual({ text: "+10", travel: 100, zero: false });
    expect(SCALE.find((m) => m.zero)?.travel).toBe(80);
    expect(SCALE.at(-1)?.text).toBe("∞");
    expect(TICKS.length).toBe(34);
    expect(meterHeight(0)).toBe(1);
    expect(meterHeight(-30)).toBe(0.5);
    expect(meterHeight(-80)).toBe(0);
  });
  it("lets meters rise at once and fall back gently", () => {
    expect(ballistics(-40, -10, 16)).toBe(-10);
    expect(ballistics(-10, -40, 500)).toBe(-22);
    expect(ballistics(-10, -12, 1000)).toBe(-12);
  });
});

describe("desk view", () => {
  const d = readDesk(deskFixture())!;
  it("reads the channels", () => {
    expect(d.channels).toHaveLength(32);
    const kick = d.channels[0]!;
    expect(kick).toMatchObject({ n: 1, name: "Kick", color: "#3b5ba0", phantom: true, gate: true, dyn: false, fx: false, iem: true, source: "Stage box A · Mic 1" });
    const vox = d.channels[12]!;
    expect(vox).toMatchObject({ name: "Lead Vox", fader: -4.5, pan: -0.3, solo: true, dyn: true, fx: true, iem: false });
    expect(vox.sends[0]).toEqual({ on: true, level: -8 });
    expect(d.channels[1]!.name).toBe("Ch 2");
    expect(d.channels[3]!.mute).toBe(true);
    expect(d.channels[27]!.parked).toBe(true);
    expect(d.channels[30]!.linked && d.channels[31]!.linked).toBe(true);
    expect(d.channels[29]!.linked).toBe(false);
  });
  it("reads the buses with their meter places", () => {
    expect(d.aux).toHaveLength(16);
    expect(d.groups).toHaveLength(8);
    expect(d.matrix).toHaveLength(8);
    expect(d.fx).toHaveLength(8);
    expect(d.aux[0]).toMatchObject({ name: "Wedge DS", meter: [2, 3], outputs: [3, 4] });
    expect(d.aux[1]!.name).toBe("Aux 2");
    expect(d.aux[2]!.meter).toBeNull();
    expect(d.fx[0]).toMatchObject({ name: "Vocal reverb", effect: "reverb" });
    expect(d.main).toMatchObject({ kind: "main", fader: -2, meter: [0, 1] });
    expect(d.headphones).toMatchObject({ fader: -8, meter: [34, 35] });
    expect(d.stream.meter).toEqual([84, 85]);
  });
  it("puts each bus's gain reduction and late count on its place in the engine's 43-place list", () => {
    expect(d.main.grRow).toBe(0);
    expect(d.aux.map((b) => b.grRow)).toEqual(Array.from({ length: 16 }, (_, i) => i + 1));
    expect(d.groups.map((b) => b.grRow)).toEqual(Array.from({ length: 8 }, (_, i) => 17 + i));
    expect(d.matrix.map((b) => b.grRow)).toEqual(Array.from({ length: 8 }, (_, i) => 25 + i));
    expect(d.fx.map((b) => b.grRow)).toEqual(Array.from({ length: 8 }, (_, i) => 33 + i));
    expect(d.stream.grRow).toBe(41);
    expect(d.headphones.grRow).toBe(42);
  });
  it("reads DCAs, mute groups, solo, snapshots, layers and the rest", () => {
    expect(d.dcas[2]).toMatchObject({ name: "Vocals", members: [13, 14] });
    expect(d.dcas[0]!.name).toBe("DCA 1");
    expect(d.muteGroups[3]).toMatchObject({ name: "Vocals", on: true });
    expect(d.soloAfl).toBe(true);
    expect(d.anySolo).toBe(true);
    expect(soloNames(d)).toEqual(["Lead Vox", "Aux 2"]);
    expect(d.snapshot).toEqual({ name: "Sunday", changed: true });
    expect(d.snapshots).toEqual(["Sunday", "Rehearsal"]);
    expect(d.layers).toEqual([{ name: "Vocals", strips: [{ kind: "channel", n: 13 }, { kind: "channel", n: 14 }, { kind: "dca", n: 3 }] }]);
    expect(d.sources).toEqual(["Stage box A", "HOST (Vesper)"]);
    expect(d.iem).toEqual({ channels: 4, phones: 2 });
    expect(d.dspPercent).toBe(31);
  });
  it("takes Vesper's layers over the desk's, and nothing odd", () => {
    expect(readDesk(deskFixture(), [{ name: "Band", channels: [1, 2] }])!.layers).toEqual([{ name: "Band", strips: [{ kind: "channel", n: 1 }, { kind: "channel", n: 2 }] }]);
    expect(readLayers([{ name: "", strips: [1] }, { name: "x", strips: [] }, 7, null])).toEqual([]);
    expect(readDesk(null)).toBeNull();
    expect(readDesk("x")).toBeNull();
    const empty = readDesk({})!;
    expect(empty.channels).toEqual([]);
    expect(empty.main.name).toBe("Main");
    expect(empty.snapshot).toBeNull();
  });
});

describe("commands and layers", () => {
  const d = readDesk(deskFixture())!;
  const vox = d.channels[12]!;
  it("addresses the buses as the engine does", () => {
    expect(busCmd("main", 1, { fader: -3 })).toEqual({ cmd: "bus", body: { bus: "main", fader: -3 } });
    expect(busCmd("aux", 4, { mute: true })).toEqual({ cmd: "bus", body: { bus: 4, mute: true } });
    expect(busCmd("headphones", 1, { fader: 0 })).toEqual({ cmd: "bus", body: { bus: "headphones", fader: 0 } });
    expect(busCmd("group", 2, { fader: 0 })).toEqual({ cmd: "group", body: { group: 2, fader: 0 } });
    expect(busCmd("fx", 3, { fader: 0 }).body).toEqual({ fx: 3, fader: 0 });
    expect(busCmd("matrix", 1, {}).body).toEqual({ matrix: 1 });
    expect(busCmd("stream", 1, { mute: true }).body).toEqual({ bus: "stream", mute: true });
  });
  it("puts sends on the faders", () => {
    expect(channelLevel(vox, { kind: "main" })).toBe(-4.5);
    expect(channelLevel(vox, { kind: "aux", index: 1 })).toBe(-8);
    expect(channelLevel(vox, { kind: "aux", index: 2 })).toBe(OFF_DB);
    expect(channelLevel(vox, { kind: "fx", index: 2 })).toBe(-14);
    expect(channelLevel(vox, { kind: "stream" })).toBe(-3);
    expect(channelLevelCmd(13, { kind: "main" }, -6)).toEqual({ cmd: "channel", body: { n: 13, fader: -6 } });
    expect(channelLevelCmd(13, { kind: "aux", index: 3 }, -10)).toEqual({ cmd: "send", body: { n: 13, bus: 3, on: true, level: -10 } });
    expect(channelLevelCmd(13, { kind: "aux", index: 3 }, OFF_DB)).toEqual({ cmd: "send", body: { n: 13, bus: 3, on: false, level: OFF_DB } });
    expect(channelLevelCmd(2, { kind: "fx", index: 3 }, -12)).toEqual({ cmd: "channel", body: { n: 2, fx_sends: [null, null, { on: true, level: -12 }] } });
    expect(channelLevelCmd(2, { kind: "stream" }, 0)).toEqual({ cmd: "channel", body: { n: 2, stream: { on: true, level: 0 } } });
    expect(mixOf(d.aux[0]!)).toEqual({ kind: "aux", index: 1 });
    expect(mixOf(d.main)).toBeNull();
    expect(mixOf(d.groups[0]!)).toBeNull();
    expect(mixOf(d.stream)).toEqual({ kind: "stream" });
    expect(sameMix({ kind: "aux", index: 1 }, { kind: "aux", index: 1 })).toBe(true);
    expect(sameMix({ kind: "aux", index: 1 }, { kind: "fx", index: 1 })).toBe(false);
    expect(mixName(d, { kind: "aux", index: 1 })).toBe("Wedge DS");
    expect(mixName(d, { kind: "fx", index: 1 })).toBe("Vocal reverb");
  });
  it("makes the layers and steps through them", () => {
    const layers = layersOf(d);
    expect(layers.map((l) => [l.id, l.name])).toEqual([
      ["in1", "1–16"],
      ["in17", "17–32"],
      ["custom1", "Vocals"],
      ["dca", "DCAs"],
    ]);
    expect(layers[0]!.strips).toHaveLength(16);
    expect(layers[1]!.strips[0]).toEqual({ kind: "channel", n: 17 });
    expect(layers[3]!.strips).toHaveLength(16);
    expect(stepStrip(layers[0]!, "ch:16", 1)).toBe("ch:1");
    expect(stepStrip(layers[0]!, "ch:1", -1)).toBe("ch:16");
    expect(stepStrip(layers[0]!, null, 1)).toBe("ch:1");
    expect(stepStrip(layers[2]!, "ch:14", 1)).toBe("dca:3");
  });
  it("pages the buses", () => {
    expect(busPage(d, "aux", 0)).toMatchObject({ pages: 3, page: 0, first: 1, last: 6, total: 16 });
    expect(busPage(d, "aux", 2)).toMatchObject({ first: 13, last: 16 });
    expect(busPage(d, "aux", 9).page).toBe(2);
    expect(busPage(d, "group", 1)).toMatchObject({ pages: 2, first: 7, last: 8 });
    expect(busPage(d, "matrix", 0, 8)).toMatchObject({ pages: 1, last: 8 });
  });
  it("names destinations, snapshots and pans", () => {
    expect(busDest([3, 4])).toEqual({ code: "3–4", tip: "Desk outputs 3, 4" });
    expect(busDest([7]).code).toBe("7");
    expect(busDest([5, 1]).code).toBe("1+");
    expect(busDest([]).code).toBe("—");
    expect(newSnapshotName(["Sunday", "Snapshot 3"])).toBe("Snapshot 4");
    expect(newSnapshotName(["Snapshot 1"])).toBe("Snapshot 2");
    expect(copyName("Sunday", ["Sunday", "Sunday copy"])).toBe("Sunday copy 2");
    const long = "L".repeat(64);
    expect(copyName(long, [long])).toBe(`${"L".repeat(59)} copy`);
    expect(copyName(long, [long, `${"L".repeat(59)} copy`])).toHaveLength(64);
    expect(panText(0)).toEqual({ short: "C", long: "centre" });
    expect(panText(-0.3)).toEqual({ short: "L3", long: "left 3" });
    expect(panText(1)).toEqual({ short: "R10", long: "right 10" });
    expect(nudgePan(0.95, 1)).toBe(1);
    expect(nudgePan(0, -1)).toBe(-0.1);
  });
});

describe("EQ thumbnail", () => {
  const eq = { on: true, bands: flat(), hpf: 0, lpf: 0 };
  it("is flat for an EQ doing nothing", () => {
    expect(eqActive(eq)).toBe(false);
    expect(eqPath(eq, 300)).toBe("M0 100 L300 100 L600 100");
  });
  it("follows a boost and the low cut", () => {
    const boosted = { ...eq, bands: flat().map((b, i) => (i === 3 ? { ...b, gain: 6 } : b)) };
    expect(eqActive(boosted)).toBe(true);
    expect(responseDb(boosted, 1000)).toBeCloseTo(6, 1);
    expect(responseDb(boosted, 50)).toBeCloseTo(0, 0);
    const cut = { ...eq, hpf: 120 };
    expect(responseDb(cut, 30)).toBeLessThan(-15);
    expect(responseDb(cut, 2000)).toBeCloseTo(0, 1);
    // The EQ off: the bands don't count, the cut still does.
    expect(responseDb({ ...boosted, on: false }, 1000)).toBe(0);
  });
});

/** A meters frame as the server writes it (protocol::cantor::encode_meters). */
function frame(seq: number, sections: [string, number, number[]][]): ArrayBuffer {
  const parts: number[] = [0x43, 0x4d, 0x54, 0x52, 1, sections.length, 0, 0];
  const seqBytes = new Uint8Array(new BigUint64Array([BigInt(seq)]).buffer);
  parts.push(...seqBytes);
  for (const [name, cols, values] of sections) {
    parts.push(name.length, ...[...name].map((c) => c.charCodeAt(0)));
    const rows = values.length / cols;
    parts.push(rows & 0xff, rows >> 8, cols);
    for (const v of values) {
      const t = Math.round(v * 10);
      parts.push(t & 0xff, (t >> 8) & 0xff);
    }
  }
  return new Uint8Array(parts).buffer;
}

describe("meters", () => {
  it("decodes a frame into levels by key", () => {
    const f = decodeMeters(frame(7, [["ch", 8, [-20, -26, -24.5, -30, 0, 3.2, 0, 0, -144, -144, -144, -144, 0, 0, 0, 0]], ["out", 2, [-12, -18, -13, -19]], ["bus_lufs", 3, [-23, -22, -24]]]));
    expect(f?.sequence).toBe(7n);
    expect(f?.sections.map((s) => s.name)).toEqual(["ch", "out", "bus_lufs"]);
    const l = levelsOf(f!.sections);
    expect(l.get("ch:1")).toBe(-24.5);
    expect(l.get("chin:1")).toBe(-20);
    expect(l.get("chgr:1")).toBe(3.2);
    expect(l.get("ch:2")).toBe(-Infinity);
    expect(l.get("out:0")).toBe(-12);
    expect(l.get("out:1")).toBe(-13);
    expect(l.get("lufs:0:2")).toBe(-24);
  });
  it("gives the LUFS readings as the desk sends them, and none after a reset", () => {
    const m = new Meters();
    expect(m.reading("lufs:3:1")).toBe(-Infinity);
    m.take(new Map([["lufs:3:0", -14], ["lufs:3:1", -16], ["lufs:3:2", -18], ["lufs:0:2", -23]]), 0);
    // A falling loudness reads at once what the desk measured (no meter fall-back).
    m.take(new Map([["lufs:3:0", -44], ["lufs:3:1", -40]]), 50);
    expect(m.reading("lufs:3:0")).toBe(-44);
    expect(m.reading("lufs:3:1")).toBe(-40);
    // A reset: every integrated value is gone until the desk sends one; the others stay.
    m.forgetIntegrated();
    expect(m.reading("lufs:3:2")).toBe(-Infinity);
    expect(m.reading("lufs:0:2")).toBe(-Infinity);
    expect(m.reading("lufs:3:1")).toBe(-40);
    m.take(new Map([["lufs:3:2", -30]]), 100);
    expect(m.reading("lufs:3:2")).toBe(-30);
  });
  it("refuses what isn't a frame", () => {
    expect(decodeMeters(new Uint8Array([1, 2, 3]).buffer)).toBeNull();
    const good = new Uint8Array(frame(1, [["ch", 8, [0, 0, 0, 0, 0, 0, 0, 0]]]));
    expect(decodeMeters(good.slice(0, good.length - 1).buffer)).toBeNull();
  });
  it("builds the socket's URL", () => {
    expect(socketUrl("https://h:5555/api/v1/cantor/meters?token=k")).toBe("wss://h:5555/api/v1/cantor/meters?token=k");
    expect(withSession("http://h/api/v1/cantor/meters", "s1")).toBe("http://h/api/v1/cantor/meters?session=s1");
    expect(withSession("http://h/x", undefined)).toBe("http://h/x");
  });
});

describe("command queue", () => {
  it("keeps a control's latest value and shows it until it lands", async () => {
    const sent: unknown[][] = [];
    let release!: () => void;
    const send = vi.fn((cmds: unknown[]) => {
      sent.push(cmds);
      return new Promise<void>((r) => (release = r));
    });
    let now = 0;
    const q = new CommandQueue(send as never, { gapMs: 0, now: () => now });
    q.push("ch:1:main", { cmd: "channel", body: { n: 1, fader: -10 } }, -10);
    await Promise.resolve();
    expect(sent).toHaveLength(1);
    // While that is on its way, two more moves: only the last goes.
    q.push("ch:1:main", { cmd: "channel", body: { n: 1, fader: -8 } }, -8);
    q.push("ch:1:main", { cmd: "channel", body: { n: 1, fader: -6 } }, -6);
    q.push("ch:2:mute", { cmd: "channel", body: { n: 2, mute: true } }, 1);
    expect(q.shown("ch:1:main")).toBe(-6);
    now = 100;
    release();
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(sent[1]).toEqual([
      { cmd: "channel", body: { n: 1, fader: -6 } },
      { cmd: "channel", body: { n: 2, mute: true } },
    ]);
    expect(q.shown("ch:1:main")).toBe(-6);
    release();
    await vi.waitFor(() => expect(q.shown("ch:1:main")).toBeUndefined());
    expect(q.size).toBe(0);
  });
  it("reports a refusal and lets the desk's value show again", async () => {
    const onError = vi.fn();
    const q = new CommandQueue(() => Promise.reject(new Error("no")), { gapMs: 0, onError });
    q.push("bus:main:1:fader", { cmd: "bus", body: { bus: "main", fader: 0 } }, 0);
    await vi.waitFor(() => expect(onError).toHaveBeenCalled());
    expect(q.shown("bus:main:1:fader")).toBeUndefined();
  });
  it("waits the gap between sends", async () => {
    vi.useFakeTimers();
    try {
      const send = vi.fn(() => Promise.resolve());
      const q = new CommandQueue(send, { gapMs: 40 });
      q.push("a", { cmd: "clear_solo", body: {} });
      await vi.advanceTimersByTimeAsync(0);
      q.push("a", { cmd: "clear_solo", body: {} });
      await vi.advanceTimersByTimeAsync(10);
      expect(send).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(40);
      expect(send).toHaveBeenCalledTimes(2);
      q.push("b", { cmd: "clear_solo", body: {} });
      q.clear();
      await vi.advanceTimersByTimeAsync(100);
      expect(send).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("snapshot menu", () => {
  it("lists the snapshots with their fades and the active one", () => {
    const m = snapshotMenu({ names: ["Sunday", "Rehearsal"], active: { name: "Sunday", changed: false }, fades: { Rehearsal: 2.5 }, admin: true });
    expect(m.rows).toEqual([
      { name: "Sunday", active: true, does: "Recalls over 0.2 s · the desk is as it holds" },
      { name: "Rehearsal", active: false, does: "Recalls over 2.5 s" },
    ]);
    expect(m.canCopy).toBe(true);
    expect(m.fadeOf("Rehearsal")).toBe(2.5);
    expect(m.fadeOf("Sunday")).toBeUndefined();
  });
  it("copies only an unchanged active snapshot, and knows operators can't save", () => {
    const changed = snapshotMenu({ names: ["Sunday"], active: { name: "Sunday", changed: true }, fades: { Sunday: 0 }, admin: false });
    expect(changed.canCopy).toBe(false);
    expect(changed.copyTip).toContain("Update it first");
    expect(changed.rows[0]!.does).toBe("Recalls at once · the desk has changed since");
    expect(changed.admin).toBe(false);
    expect(snapshotMenu({ names: ["A"], active: { name: "Gone", changed: false }, fades: {}, admin: true }).active).toBeNull();
    expect(changed.canAdd).toBe(false);
  });
  it("adds and copies no more past the desk's limit", () => {
    const names = Array.from({ length: 256 }, (_, i) => `Snapshot ${i + 1}`);
    const m = snapshotMenu({ names, active: { name: "Snapshot 1", changed: false }, fades: {}, admin: true });
    expect(m.canAdd).toBe(false);
    expect(m.addTip).toContain("at most 256 snapshots");
    expect(m.canCopy).toBe(false);
    expect(snapshotMenu({ names: names.slice(1), active: null, fades: {}, admin: true }).canAdd).toBe(true);
  });
});

describe("footer", () => {
  it("names the sources and the in-ears", () => {
    expect(sourcesLine({ sources: ["Stage box A", "Vesper"] })).toBe("Stage box A · Vesper");
    expect(sourcesLine({ sources: [] })).toBeNull();
    expect(iemLine({ iem: { channels: 22, phones: 3 } })).toBe("In-ears: 22 channels · 3 phones listening");
    expect(iemLine({ iem: { channels: 1, phones: 0 } })).toBe("In-ears: 1 channel · no phones listening");
    expect(iemLine({ iem: { channels: 0, phones: 2 } })).toBeNull();
    expect(iemLine(null)).toBeNull();
  });
});
