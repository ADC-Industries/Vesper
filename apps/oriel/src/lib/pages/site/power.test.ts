import { describe, expect, it } from "vitest";
import type { MosaicBox, MosaicState } from "$protocol";
import { boxPowerNote, daysText, eventsOf, nextText, parseTime, powerBoxes, powerStatus, rowsOf, sampleRows, scheduleText, timeText, toggleDay, whenText } from "./power";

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
