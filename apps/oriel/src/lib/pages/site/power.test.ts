import { describe, expect, it } from "vitest";
import type { MosaicBox, MosaicScreenPower, MosaicState } from "$protocol";
import { agoText, boxPowerNote, cecChoices, cecLocked, cecValue, daysText, pressMerger, TV_STEPS_MOST, tvControls, tvAskWords, tvNote, tvSoundText, tvStatus, tvVolumeAsk, tvVolumeControls, eventsOf, nextText, parseTime, powerBoxes, powerStatus, rowsOf, sampleRows, scheduleText, timeText, toggleDay, whenText } from "./power";

describe("display power", () => {
  it("reads and writes times", () => {
    expect(timeText(0)).toBe("00:00");
    expect(timeText(7 * 60 + 5)).toBe("07:05");
    expect(timeText(1439)).toBe("23:59");
    expect(parseTime("7:30")).toBe(450);
    expect(parseTime(" 22:00 ")).toBe(1320);
    expect(parseTime("24:00")).toBeNull();
    expect(parseTime("12:60")).toBeNull();
    expect(parseTime("noon")).toBeNull();
  });

  it("says days the short way", () => {
    expect(daysText([])).toBe("every day");
    expect(daysText([0, 1, 2, 3, 4, 5, 6])).toBe("every day");
    expect(daysText([0, 1, 2, 3, 4])).toBe("Mon–Fri");
    expect(daysText([6, 5])).toBe("Sat, Sun");
    expect(daysText([0, 2, 3, 4])).toBe("Mon, Wed–Fri");
  });

  it("says a schedule in time order", () => {
    expect(scheduleText([])).toBe("Always on");
    expect(
      scheduleText([
        { days: [0, 1, 2, 3, 4], minute: 1320, on: false },
        { days: [0, 1, 2, 3, 4], minute: 450, on: true },
      ]),
    ).toBe("Mon–Fri 07:30 on · Mon–Fri 22:00 off");
  });

  it("reads the server's times on its wall clock", () => {
    // 2026-11-29 is a Sunday, whatever this computer's zone.
    expect(whenText("2026-11-29T22:00:00-05:00")).toBe("Sun 22:00");
    expect(whenText("2026-11-30T07:30:00+01:00")).toBe("Mon 07:30");
    expect(nextText({ at: "2026-11-29T22:00:00-05:00", on: false })).toBe("Off at Sun 22:00");
    expect(nextText(null)).toBeNull();
  });

  it("shows what the display is and what is wanted", () => {
    expect(powerStatus({ on: true, state: "on" })).toEqual({ status: "ok", label: "On", title: undefined });
    expect(powerStatus({ on: false, state: "standby" }).status).toBe("off");
    expect(powerStatus({ on: false, state: "on", cec: true, cecPresent: true }).label).toBe("On (wanted off)");
    const p = powerStatus({ on: false, state: "unknown", problem: "the TV didn't answer" });
    expect(p).toEqual({ status: "warn", label: "Unknown", title: "the TV didn't answer" });
  });

  it("says what holds a box's power", () => {
    expect(boxPowerNote({ supported: false, on: true, schedule: [] })).toContain("update it");
    expect(boxPowerNote({ supported: true, on: true, schedule: [] })).toBe("Always on (no schedule)");
    const schedule = [{ days: [], minute: 1320, on: false }];
    expect(boxPowerNote({ supported: true, on: true, schedule, next: { at: "2026-11-29T22:00:00-05:00", on: false } })).toBe("On by the schedule · Off at Sun 22:00");
    expect(boxPowerNote({ supported: true, on: false, schedule, manual: true, manualUntil: "2026-11-30T07:30:00-05:00" })).toBe("Off by hand until Mon 07:30");
    expect(boxPowerNote({ supported: true, on: false, schedule: [], manual: true })).toBe("Off by hand");
  });

  it("edits a schedule as rows", () => {
    const rows = sampleRows();
    const { events, error } = eventsOf(rows);
    expect(error).toBeUndefined();
    expect(events[0]).toEqual({ days: [0, 1, 2, 3, 4, 5], minute: 450, on: true });
    expect(rowsOf(events)).toEqual(rows);
    expect(eventsOf([{ days: [], time: "25:00", on: true }]).error).toBe("Row 1: a time as HH:MM (00:00 to 23:59)");
    expect(toggleDay({ days: [0, 2], time: "08:00", on: true }, 1).days).toEqual([0, 1, 2]);
    expect(toggleDay({ days: [0, 2], time: "08:00", on: true }, 2).days).toEqual([0]);
  });

  it("offers the boxes with power for a schedule", () => {
    const box = (machine: string, extra: Partial<MosaicBox>): MosaicBox =>
      ({ machine, name: machine, health: "online", reachable: true, screens: [], ...extra }) as MosaicBox;
    const st = {
      managed: true,
      channels: [],
      boxes: [
        box("a", { power: { supported: true, on: true, schedule: [] } }),
        box("b", {}),
      ],
    } as MosaicState;
    expect(powerBoxes(st).map((b) => b.machine)).toEqual(["a"]);
    expect(powerBoxes(null)).toEqual([]);
  });
});

