import { describe, expect, it, vi } from "vitest";
import type { CantorVoice, CantorVoiceDevice } from "$protocol";
import {
  coalesce,
  dateValue,
  dbText,
  deviceLists,
  comeBack,
  deviceStatus,
  expiryOf,
  iemMixes,
  listeningName,
  mixChannelCmd,
  sendsNeedConfirm,
  sendsWarning,
  talkMicChannel,
  toggleAux,
  toggleMix,
  type IemMix,
} from "./devices";

const dev = (id: string, name: string, more: Partial<CantorVoiceDevice> = {}): CantorVoiceDevice => ({
  id,
  name,
  user: `phone:${id}`,
  state: "active",
  createdMs: 1,
  onExpiry: "archive",
  muted: false,
  mixes: [],
  talking: false,
  ...more,
});

const voice = (devices: CantorVoiceDevice[]): CantorVoice => ({
  available: true,
  channel: "Talkback",
  latency: "standard",
  setUp: true,
  sends: { aux: [], main: false, stream: false },
  devices,
});

describe("device lists", () => {
  it("splits the archived off and sorts by name", () => {
    const v = voice([dev("b", "Keys"), dev("a", "Drums"), dev("c", "Bass", { state: "archived" }), dev("d", "Alto", { state: "pending" })]);
    const l = deviceLists(v);
    expect(l.live.map((d) => d.name)).toEqual(["Alto", "Drums", "Keys"]);
    expect(l.archived.map((d) => d.name)).toEqual(["Bass"]);
    expect(deviceLists(null)).toEqual({ live: [], archived: [] });
  });

  it("says each state in words", () => {
    expect(deviceStatus(dev("a", "A", { state: "pending", codeExpiresMs: 100 }), 50)).toMatch(/Waiting/);
    expect(deviceStatus(dev("a", "A", { state: "pending", codeExpiresMs: 100 }), 200)).toMatch(/ran out/);
    expect(deviceStatus(dev("a", "A", { state: "archived" }))).toMatch(/Archived/);
    // Back on with its sign-in when it had paired; a new code when it never did.
    expect(comeBack(dev("a", "A", { state: "archived", pairedMs: 1 }))).toBe("reactivate");
    expect(comeBack(dev("a", "A", { state: "archived", pairedMs: undefined }))).toBe("code");
    expect(deviceStatus(dev("a", "A", { muted: true, talking: true }))).toMatch(/Muted/);
    expect(deviceStatus(dev("a", "A", { talking: true }))).toBe("Talking");
    expect(deviceStatus(dev("a", "A"))).toBe("Paired");
  });
});

describe("expiry dates", () => {
  it("round-trips a local date, the end of that day", () => {
    const ms = expiryOf("2027-03-14")!;
    const d = new Date(ms);
    expect([d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes()]).toEqual([2027, 2, 14, 23, 59]);
    expect(dateValue(ms)).toBe("2027-03-14");
  });
  it("takes none and refuses what isn't a date", () => {
    expect(expiryOf("")).toBeNull();
    expect(expiryOf("14/03/2027")).toBeUndefined();
    expect(dateValue(undefined)).toBe("");
  });
});

describe("sends", () => {
  const none = { aux: [], main: false, stream: false };
  it("asks first only when the main mix or the stream goes on", () => {
    expect(sendsNeedConfirm(none, { ...none, aux: [1] })).toBe(false);
    expect(sendsNeedConfirm(none, { ...none, main: true })).toBe(true);
    expect(sendsNeedConfirm(none, { ...none, stream: true })).toBe(true);
    expect(sendsNeedConfirm({ ...none, main: true }, { ...none, main: true, aux: [2] })).toBe(false);
    expect(sendsNeedConfirm({ ...none, main: true }, none)).toBe(false);
  });
  it("names what goes on in the warning", () => {
    expect(sendsWarning({ ...none, main: true, stream: true }, none)).toContain("the main mix (the PA) and the stream");
    expect(sendsWarning({ ...none, stream: true }, { ...none, main: true })).toContain("heard in the stream.");
  });
  it("toggles aux buses, sorted", () => {
    expect(toggleAux([3], 1, true)).toEqual([1, 3]);
    expect(toggleAux([1, 3], 3, false)).toEqual([1]);
  });
});

