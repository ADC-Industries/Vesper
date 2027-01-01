import { describe, expect, it } from "vitest";
import {
  channelsInUse,
  clockNow,
  clockText,
  defaultSection,
  editBlocked,
  isLive,
  keepLive,
  pairsFor,
  peaksPath,
  readRecord,
  readSoundcheck,
  recordStart,
  sectionLoop,
  sizeText,
  snapshotFromRecording,
  snapshotNameFor,
  soundcheck,
  soundcheckAt,
  startedText,
  stopCommands,
  transport,
  wavePath,
} from "./recordings";

// The desk's state as IDN's desk gives it (shapes seen on IDN v0.4.32-Beta67; synthetic names).
const recording = {
  record: { bytes: 776192, dropped_blocks: 0, lag_s: 0.02, error: null, folder: "Rehearsal", format: "float32", markers: [], path: "/x/Recordings/Rehearsal", position_s: 1.25, running_s: 1.01, seconds: 1.0107, start_site_ns: null, tracks: 4 },
  soundcheck: null,
};
const checking = {
  record: null,
  soundcheck: {
    ended: false,
    error: null,
    inputs: [1, 2, 3, 4],
    live: [false, true, false, false],
    loop: false,
    name: "Rehearsal",
    playing: true,
    position: 0.98,
    seconds: 2.025,
    section: { from: 0.2, speed: 0.5, to: 1.2 },
    tracks: ["Tone A → In 1", "Tone B → In 2", "Ch 3 → In 3", "Ch 4 → In 4"],
    underruns: 0,
  },
};

describe("the desk's recording and soundcheck", () => {
  it("reads the recording being made and the soundcheck defensively", () => {
    expect(readRecord(recording)).toEqual({ name: "Rehearsal", position: 1.25, seconds: 1.0107, bytes: 776192, tracks: 4, dropped: 0, lag: 0.02, error: null });
    expect(readRecord(checking)).toBeNull();
    expect(readRecord(null)).toBeNull();
    expect(readRecord({ record: { seconds: 3 } })).toBeNull();
    const s = readSoundcheck(checking)!;
    expect(s.name).toBe("Rehearsal");
    expect(s.section).toEqual({ from: 0.2, to: 1.2, speed: 0.5 });
    expect(isLive(s, 2)).toBe(true);
    expect(isLive(s, 1)).toBe(false);
    expect(isLive(s, 30)).toBe(false);
    expect(readSoundcheck(recording)).toBeNull();
    expect(readSoundcheck({ soundcheck: { name: "X", live: "no" } })!.live).toEqual([]);
  });

  it("counts the clocks on between reads", () => {
    expect(clockNow(10, 1000, 3500)).toBe(12.5);
    expect(clockNow(10, 3500, 1000)).toBe(10);
    const s = readSoundcheck(checking)!;
    // At 0.5× from 0.98: 0.5 s later at 1.23, past the section's end (1.2): turned to 0.23.
    expect(soundcheckAt(s, 0, 500)).toBeCloseTo(0.23, 5);
    expect(soundcheckAt({ ...s, playing: false }, 0, 5000)).toBe(0.98);
    expect(soundcheckAt({ ...s, section: null }, 0, 500)).toBeCloseTo(1.48, 5);
    expect(soundcheckAt({ ...s, section: null, loop: true }, 0, 2000)).toBeCloseTo(2.98 - 2.025, 5);
    expect(soundcheckAt({ ...s, section: null }, 0, 60_000)).toBe(2.025);
  });

  it("says lengths, sizes and dates in words", () => {
    expect(clockText(7)).toBe("0:07");
    expect(clockText(123.9)).toBe("2:03");
    expect(clockText(3723)).toBe("1:02:03");
    expect(clockText(-1)).toBe("0:00");
    expect(sizeText(1_967_989)).toBe("2.0 MB");
    expect(sizeText(340_000_000)).toBe("340 MB");
    expect(sizeText(6_930_000_000)).toBe("6.9 GB");
    expect(sizeText(512)).toBe("512 bytes");
    expect(sizeText(null)).toBe("—");
    expect(startedText("2026-12-16 04.40")).toBe("2026-12-16 04:40");
    expect(startedText(null)).toBe("—");
  });
});

