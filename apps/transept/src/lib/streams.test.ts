import { describe, expect, it } from "vitest";
import type { TranseptDestination, TranseptDiskStatus, TranseptRecordingSettings, TranseptRecordingStatus, TranseptStreamStatus, TranseptStreamsStatus } from "$protocol";
import {
  YOUTUBE_BACKUP_INGEST,
  YOUTUBE_INGEST,
  airClock,
  alertAbout,
  bytesText,
  cantGoLive,
  clock,
  configLock,
  destFormFrom,
  destPayload,
  destWhere,
  DISK_LOW_S,
  diskLeft,
  fileLength,
  fileNameExample,
  goingOut,
  hourOfRecording,
  hoursText,
  isoCount,
  isosText,
  kbpsText,
  keyPayload,
  keyText,
  newDestForm,
  recordingFormFrom,
  recordingPayload,
  recordingState,
  recordableInputs,
  scaledMbps,
  sortedAlerts,
  streamNumbers,
  streamState,
  streamWhy,
  toGoLive,
  validateDest,
  validateRecording,
  withId,
  withService,
} from "./streams";

const dest = (over: Partial<TranseptDestination> = {}): TranseptDestination => ({
  id: "d1",
  name: "YouTube",
  service: "youTube",
  url: YOUTUBE_INGEST,
  keySet: true,
  keyHint: "k3x9",
  quality: "standard",
  adaptive: true,
  selected: true,
  ...over,
});

const stream = (over: Partial<TranseptStreamStatus> = {}): TranseptStreamStatus => ({
  destination: "d1",
  name: "YouTube",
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
  file: "Transept 2026-12-06 10-30-00.mp4",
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
  disk: { folder: "/rec", freeBytes: 412e9, bytesPerHour: 9e9, neededBytes: 5e9, secondsLeft: Math.round((410 / 9) * 3600), atCurrentRate: false, low: false },
  alerts: [],
  busy: false,
  ...over,
});

const recSettings: TranseptRecordingSettings = { container: "mp4", quality: "high", name: "Transept", splitMinutes: 0, splitMb: 0, iso: false, autoRecord: true, minFreeGb: 5, vertical: false };

describe("numbers", () => {
  it("writes durations as a clock", () => {
    expect(clock(7)).toBe("0:07");
    expect(clock(1930)).toBe("32:10");
    expect(clock(3723)).toBe("1:02:03");
    expect(clock(-3)).toBe("0:00");
  });

  it("writes bit rates, sizes and hours", () => {
    expect(kbpsText(4500)).toBe("4.5 Mb/s");
    expect(kbpsText(850)).toBe("850 kb/s");
    expect(kbpsText(12000)).toBe("12 Mb/s");
    expect(bytesText(412e9)).toBe("412 GB");
    expect(bytesText(1.24e9)).toBe("1.2 GB");
    expect(bytesText(640e6)).toBe("640 MB");
    expect(hoursText(12.2)).toBe("about 12 h");
    expect(hoursText(9.2)).toBe("about 9 h 10 min");
    expect(hoursText(2.5)).toBe("about 2 h 30 min");
    expect(hoursText(0.66)).toBe("about 39 min");
    expect(hoursText(0.001)).toBe("under a minute");
  });

  it("scales a quality to the program's format as the server does", () => {
    expect(scaledMbps(4.5, { resolution: "1920x1080", fps: "30" })).toBe(4.5);
    expect(scaledMbps(6, { resolution: "1920x1080", fps: "59.94" })).toBe(9);
    expect(scaledMbps(4.5, { resolution: "1280x720", fps: "30" })).toBe(2);
    expect(scaledMbps(40, { resolution: "3840x2160", fps: "60" })).toBe(50);
    // A recording's cap is 100 (40 × 4 = 160 at 2160p30).
    expect(scaledMbps(40, { resolution: "3840x2160", fps: "30" }, true)).toBe(100);
    expect(scaledMbps(20, { resolution: "2560x1440", fps: "30" }, true)).toBeCloseTo(35.6);
    expect(scaledMbps(3, null)).toBe(3);
  });
});