const desk = {
  settings: {
    channels: [
      { name: "Kick", iem: true },
      { name: "Keys", iem: true },
      { name: "Pastor", iem: false },
      { name: "Talkback", iem: true },
    ],
    talkback: { channel: 4 },
    iem_mixes: [
      { id: "drums", name: "Drums", master_db: -2, channels: { "1": { level_db: -3, pan: 0, mute: false }, "2": { level_db: -10, pan: 0.5, mute: true } } },
      { id: "keys", name: "Keys", channels: {} },
    ],
  },
  iem: { mixes: [{ id: "drums", who: [{ name: "Drummer", user: "phone:a" }] }] },
};

describe("in-ear mixes", () => {
  it("reads the marked channels, their levels and who listens", () => {
    const m = iemMixes(desk, [talkMicChannel(desk)]);
    expect(m.map((x) => x.id)).toEqual(["drums", "keys"]);
    const [drums, keys] = m as [IemMix, IemMix];
    expect(drums.masterDb).toBe(-2);
    expect(drums.channels).toEqual([
      { n: 1, name: "Kick", on: true, levelDb: -3, pan: 0, mute: false },
      { n: 2, name: "Keys", on: true, levelDb: -10, pan: 0.5, mute: true },
    ]);
    expect(keys.channels.every((c) => !c.on)).toBe(true);
    expect(drums.who).toEqual([{ name: "Drummer", user: "phone:a" }]);
    expect(keys.who).toEqual([]);
    expect(iemMixes(null)).toEqual([]);
  });
  it("makes iem_mix for a channel", () => {
    expect(mixChannelCmd("drums", 2, { levelDb: -6.04 })).toEqual({ cmd: "iem_mix", body: { id: "drums", channels: { "2": { level_db: -6 } } } });
    expect(mixChannelCmd("drums", 2, { mute: true })).toEqual({ cmd: "iem_mix", body: { id: "drums", channels: { "2": { mute: true } } } });
    expect(mixChannelCmd("drums", 2, null)).toEqual({ cmd: "iem_mix", body: { id: "drums", channels: { "2": null } } });
    expect(mixChannelCmd("drums", 1, { levelDb: 40 }).body).toEqual({ id: "drums", channels: { "1": { level_db: 10 } } });
  });
  it("names the mix a phone listens to, ticks mixes in the desk's order", () => {
    const m = iemMixes(desk);
    expect(listeningName(dev("a", "A", { listening: "drums" }), m)).toBe("Drums");
    expect(listeningName(dev("a", "A"), m)).toBe("");
    expect(toggleMix(["keys"], "drums", true, m)).toEqual(["drums", "keys"]);
    expect(toggleMix(["drums", "keys"], "drums", false, m)).toEqual(["keys"]);
  });
  it("writes levels", () => {
    expect(dbText(-6)).toBe("−6.0");
    expect(dbText(2.25)).toBe("+2.3");
    expect(dbText(0)).toBe("0.0");
    expect(dbText(-120)).toBe("−∞");
  });
});

describe("coalesce", () => {
  it("runs at once, then once per gap for a burst of kicks, and drops one put off when stopped", () => {
    vi.useFakeTimers();
    try {
      let runs = 0;
      const c = coalesce(() => runs++, 250);
      c.kick();
      expect(runs).toBe(1);
      c.kick();
      c.kick();
      c.kick();
      expect(runs).toBe(1);
      vi.advanceTimersByTime(249);
      expect(runs).toBe(1);
      vi.advanceTimersByTime(1);
      expect(runs).toBe(2);
      vi.advanceTimersByTime(1000);
      expect(runs).toBe(2);
      c.kick();
      expect(runs).toBe(3);
      c.kick();
      c.stop();
      vi.advanceTimersByTime(1000);
      expect(runs).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });
});
