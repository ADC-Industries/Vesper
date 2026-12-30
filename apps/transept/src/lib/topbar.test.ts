import { describe, expect, it } from "vitest";
import type { TranseptRecordingStatus, TranseptStreamStatus, TranseptStreamsStatus } from "$protocol";
import { airChip, recChip, windowTitle } from "./topbar";

const stream = (over: Partial<TranseptStreamStatus> = {}): TranseptStreamStatus => ({
  destination: "d1",
  name: "Platform A",
  startedMs: 0,
  durationS: 1930,
  encoder: "VA-API",
  state: "live",
  health: "ok",
  sentKbps: 4700,
  videoKbps: 4500,
  targetKbps: 4500,
  dropped: 0,
  skippedPictures: 0,
  reconnects: 0,
  bytes: 1e9,
  ...over,
});

const rec = (over: Partial<TranseptRecordingStatus> = {}): TranseptRecordingStatus => ({
  folder: "/rec",
  file: "Test 2026-01-01.mp4",
  state: "live",
  health: "ok",
  paused: false,
  startedMs: 0,
  durationS: 1925,
  bytes: 0,
  videoKbps: 12000,
  skippedPictures: 0,
  encoder: "VA-API",
  isos: [],
  isoPictures: "all",
  ...over,
});

const status = (over: Partial<TranseptStreamsStatus> = {}): TranseptStreamsStatus => ({
  streams: [],
  disk: { folder: "/rec", freeBytes: 412e9, bytesPerHour: 9e9, neededBytes: 5e9, secondsLeft: 163_000, atCurrentRate: false, low: false },
  alerts: [],
  busy: false,
  ...over,
});

describe("ON AIR chip", () => {
  it("is absent off air, or with only failed destinations", () => {
    expect(airChip(null)).toBeNull();
    expect(airChip(status())).toBeNull();
    expect(airChip(status({ streams: [stream({ state: "failed" })] }))).toBeNull();
  });

  it("shows the longest-running destination's time", () => {
    const c = airChip(status({ streams: [stream({ durationS: 60 }), stream({ destination: "d2", name: "Platform B", durationS: 1930 })] }));
    expect(c).toMatchObject({ text: "ON AIR 32:10", tone: "live" });
    expect(c!.title).toContain("Platform A, Platform B");
  });

  it("turns amber while a destination reconnects, connects or struggles", () => {
    expect(airChip(status({ streams: [stream(), stream({ destination: "d2", name: "Platform B", state: "reconnecting" })] }))).toMatchObject({ tone: "warn" });
    expect(airChip(status({ streams: [stream({ state: "connecting", durationS: 2 })] }))).toMatchObject({ text: "ON AIR 0:02", tone: "warn" });
    const c = airChip(status({ streams: [stream({ health: "warning" })] }));
    expect(c).toMatchObject({ tone: "warn" });
    expect(c!.title).toContain("Platform A is struggling");
  });
});

describe("REC chip", () => {
  it("is absent while not recording or after a failure", () => {
    expect(recChip(null)).toBeNull();
    expect(recChip(status())).toBeNull();
    expect(recChip(status({ recording: rec({ state: "failed" }) }))).toBeNull();
  });

  it("shows the time, PAUSED while paused, amber when not well", () => {
    expect(recChip(status({ recording: rec() }))).toMatchObject({ text: "REC 32:05", tone: "live" });
    expect(recChip(status({ recording: rec({ paused: true, durationS: 720 }) }))).toMatchObject({ text: "PAUSED 12:00", tone: "warn" });
    const c = recChip(status({ recording: rec({ health: "warning", problem: "the disk is slow" }) }));
    expect(c).toMatchObject({ tone: "warn" });
    expect(c!.title).toContain("the disk is slow");
  });
});

describe("window title", () => {
  it("names the server, and ON AIR while live", () => {
    expect(windowTitle("Test Server", false)).toBe("Vesper Transept — Test Server");
    expect(windowTitle("Test Server", true)).toBe("Vesper Transept — Test Server · ON AIR");
    expect(windowTitle(null, false)).toBe("Vesper Transept");
  });
});