describe("state wording", () => {
  it("names each stream state and health", () => {
    expect(streamState({ state: "connecting", health: "ok" })).toEqual({ text: "Connecting…", tone: "pending" });
    expect(streamState({ state: "live", health: "ok" })).toEqual({ text: "LIVE", tone: "live" });
    expect(streamState({ state: "live", health: "warning" })).toEqual({ text: "LIVE · struggling", tone: "warn" });
    expect(streamState({ state: "live", health: "error" }).tone).toBe("error");
    expect(streamState({ state: "reconnecting", health: "error" })).toEqual({ text: "Reconnecting", tone: "warn" });
    expect(streamState({ state: "failed", health: "error" })).toEqual({ text: "Failed", tone: "error" });
  });

  it("gives a live stream's numbers and why it struggles", () => {
    expect(streamNumbers(stream())).toBe("4.7 Mb/s · 32:10");
    expect(streamNumbers(stream({ dropped: 12, reconnects: 1 }))).toBe("4.7 Mb/s · 12 dropped · 1 reconnect · 32:10");
    expect(streamWhy(stream({ state: "reconnecting", error: "connection refused" }))).toBe("connection refused");
    expect(streamWhy(stream({ health: "warning", problem: "the upload is slow" }))).toBe("the upload is slow");
    expect(streamWhy(stream())).toBeNull();
  });

  it("names the recording's state with its time", () => {
    expect(recordingState(undefined)).toEqual({ text: "Ready", tone: "idle" });
    expect(recordingState(rec())).toEqual({ text: "REC 32:05", tone: "live" });
    expect(recordingState(rec({ paused: true, durationS: 720 }))).toEqual({ text: "PAUSED 12:00", tone: "warn" });
    expect(recordingState(rec({ state: "failed" })).tone).toBe("error");
  });

  it("shows the air clock from the longest-running live destination", () => {
    expect(airClock(null)).toEqual({ text: "Off air", live: false });
    expect(airClock(status({ streams: [stream({ durationS: 10 }), stream({ destination: "d2", durationS: 1930 })] }))).toEqual({ text: "LIVE 32:10", live: true });
    expect(airClock(status({ streams: [stream({ state: "failed" })] })).live).toBe(false);
  });
});

describe("going live", () => {
  it("starts the ticked destinations that aren't live yet", () => {
    const ds = [dest(), dest({ id: "d2", name: "Website", service: "custom" }), dest({ id: "d3", name: "Facebook" })];
    const st = status({ streams: [stream({ destination: "d2" })] });
    expect(toGoLive(ds, new Set(["d1", "d2"]), st)).toEqual(["d1"]);
    expect(toGoLive(ds, new Set(), st)).toEqual([]);
  });

  it("says a platform without a key can't go live", () => {
    expect(cantGoLive(dest({ keySet: false }))).toMatch(/no stream key/);
    expect(cantGoLive(dest({ service: "custom", keySet: false }))).toBeNull();
    expect(cantGoLive(dest())).toBeNull();
  });

  it("orders alerts errors first and names what they're about", () => {
    const a = sortedAlerts([
      { level: "warning", about: "d1", text: "slow", sinceMs: 1 },
      { level: "error", about: "recording", text: "disk", sinceMs: 5 },
      { level: "error", about: "d2", text: "down", sinceMs: 2 },
    ]);
    expect(a.map((x) => x.text)).toEqual(["down", "disk", "slow"]);
    const names = new Map([["d1", "YouTube"]]);
    expect(alertAbout({ about: "recording" }, names)).toBe("Recording");
    expect(alertAbout({ about: "d1" }, names)).toBe("YouTube");
    expect(alertAbout({ about: "gone" }, names)).toBe("A stream");
  });
});

describe("the disk", () => {
  const disk = (over: Partial<TranseptDiskStatus> = {}): TranseptDiskStatus => ({ folder: "/rec", freeBytes: 36e9, bytesPerHour: 1e9, neededBytes: 5e9, secondsLeft: 7200, atCurrentRate: false, low: false, ...over });

  it("says the server's time left, at the settings' rate before recording", () => {
    const d = diskLeft(status().disk)!;
    // (412 GB - 2 GB) / 9 GB an hour
    expect(d.hours).toBeCloseTo(410 / 9);
    expect(d.text).toBe("412 GB free · about 45 h of recording at these settings");
    expect(d.low).toBe(false);
    expect(d.warn).toBeNull();
  });

  it("says when it is at the recording's own rate", () => {
    const d = diskLeft(disk({ atCurrentRate: true }))!;
    expect(d.hours).toBeCloseTo(2);
    expect(d.current).toBe(true);
    expect(d.text).toBe("36.0 GB free · about 2 h of recording at the current rate");
  });

  it("warns under ten minutes", () => {
    const d = diskLeft(disk({ freeBytes: 6e9, secondsLeft: 540, atCurrentRate: true, low: true }))!;
    expect(d.low).toBe(true);
    expect(d.tooLittle).toBe(false);
    expect(d.warn).toBe("Under 10 minutes of recording left on this disk");
    expect(d.text).toBe("6.0 GB free · about 9 min of recording at the current rate");
    expect(diskLeft(disk({ secondsLeft: DISK_LOW_S }))!.warn).toBeNull();
  });

  it("says when the space is too little or unknown", () => {
    const d = diskLeft(disk({ freeBytes: 1e9, secondsLeft: 0, low: true }))!;
    expect(d.low).toBe(true);
    expect(d.tooLittle).toBe(true);
    expect(diskLeft(disk({ freeBytes: undefined, secondsLeft: undefined }))!.text).toBe("Free space unknown");
    expect(diskLeft(null)).toBeNull();
  });
});

