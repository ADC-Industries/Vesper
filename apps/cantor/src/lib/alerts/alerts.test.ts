import { describe, expect, it } from "vitest";
import type { DeskView } from "../console/desk";
import { alertsOf, leftText, stripText, whenText } from "./alerts";

const at = new Date(2026, 11, 20, 10, 42).getTime();
const stopped = { id: 5, recording: "Evening", started: true, atMs: at, why: "No space left on device (os error 28)", freeBytes: 12_000_000, keptSeconds: 754 };
const desk = {
  channels: [{ name: "Ch 1" }, { name: "Kick" }, { name: "Lead vocal" }],
  aux: [{ name: "Drummer" }],
  groups: [],
  matrix: [],
  fx: [{ name: "FX 1" }],
} as unknown as DeskView;

describe("a recording that stopped by itself", () => {
  it("says which, since when, why, what was kept and what to do", () => {
    const [a, ...rest] = alertsOf({ recordingStopped: stopped, problems: [] }, null, at + 1000);
    expect(rest).toEqual([]);
    expect(a).toMatchObject({ key: "stopped", level: "error", dismiss: 5 });
    expect(a!.title).toBe(`Recording STOPPED at ${whenText(at, at)}`);
    expect(a!.text).toBe("The recording “Evening” stopped by itself. About the first 12:34 was kept. The server's disk is full (12.0 MB free): free some space, then press Record again.");
    expect(a!.detail).toContain("No space left on device");
  });

  it("doesn't call a disk with room full, and says when it is gone", () => {
    const text = (more: object) => alertsOf({ recordingStopped: { ...stopped, ...more }, problems: [] }, null)[0]!.text;
    expect(text({ freeBytes: 80e9 })).toContain("Check the server's disk for recordings, then press Record again.");
    expect(text({ freeBytes: undefined })).toContain("can't be reached: check that its disk is connected");
    expect(text({ keptSeconds: undefined })).not.toContain("kept");
    expect(text({ keptSeconds: 0 })).toContain("Little or nothing of it was kept.");
  });

  it("says one that never started, also without a name", () => {
    const [a] = alertsOf({ recordingStopped: { ...stopped, started: false, recording: "", keptSeconds: undefined }, problems: [] }, null, at);
    expect(a!.title).toContain("Recording did NOT start");
    expect(a!.text).toMatch(/^The recording couldn't start\. /);
  });

  it("names the day once it isn't today", () => {
    expect(whenText(at, at + 86_400_000)).toContain("20");
    expect(whenText(at, at + 86_400_000)).not.toBe(whenText(at, at));
  });
});

describe("a desk that was started again", () => {
  const restarted = { id: 9, atMs: at, recording: { before: "Evening", now: "Evening 2" }, stopped: ["soundcheck" as const] };

  it("says what became of the recording and what is stopped", () => {
    const [a, ...rest] = alertsOf({ restarted, problems: [] }, null, at + 1000);
    expect(rest).toEqual([]);
    expect(a).toMatchObject({ key: "restarted", level: "warning", dismiss: 9 });
    expect(a!.title).toContain(whenText(at, at));
    expect(a!.text).toBe("The recording “Evening” was cut off and goes on as “Evening 2”. The soundcheck was stopped: the stage is live. Talk and solo are off.");
  });

  it("comes after a recording that couldn't be started again", () => {
    const list = alertsOf({ recordingStopped: { ...stopped, started: false }, restarted: { ...restarted, recording: { before: "Evening" }, stopped: [] }, problems: [] }, null, at);
    expect(list.map((a) => a.key)).toEqual(["stopped", "restarted"]);
    expect(list[1]!.text).toContain("couldn't be started again");
  });
});

describe("what is wrong now", () => {
  it("is nothing without a status or a problem", () => {
    expect(alertsOf(null, null)).toEqual([]);
    expect(alertsOf({ problems: [] }, null)).toEqual([]);
  });

  it("comes worst first, one banner a kind", () => {
    const list = alertsOf(
      {
        recordingStopped: { ...stopped, freeBytes: 80e9 },
        problems: [
          { kind: "pluginFailed", strip: "channel 3", plugin: "Warm Comp", error: "no plugin" },
          { kind: "recordingTrouble", recording: "Late", error: "slow" },
          { kind: "diskLow", recording: "Late", freeBytes: 2_800_000_000 },
          { kind: "notSaved", file: "desk.json", error: "Permission denied" },
          { kind: "notSaved", file: "snapshots.json", error: "Permission denied" },
        ],
      },
      desk,
    );
    expect(list.map((a) => a.key)).toEqual(["stopped", "saved", "disk", "trouble", "plugins"]);
    expect(list.filter((a) => a.dismiss !== undefined).map((a) => a.key)).toEqual(["stopped"]);
    expect(list[1]!.detail).toBe("desk.json: Permission denied\nsnapshots.json: Permission denied");
    expect(list[4]!.text).toBe("“Warm Comp” on channel 3 (Lead vocal). That channel plays without it, and maybe without its other plugins too.");
  });

  it("says that the network outputs wait for the server's IDN Node", () => {
    const text = (nodeHere: boolean) => alertsOf({ problems: [{ kind: "waitingForNode", nodeHere }] }, desk)[0]!;
    expect(text(false)).toMatchObject({ key: "node", level: "error" });
    expect(text(false).text).toContain("nothing is sent unencrypted");
    expect(text(true).text).toContain("tries again every minute");
    // Before what is less urgent than silence.
    const list = alertsOf({ problems: [{ kind: "notSaved", file: "desk.json", error: "x" }, { kind: "waitingForNode", nodeHere: false }] }, desk);
    expect(list.map((a) => a.key)).toEqual(["node", "saved"]);
  });

  it("names a few plugins and counts the rest", () => {
    const p = (strip: string, plugin?: string) => ({ kind: "pluginFailed" as const, strip, ...(plugin ? { plugin } : {}), error: "x" });
    const text = (...l: ReturnType<typeof p>[]) => alertsOf({ problems: l }, desk)[0]!.text;
    expect(text(p("aux 1", "A"), p("fx 1", "B"), p("main", "C"), p("group 2", "D"), p("matrix 1", "E"))).toBe(
      "“A” on aux 1 (Drummer), “B” on FX 1, “C” on the main mix and 2 more. The sound goes on there without them, and maybe without the other plugins there too.",
    );
    expect(text(p("aux 1", "A"))).toBe("“A” on aux 1 (Drummer). That bus plays without it, and maybe without its other plugins too.");
    expect(text(p(""))).toBe("The desk's plugins. The sound goes on without them.");
    expect(text(p("channel 2"))).toBe("The plugins on channel 2 (Kick). The sound goes on without them.");
  });

  it("says that the disk can't keep up, unless that recording stopped", () => {
    const late = { kind: "recordingLate" as const, recording: "Evening" };
    expect(alertsOf({ problems: [late] }, null)[0]).toMatchObject({ key: "late", level: "warning" });
    expect(alertsOf({ recordingStopped: { ...stopped, recording: "Evening" }, problems: [late] }, null).map((a) => a.key)).toEqual(["stopped"]);
  });

  it("says what is wrong with the sound in the desk's words, the worst in front", () => {
    const p = (problem: string, error: string) => ({ kind: "sound" as const, problem, error });
    const [a] = alertsOf({ problems: [p("plugins_late", "channel 3 is late"), p("sound_missing", "12 ms of STAGE were missing")] }, desk);
    expect(a).toMatchObject({ key: "sound", title: "Sound is missing from a source", text: "12 ms of STAGE were missing. And 1 more." });
    expect(a!.detail).toBe("12 ms of STAGE were missing\nchannel 3 is late");
    expect(alertsOf({ problems: [p("new_one", "Something.")] }, desk)[0]!.text).toBe("Something.");
  });

  it("shows a strip it doesn't know as the desk names it", () => {
    expect(stripText("stream", desk)).toBe("stream");
    expect(stripText("channel 1", null)).toBe("channel 1");
  });
});

describe("the disk getting full while a recording runs", () => {
  const low = { kind: "diskLow" as const, recording: "Evening", freeBytes: 2_800_000_000 };

  it("says what is at risk, how long it lasts and what to do", () => {
    const [a] = alertsOf({ problems: [low] }, null, at, 384_000);
    expect(a).toMatchObject({ key: "disk", level: "warning" });
    expect(a!.dismiss).toBeUndefined();
    expect(a!.text).toBe("The recording “Evening” will stop when it is full. 2.8 GB left, about 2 h 1 min at this rate. Free some space on the server now.");
    expect(alertsOf({ problems: [low] }, null, at)[0]!.text).toContain("2.8 GB left. Free some space");
    expect(alertsOf({ problems: [{ ...low, freeBytes: 0 }] }, null, at, 384_000)[0]!.text).toContain("left, less than a minute at this rate.");
    expect(alertsOf({ problems: [{ kind: "diskLow", recording: "Evening" }] }, null, at, 384_000)[0]!.text).toBe(
      "The recording “Evening” will stop when it is full. Free some space on the server now.",
    );
  });

  it("gives way to a recording that stopped on the same full disk", () => {
    const keys = (s: object) => alertsOf({ recordingStopped: { ...stopped, ...s }, problems: [low] }, null).map((a) => a.key);
    expect(keys({})).toEqual(["stopped"]);
    expect(keys({ recording: "Other" })).toEqual(["stopped"]);
    expect(keys({ recording: "Other", freeBytes: 80e9 })).toEqual(["stopped", "disk"]);
  });

  it("rounds the time left down", () => {
    expect([59, 60, 3599, 3600, 7859].map(leftText)).toEqual(["less than a minute", "1 min", "59 min", "1 h", "2 h 10 min"]);
  });
});
