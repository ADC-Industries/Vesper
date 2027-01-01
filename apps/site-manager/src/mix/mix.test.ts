import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PackChannel, PackMix, PackState } from "$protocol";
import { MAX_DB, OFF_DB, dbOf, dbText, findMe, lessOthers, meFirst, meterOf, moreMe, panText, toggled, travelOf } from "./levels";
import { Line, type LineState, SILENT_MS, type Socket } from "./line";
import { Mixer } from "./mixer";

const ch = (n: number, name: string, level = -10, more: Partial<PackChannel> = {}): PackChannel => ({ n, name, on: true, level, pan: 0, ...more });
const mix = (over: Partial<PackMix> = {}): PackMix => ({
  bus: 3,
  name: "Pack 3",
  stereo: true,
  level: -2,
  mute: false,
  channels: [ch(1, "Kick"), ch(2, "Bass"), ch(5, "Vocal", -4), ch(6, "Click", -8, { on: false })],
  ...over,
});
const state = (done: number, m: PackMix | null = mix()): PackState => ({ name: "Tablet", running: true, packs: [{ bus: 3, name: "Pack 3" }], mix: m, done });

describe("a fader", () => {
  it("has 0 dB at three quarters, off at the very bottom, and goes there and back", () => {
    expect([travelOf(MAX_DB), travelOf(0), travelOf(-20), travelOf(OFF_DB)]).toEqual([100, 75, 25, 0]);
    expect(travelOf(-100)).toBe(1);
    expect([dbOf(100), dbOf(75), dbOf(0), dbOf(0.5)]).toEqual([10, 0, OFF_DB, OFF_DB]);
    for (const d of [8, 2.4, -3.6, -19.5, -33, -55]) expect(dbOf(travelOf(d))).toBeCloseTo(d, 5);
  });
  it("reads out levels, places and meters", () => {
    expect([dbText(2), dbText(-3.64), dbText(0), dbText(OFF_DB), dbText(-3, false)]).toEqual(["+2.0", "−3.6", "0.0", "Off", "Off"]);
    expect([panText(0), panText(-0.25), panText(0.6)]).toEqual(["Middle", "Left 25%", "Right 60%"]);
    expect([meterOf(null), meterOf(-90), meterOf(-30), meterOf(3)]).toEqual([0, 0, 50, 100]);
  });
});

describe("the musician's own channel", () => {
  const m = mix();
  it("is found where the desk moved it, or by its place once renamed", () => {
    expect(findMe(m.channels, null)).toBeNull();
    expect(findMe(m.channels, { n: 2, name: "Bass" })?.n).toBe(2);
    expect(findMe(m.channels, { n: 1, name: "Bass" })?.n).toBe(2);
    expect(findMe(m.channels, { n: 2, name: "Bass DI" })?.n).toBe(2);
    expect(findMe(m.channels, { n: 40, name: "Tuba" })).toBeNull();
    expect(meFirst(m.channels, m.channels[1]!).map((c) => c.name)).toEqual(["Bass", "Kick", "Vocal", "Click"]);
    expect(meFirst(m.channels, null).map((c) => c.n)).toEqual([1, 2, 5, 6]);
  });
  it("goes up with More me, is turned on, and at the top the others go down", () => {
    expect(moreMe(m, m.channels[1]!)).toEqual([{ n: 2, level: -8 }]);
    expect(moreMe(m, ch(2, "Bass", 9))).toEqual([{ n: 2, level: 10 }]);
    expect(moreMe(m, ch(2, "Bass", -6, { on: false }))).toEqual([{ n: 2, on: true, level: -6 }]);
    expect(moreMe(m, ch(2, "Bass", OFF_DB))).toEqual([{ n: 2, on: true, level: -20 }]);
    expect(moreMe(m, ch(2, "Bass", 10))).toEqual(lessOthers(m, m.channels[1]!));
  });
  it("stays with Less everyone else, as do the ones off or very quiet", () => {
    expect(lessOthers(m, m.channels[1]!)).toEqual([{ n: 1, level: -12 }, { n: 5, level: -6 }]);
    expect(lessOthers(mix({ channels: [ch(1, "Kick", -49), ch(2, "Snare", -70)] }), null)).toEqual([{ n: 1, level: -50 }]);
  });
  it("turned on again is heard", () => {
    expect(toggled(ch(1, "Kick"))).toEqual({ n: 1, on: false });
    expect(toggled(ch(1, "Kick", -6, { on: false }))).toEqual({ n: 1, on: true });
    expect(toggled(ch(1, "Kick", OFF_DB))).toEqual({ n: 1, on: true, level: -20 });
  });
});