describe("the commands", () => {
  it("records the channels chosen (every one on the desk: the desk's own default)", () => {
    const inUse = channelsInUse([
      { n: 1, parked: false },
      { n: 2, parked: true },
      { n: 3, parked: false },
    ]);
    expect(inUse).toEqual([1, 3]);
    expect(recordStart([3, 1], inUse)).toEqual({ cmd: "record_start", body: { channels: null } });
    expect(recordStart([3], inUse, "  Sunday ")).toEqual({ cmd: "record_start", body: { channels: [3], name: "Sunday" } });
    expect(recordStart([5, 2], inUse)).toEqual({ cmd: "record_start", body: { channels: [2, 5] } });
  });

  it("drives the soundcheck as IDN's desk takes it", () => {
    expect(soundcheck("Sunday")).toEqual({ cmd: "soundcheck", body: { name: "Sunday" } });
    expect(soundcheck(null)).toEqual({ cmd: "soundcheck", body: {} });
    expect(transport("play")).toEqual({ cmd: "soundcheck_transport", body: { action: "play" } });
    expect(transport("locate", 90.5)).toEqual({ cmd: "soundcheck_transport", body: { action: "locate", seconds: 90.5 } });
    expect(transport("locate", -3).body).toEqual({ action: "locate", seconds: 0 });
    expect(transport("loop", true).body).toEqual({ action: "loop", on: true });
    expect(stopCommands().map((c) => c.body)).toEqual([{ action: "pause" }, { action: "locate", seconds: 0 }]);
    expect(keepLive(3, true)).toEqual({ cmd: "soundcheck_live", body: { n: 3, live: true } });
    expect(sectionLoop({ from: 30, to: 45.5, speed: 0.75 })).toEqual({ cmd: "soundcheck_loop", body: { from: 30, to: 45.5, speed: 0.75, on: true } });
    expect(sectionLoop({ from: 45, to: 30, speed: 0.2 }).body).toEqual({ from: 30, to: 45, speed: 0.5, on: true });
    expect(sectionLoop({ from: 1, to: 2, speed: 3 }).body).toMatchObject({ speed: 1.5 });
    expect(sectionLoop(null)).toEqual({ cmd: "soundcheck_loop", body: { on: false } });
    expect(defaultSection(100, 4512)).toEqual({ from: 100, to: 130 });
    expect(defaultSection(4510, 4512)).toEqual({ from: 4510, to: 4512 });
  });

  it("saves the desk as a recording started under a new snapshot name", () => {
    expect(snapshotFromRecording("2026-12-13 09.58", " As Sunday ")).toEqual({
      cmd: "snapshot_from_recording",
      body: { recording: "2026-12-13 09.58", name: "As Sunday" },
    });
    expect(snapshotNameFor("Sunday", ["Band"])).toBe("As Sunday");
    expect(snapshotNameFor("Sunday", ["As Sunday", "As Sunday (2)"])).toBe("As Sunday (3)");
    const long = "x".repeat(80);
    expect(snapshotNameFor(long, []).length).toBe(64);
    expect(snapshotNameFor(long, [`As ${long}`.slice(0, 64)]).length).toBeLessThanOrEqual(64);
  });
});

describe("waveforms and the list", () => {
  it("asks for peaks and draws them", () => {
    expect(peaksPath("Sunday 13", 200)).toBe("/cantor/peaks?recording=Sunday+13&points=200");
    expect(peaksPath("A&B", 10.4, 13)).toBe("/cantor/peaks?recording=A%26B&points=10&track=13");
    expect(wavePath({ min: [], max: [] }, 100, 20)).toBe("");
    const d = wavePath({ min: [-127, -64], max: [127, 64] }, 100, 20);
    expect(d.startsWith("M0.0,0.0L50.0,5.0")).toBe(true);
    expect(d.endsWith("L50.0,15.0L0.0,20.0Z")).toBe(true);
    // A growing recording drawn on the share it has.
    expect(wavePath({ min: [0], max: [127] }, 100, 20, 4)).toBe("M0.0,0.0L0.0,10.0Z");
    expect(pairsFor({ frames: 48000, level: 4864 }, 3, 48000)).toBe(30);
  });

  it("offers rename and delete for the library's recordings only", () => {
    const r = { name: "Sunday", place: "library" as const, growing: false };
    expect(editBlocked(r, null)).toBeNull();
    expect(editBlocked(r, "Sunday")).toMatch(/soundcheck/);
    expect(editBlocked({ ...r, growing: true }, null)).toMatch(/being recorded/);
    expect(editBlocked({ ...r, place: "folder" }, null)).toMatch(/media library/);
  });
});