describe("a screen's TV over HDMI-CEC", () => {
  const p = (x: Partial<MosaicScreenPower> = {}): MosaicScreenPower => ({ on: true, manual: false, state: "on", cecPresent: true, cec: true, cecDevices: ["/dev/cec0"], ...x }) as MosaicScreenPower;
  const box = (caps: string[] = ["power", "tv"]) => ({ capabilities: caps, power: {} }) as unknown as Pick<MosaicBox, "capabilities" | "power">;

  it("offers off, auto and the box's devices, keeping a chosen one it no longer lists", () => {
    expect(cecChoices(p()).map((c) => c.value)).toEqual(["off", "auto", "/dev/cec0"]);
    expect(cecChoices(p({ cecDevices: [], cecSet: "/dev/cec2" })).map((c) => c.value)).toEqual(["off", "auto", "/dev/cec2"]);
    expect(cecValue(p({ cec: false, cecSet: "/dev/cec0" }))).toBe("off");
    expect(cecValue(p())).toBe("auto");
    expect(cecValue(p({ cecSet: "/dev/cec0" }))).toBe("/dev/cec0");
  });

  it("lets only the site's admins change the HDMI-CEC setting (the server's rule)", () => {
    expect(cecLocked(p(), "admin")).toBe(false);
    expect(cecLocked(p(), "operator")).toBe(true);
    expect(cecLocked(p(), "viewer")).toBe(true);
    expect(cecLocked(p(), undefined)).toBe(true);
    expect(cecLocked(p({ cecPresent: false, cec: false, cecDevices: [] }), "admin")).toBe(true);
  });

  it("says in one line why the TV buttons can't be used", () => {
    expect(tvControls(box(), p())).toEqual({ hidden: false, enabled: true, why: null });
    expect(tvControls({ capabilities: ["tv"] } as Pick<MosaicBox, "capabilities" | "power">, p()).hidden).toBe(true);
    expect(tvControls(box(), null).hidden).toBe(true);
    expect(tvControls(box(["power"]), p()).why).toContain("update it");
    expect(tvControls(box(), p({ cecPresent: false, cecDevices: [] })).why).toContain("No HDMI-CEC adapter");
    expect(tvControls(box(), p({ cec: false })).why).toContain("an admin");
    expect(tvControls(box(), p({ cecPresent: false })).why).toContain("chooses one");
  });

  it("lets the TV's volume keys be pressed where the box's version can (tvVolume)", () => {
    expect(tvVolumeControls(box(["power", "tv", "tvVolume"]), p())).toEqual({ enabled: true, why: null });
    expect(tvVolumeControls(box(), p())).toEqual({ enabled: false, why: "This box's version can't change TV volume: update it." });
    // Where the TV row already says why (CEC off, no adapter), nothing more.
    expect(tvVolumeControls(box(["power", "tv", "tvVolume"]), p({ cec: false }))).toEqual({ enabled: false, why: null });
    expect(tvVolumeControls(box(["power", "tvVolume"]), p())).toEqual({ enabled: false, why: null });
    expect(tvVolumeControls(box(["power", "tv", "tvVolume"]), null).enabled).toBe(false);
  });

  it("keeps the volume keys off while the TV says standby or turning off (it takes no keys then)", () => {
    const caps = box(["power", "tv", "tvVolume"]);
    expect(tvVolumeControls(caps, p({ tv: { power: "standby" } }))).toEqual({ enabled: false, why: "The TV is off (standby): turn it on first." });
    expect(tvVolumeControls(caps, p({ tv: { power: "turningOff" } }))).toEqual({ enabled: false, why: "The TV is turning off." });
    expect(tvVolumeControls(caps, p({ tv: { power: "turningOn" } })).enabled).toBe(true);
    expect(tvVolumeControls(caps, p({ tv: { power: "on" } })).enabled).toBe(true);
    // No answer: the keys may still work, as before.
    expect(tvVolumeControls(caps, p({ tv: {} })).enabled).toBe(true);
  });

  it("sends Vol + / Vol − presses as one ask with steps, at most 20", () => {
    expect(TV_STEPS_MOST).toBe(20);
    expect(tvVolumeAsk(1)).toEqual({ volume: "up" });
    expect(tvVolumeAsk(-1)).toEqual({ volume: "down" });
    expect(tvVolumeAsk(3)).toEqual({ volume: "up", steps: 3 });
    expect(tvVolumeAsk(-25)).toEqual({ volume: "down", steps: 20 });
    expect(tvVolumeAsk(0)).toBeNull();
  });

  it("merges presses made while an ask is on its way into one next ask", async () => {
    const sent: number[] = [];
    const busy: boolean[] = [];
    const answers: (() => void)[] = [];
    const press = pressMerger(
      (net) => {
        sent.push(net);
        return new Promise<void>((r) => answers.push(r));
      },
      (on) => busy.push(on),
    );
    const first = press(1);
    expect(sent).toEqual([1]);
    expect(busy).toEqual([true]);
    // Four more clicks (one down) while the first is on its way: nothing sent yet.
    void press(1);
    void press(1);
    void press(-1);
    void press(1);
    expect(sent).toEqual([1]);
    answers.shift()!();
    await Promise.resolve();
    await Promise.resolve();
    expect(sent).toEqual([1, 2]);
    answers.shift()!();
    await first;
    expect(sent).toEqual([1, 2]);
    expect(busy).toEqual([true, false]);
    // Presses that cancel out while one is on its way send nothing more.
    const again = press(-1);
    void press(1);
    void press(-1);
    expect(sent).toEqual([1, 2, -1]);
    answers.shift()!();
    await again;
    expect(sent).toEqual([1, 2, -1]);
    expect(busy).toEqual([true, false, true, false]);
  });

  it("starts afresh after an ask that failed", async () => {
    const sent: number[] = [];
    let fail = true;
    const press = pressMerger(
      async (net) => {
        sent.push(net);
        if (fail) throw new Error("refused");
      },
      () => {},
    );
    await press(1);
    fail = false;
    await press(-1);
    expect(sent).toEqual([1, -1]);
  });

  it("names what a TV ask does, for its error line", () => {
    expect(tvAskWords({ input: true })).toBe("Switching the TV to this input");
    expect(tvAskWords({ power: "standby" })).toBe("Turning the TV off (standby)");
    expect(tvAskWords({ power: "on" })).toBe("Turning the TV on");
    expect(tvAskWords({ volume: "up" })).toBe("Turning the TV's volume up");
    expect(tvAskWords({ volume: "down", steps: 3 })).toBe("Turning the TV's volume down");
    expect(tvAskWords({ mute: "toggle" })).toBe("Muting or unmuting the TV");
    expect(tvAskWords({ mute: true })).toBe("Muting the TV");
    expect(tvAskWords({ mute: false })).toBe("Unmuting the TV");
  });

  it("says the TV's volume and mute where it reports them, and plainly when it doesn't", () => {
    expect(tvSoundText({ power: "on", volume: 35, muted: false } as never)).toBe("Volume 35");
    expect(tvSoundText({ power: "on", volume: 0 } as never)).toBe("Volume 0");
    expect(tvSoundText({ power: "on", volume: 35, muted: true } as never)).toBe("Muted");
    expect(tvSoundText({ power: "on", muted: true } as never)).toBe("Muted");
    expect(tvSoundText({ power: "on" } as never)).toBe("This TV doesn't report its volume");
    expect(tvSoundText({ power: "standby" } as never)).toBe("This TV doesn't report its volume");
    expect(tvSoundText({ power: "on", muted: false } as never)).toBe("Not muted · this TV doesn't report its volume");
    // Not asked yet, or no answer at all: nothing said about its sound.
    expect(tvSoundText(null)).toBe(null);
    expect(tvSoundText({ error: "the TV didn't answer" } as never)).toBe(null);
  });

  it("shows the TV's power and what happened lately", () => {
    expect(tvStatus(null).label).toBe("Not asked yet");
    expect(tvStatus({ power: "on" } as never)).toEqual({ status: "ok", label: "On" });
    expect(tvStatus({ power: "turningOff" } as never)).toEqual({ status: "warn", label: "Turning off" });
    expect(tvStatus({ error: "no answer from the TV" } as never)).toMatchObject({ status: "warn", label: "No answer", title: "no answer from the TV" });
    expect(agoText(100, 103)).toBe("just now");
    expect(agoText(100, 140)).toBe("40 s ago");
    expect(agoText(0, 7200)).toBe("2 h ago");
    expect(tvNote(null, 0)).toBe("");
    expect(tvNote({ power: "on", was: "standby", changedAt: 1000, asked: "input", askedAt: 1000 } as never, 1120)).toBe("Asked to switch to this input 2 min ago · was Standby, changed 2 min ago");
  });
});