describe("the stream key field", () => {
  it("shows only whether a key is kept and its last 4", () => {
    expect(keyText(dest())).toBe("Set ••••k3x9");
    expect(keyText(dest({ keyHint: undefined }))).toBe("Set");
    expect(keyText(dest({ keySet: false, keyHint: undefined }))).toBe("No key");
    expect(keyText(null)).toBe("No key");
  });

  it("keeps, replaces or removes the key in the request", () => {
    expect(keyPayload("keep", "typed")).toBeUndefined();
    expect(keyPayload("replace", "  abcd-1234 ")).toBe("abcd-1234");
    expect(keyPayload("replace", "  ")).toBeUndefined();
    expect(keyPayload("remove", "x")).toBe("");
  });

  it("never puts a kept key in the form, and keeps it unless replaced", () => {
    const f = destFormFrom(dest());
    expect(f.keyMode).toBe("keep");
    expect(f.key).toBe("");
    expect("key" in destPayload(f)).toBe(false);
    expect(destPayload({ ...f, keyMode: "remove" }).key).toBe("");
    expect(destFormFrom(dest({ keySet: false })).keyMode).toBe("replace");
  });
});

describe("the destination form", () => {
  it("names a new destination after its service, numbered when taken", () => {
    expect(newDestForm("youTube", []).name).toBe("YouTube");
    expect(newDestForm("youTube", ["youtube"]).name).toBe("YouTube 2");
    expect(newDestForm("custom", []).name).toBe("Stream");
    const f = withService(newDestForm("youTube", []), "facebook", []);
    expect(f.name).toBe("Facebook");
    expect(withService({ ...f, name: "Church page" }, "custom", []).name).toBe("Church page");
  });

  it("leaves the platforms' own ingests out of the form and the request", () => {
    const f = destFormFrom(dest({ backupUrl: YOUTUBE_BACKUP_INGEST }));
    expect(f.url).toBe("");
    expect(f.backup).toBe(true);
    expect(f.backupUrl).toBe("");
    const p = destPayload(f);
    expect(p.url).toBeUndefined();
    expect(p.backupUrl).toBeUndefined();
    expect(p.backup).toBe(true);
  });

  it("checks names, URLs and keys first", () => {
    const f = newDestForm("custom", []);
    expect(validateDest(f, []).url).toBeTruthy();
    expect(validateDest({ ...f, url: "http://x.example/live" }, []).url).toMatch(/rtmp/);
    expect(validateDest({ ...f, url: "srt://203.0.113.5:9000?streamid=***" }, [])).toEqual({});
    expect(validateDest({ ...f, url: "rtmp://live.example/app", name: "Website" }, ["website"]).name).toMatch(/already/);
    expect(validateDest({ ...f, url: "rtmp://live.example/app", name: " " }, []).name).toBeTruthy();
    expect(validateDest({ ...f, url: "rtmp://live.example/app", key: "a b" }, []).key).toBeTruthy();
    const fb = newDestForm("facebook", []);
    expect(validateDest({ ...fb, backup: true }, []).backupUrl).toBeTruthy();
    expect(validateDest({ ...newDestForm("youTube", []), backup: true }, [])).toEqual({});
  });

  it("says where a destination sends without its path or key", () => {
    expect(destWhere(dest())).toBe("YouTube's ingest");
    expect(destWhere(dest({ service: "custom", url: "rtmps://live.example.org:443/app/x", backupUrl: "rtmps://b.example.org/app" }))).toBe("rtmps://live.example.org:443 + backup");
  });
});