describe("the open pack", () => {
  const level = (m: Mixer, n: number) => m.view()!.channels.find((c) => c.n === n)!.level;

  it("shows a change at once and sends the changes together", () => {
    const m = new Mixer();
    m.heard(state(0));
    expect(m.take()).toBeNull();
    m.change([{ n: 2, level: -5 }]);
    m.change([{ n: 2, level: -4, pan: 0.5 }]);
    m.change({ level: 1, mute: true });
    expect([level(m, 2), m.view()!.level, m.view()!.mute]).toEqual([-4, 1, true]);
    expect(m.take()).toEqual({ bus: 3, seq: 1, level: 1, mute: true, channels: [{ n: 2, level: -4, pan: 0.5 }] });
    expect(m.take()).toBeNull();
  });
  it("doesn't jump back to a state from before the change", () => {
    const m = new Mixer();
    m.heard(state(0));
    m.change([{ n: 2, level: -4 }]);
    m.take();
    m.heard(state(0));
    expect(level(m, 2)).toBe(-4);
    // The desk has it (or refused it): from here on its word holds.
    m.heard(state(1));
    expect(level(m, 2)).toBe(-10);
  });
  it("leaves a fader under a finger where it is while somebody else moves it", () => {
    const m = new Mixer();
    m.heard(state(0));
    m.hold("2 level");
    m.change([{ n: 2, level: -4 }]);
    m.take();
    const others = mix({ channels: [ch(1, "Kick", -30), ch(2, "Bass", -40)] });
    m.heard(state(1, others));
    expect([level(m, 2), level(m, 1)]).toEqual([-4, -30]);
    m.letGo("2 level");
    expect(level(m, 2)).toBe(-40);
  });
  it("starts anew with another pack and on a new connection", () => {
    const m = new Mixer();
    m.heard(state(0));
    m.change([{ n: 2, level: -4 }]);
    expect(m.open(5)).toEqual({ bus: 5, seq: 1, channels: [] });
    m.heard(state(1, mix({ bus: 5 })));
    expect([m.take(), level(m, 2)]).toEqual([null, -10]);
    m.change({ level: -9 });
    m.connected();
    expect([m.take(), m.view()!.level]).toEqual([null, -2]);
    m.change({ level: -9 });
    expect(m.take()!.seq).toBe(1);
    m.heard({ ...state(1, null), packs: [] });
    expect(m.view()).toBeNull();
  });
});

describe("the line", () => {
  class Fake implements Socket {
    onopen = null;
    onmessage: Socket["onmessage"] = null;
    onclose: Socket["onclose"] = null;
    sent: string[] = [];
    closed = false;
    send(t: string) {
      this.sent.push(t);
    }
    close() {
      this.closed = true;
    }
    says() {
      this.onmessage?.({ data: JSON.stringify({ type: "state", ...state(0) }) });
    }
  }
  let made: Fake[] = [];
  let states: LineState[] = [];
  let heard = 0;
  let line: Line;
  const last = () => made[made.length - 1]!;
  beforeEach(() => {
    vi.useFakeTimers();
    [made, states, heard] = [[], [], 0];
    line = new Line(() => (made.push(new Fake()), last()), { state: (s) => states.push(s), connected: () => {}, says: () => heard++ });
    line.start();
  });
  afterEach(() => {
    line.stop();
    vi.useRealTimers();
  });

  it("is on once something came, and comes back by itself", () => {
    line.send({ bus: 3, seq: 1, channels: [] });
    expect(last().sent).toEqual([]);
    last().says();
    expect([states, heard]).toEqual([["connecting", "on"], 1]);
    line.send({ bus: 3, seq: 1, channels: [] });
    expect(last().sent.length).toBe(1);
    last().onclose?.({ code: 1006 });
    expect(states[states.length - 1]).toBe("lost");
    vi.advanceTimersByTime(300);
    expect(made.length).toBe(2);
    last().says();
    expect(states[states.length - 1]).toBe("on");
  });
  it("takes silence for a lost connection", () => {
    last().says();
    vi.advanceTimersByTime(SILENT_MS - 1);
    expect(states[states.length - 1]).toBe("on");
    vi.advanceTimersByTime(1);
    expect(states[states.length - 1]).toBe("lost");
    expect(made[0]!.closed).toBe(true);
  });
  it("says why, asks an ended device's server less often, and at once when told", () => {
    last().onclose?.({ code: 4004 });
    expect(states[states.length - 1]).toBe("noDesk");
    vi.advanceTimersByTime(300);
    last().onclose?.({ code: 4003 });
    expect(states[states.length - 1]).toBe("ended");
    vi.advanceTimersByTime(9000);
    expect(made.length).toBe(2);
    line.now();
    expect(made.length).toBe(3);
    line.now();
    expect(made.length).toBe(3);
  });
});