describe("the recording form", () => {
  it("round-trips the settings", () => {
    expect(recordingPayload(recordingFormFrom(recSettings))).toEqual(recSettings);
    expect(recordingPayload({ ...recordingFormFrom(recSettings), folder: " /srv/rec ", splitMinutes: "" }).folder).toBe("/srv/rec");
  });

  it("checks what the server checks", () => {
    const f = recordingFormFrom(recSettings);
    expect(validateRecording(f)).toEqual({});
    expect(validateRecording({ ...f, folder: "recordings" }).folder).toBeTruthy();
    expect(validateRecording({ ...f, folder: "D:\\Recordings" })).toEqual({});
    expect(validateRecording({ ...f, splitMinutes: "1441" }).splitMinutes).toBeTruthy();
    expect(validateRecording({ ...f, splitMb: "x" }).splitMb).toBeTruthy();
    expect(validateRecording({ ...f, minFreeGb: "-1" }).minFreeGb).toBeTruthy();
    expect(validateRecording({ ...f, name: "" }).name).toBeTruthy();
  });

  it("records every camera but those unticked, and the other inputs ticked", () => {
    const cameras = [{ id: "a" }, { id: "b" }, { id: "new" }];
    const inputs = [
      { id: "words", source: { kind: "screen" as const, screen: "s" } },
      { id: "laptop", source: { kind: "network" as const, source: "X" } },
      { id: "blue", source: { kind: "colour" as const, colour: "#0000ff" } },
    ];
    expect(recordableInputs(inputs).map((i) => i.id)).toEqual(["words", "laptop"]);
    let f = { ...recordingFormFrom(recSettings), iso: true };
    expect(isoCount(f, cameras, inputs)).toBe(3);
    f = { ...f, isoWithout: withId(f.isoWithout, "b", true), isoInputs: withId(withId(f.isoInputs, "words", true), "gone", true) };
    expect(isoCount(f, cameras, inputs)).toBe(3);
    expect(isoCount({ ...f, iso: false }, cameras, inputs)).toBe(0);
    expect(recordingPayload(f)).toMatchObject({ isoWithout: ["b"], isoInputs: ["gone", "words"] });
    // Ticked again: as it was.
    f = { ...f, isoWithout: withId(f.isoWithout, "b", false), isoInputs: [] };
    expect(recordingPayload(f)).toEqual({ ...recSettings, iso: true });
  });

  it("works out the space as the server does", () => {
    const f = recordingFormFrom(recSettings);
    const at = { resolution: "1920x1080", fps: "30" } as const;
    // 20 Mbit/s and its sound: 9.072 GB an hour.
    expect(hourOfRecording(f, 0, at, true)).toEqual({ each: 9.072e9, all: 9.072e9 });
    expect(hourOfRecording(f, 4, at, true).all).toBe(5 * 9.072e9);
    expect(hourOfRecording({ ...f, vertical: true }, 0, { ...at, resolution: "3840x2160" }, true)).toEqual({ each: 36.072e9, all: 45.144e9 });
    expect(hourOfRecording({ ...f, vertical: true }, 0, at, false).all).toBe(9.072e9);
  });

  it("names what is recorded on its own", () => {
    expect(isosText([{}])).toBe("1 camera (ISO)");
    expect(isosText([{}, {}, { input: "x" }])).toBe("2 cameras, 1 other (ISO)");
    expect(isosText([{ input: "x" }, { input: "y" }])).toBe("2 inputs (ISO)");
  });

  it("shows an example file name with ISO and parts", () => {
    const when = new Date(2026, 11, 6, 10, 30, 0);
    expect(fileNameExample(recordingFormFrom(recSettings), when)).toBe("Transept 2026-12-06 10-30-00.mp4");
    const ex = fileNameExample({ ...recordingFormFrom(recSettings), iso: true, splitMinutes: "60", container: "mkv" }, when);
    expect(ex).toContain("Transept 2026-12-06 10-30-00 - Cam 1.mkv");
    expect(ex).toContain("-2.mkv");
  });

  it("writes a recording file's length", () => {
    expect(fileLength({ durationS: 3723, recording: false })).toBe("1:02:03");
    expect(fileLength({ recording: true })).toBe("Recording…");
    expect(fileLength({ recording: false })).toBe("—");
  });
});

describe("the Config lock banner", () => {
  it("locks the output while streaming or recording", () => {
    expect(configLock("output", status())).toBeNull();
    expect(goingOut(status({ busy: true, streams: [stream()], recording: rec() }))).toBe("streaming and recording");
    expect(configLock("output", status({ busy: true, streams: [stream()], recording: rec() }))).toBe(
      "Transept is streaming and recording. The output can't change until both are stopped.",
    );
    expect(configLock("output", status({ busy: true, recording: rec() }))).toBe("Transept is recording. The output can't change until it is stopped.");
  });

  it("says what still changes on Streaming and Recording, and nothing on Cameras", () => {
    const st = status({ busy: true, streams: [stream()] });
    expect(configLock("streaming", st)).toMatch(/live can't change/);
    expect(configLock("recording", st)).toBeNull();
    expect(configLock("recording", status({ busy: true, recording: rec() }))).toMatch(/next recording/);
    expect(configLock("cameras", st)).toBeNull();
  });
});

describe("the vertical version in streams", () => {
  it("keeps a destination's mix and the recording's vertical file", () => {
    const d = { id: "d", name: "Shorts", service: "custom" as const, url: "rtmp://192.0.2.1/live", keySet: false, quality: "standard" as const, adaptive: true, selected: true, mix: "vertical" as const };
    const f = destFormFrom(d);
    expect(f.mix).toBe("vertical");
    expect(destPayload(f).mix).toBe("vertical");
    expect(destPayload({ ...f, mix: "main" }).mix).toBeUndefined();
    expect(recordingPayload(recordingFormFrom({ ...recSettings, vertical: true })).vertical).toBe(true);
  });
});
