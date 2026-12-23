import { describe, expect, it } from "vitest";
import type { CloudBackup, CloudBackupSettings, CloudJob, CloudMachine, CloudVerifyReport, CloudVerifyResult } from "$protocol";
import {
  alertBanner,
  alerts,
  bodyOf,
  changed,
  dateText,
  draftOf,
  freshDraft,
  hoursLine,
  jobLine,
  limitOfMbit,
  machineLine,
  mbitOfLimit,
  nextLine,
  overall,
  pastFailure,
  pastedLooksRight,
  problems,
  remoteChanged,
  remoteLine,
  removedMachines,
  rotateAdvice,
  signInBanner,
  tabDot,
  verifyCopy,
  verifyHeadline,
  verifyRunningText,
  verifyTarget,
  warnings,
  WHERE,
} from "./cloudBackup";

const NOW = Date.UTC(2026, 11, 15, 12, 0, 0);
const settings = (over: Partial<CloudBackupSettings> = {}): CloudBackupSettings => ({
  on: true,
  remote: { kind: "s3", provider: "Wasabi", endpoint: "https://s3.example.invalid", region: "eu-1", bucket: "church-backup", accessKey: "…7890", signInSet: true },
  folder: "Vesper backup",
  fromHour: 1,
  toHour: 5,
  limit: "2441K",
  keepDays: 30,
  overdueDays: 2,
  site: true,
  library: true,
  recordings: false,
  programSettings: false,
  holdBackPercent: 50,
  ...over,
});
const job = (over: Partial<CloudJob> = {}): CloudJob => ({ name: "library", folder: "Vesper backup/library/Booth (3fa9c1)", running: false, failing: false, overdue: false, bytes: 0, files: 0, ...over });

describe("the speed cap", () => {
  it("is typed in Mbit/s and sent as rclone's KiB a second", () => {
    expect(limitOfMbit("")).toBe("");
    expect(limitOfMbit("20")).toBe("2441K");
    expect(limitOfMbit("2,5")).toBe("305K");
    expect(limitOfMbit("0")).toBeNull();
    expect(limitOfMbit("fast")).toBeNull();
    expect(limitOfMbit("-3")).toBeNull();
  });
  it("reads back as Mbit/s", () => {
    expect(mbitOfLimit("2441K")).toBe("20");
    expect(mbitOfLimit("5M")).toBe("41.9");
    expect(mbitOfLimit("")).toBe("");
    expect(mbitOfLimit("junk")).toBe("");
  });
});

describe("the draft", () => {
  it("never holds a sign-in and sends the remote only when changed", () => {
    const s = settings();
    const d = draftOf(s);
    expect(d.where).toBe("s3");
    expect(d.s3.accessKey).toBe("");
    expect(d.s3.secretKey).toBe("");
    expect(d.speed).toBe("20");
    expect(changed(d, s)).toBe(false);
    expect(bodyOf(d, s).remote).toBeUndefined();
    d.keepDays = 14;
    expect(changed(d, s)).toBe(true);
    expect(bodyOf(d, s)).toMatchObject({ keepDays: 14, limit: "2441K", folder: "Vesper backup" });
    expect(bodyOf(d, s).remote).toBeUndefined();
  });
  it("asks for both S3 keys again when the storage changes", () => {
    const s = settings();
    const d = draftOf(s);
    d.s3.bucket = "other-bucket";
    expect(remoteChanged(d, s)).toBe(true);
    expect(problems(d, s)).toMatchObject({ accessKey: expect.any(String), secretKey: expect.any(String) });
    d.s3.accessKey = "AKIANEW";
    d.s3.secretKey = "new-secret";
    expect(problems(d, s)).toEqual({});
    expect(bodyOf(d, s).remote).toMatchObject({ kind: "s3", bucket: "other-bucket", accessKey: "AKIANEW", secretKey: "new-secret", provider: "Wasabi" });
  });
  it("needs a folder's path, a Google sign-in, something to copy", () => {
    const none = settings({ remote: { kind: "none", signInSet: false } });
    const d = freshDraft();
    d.on = true;
    expect(d.where).toBe("drive");
    expect(problems(d, none).where).toMatch(/Sign in to Google/);
    d.where = "folder";
    expect(problems(d, none).path).toBeTruthy();
    d.path = "/mnt/backup";
    d.site = d.library = d.recordings = false;
    expect(problems(d, none).what).toBeTruthy();
    d.library = true;
    expect(problems(d, none)).toEqual({});
    expect(bodyOf(d, none).remote).toMatchObject({ kind: "folder", path: "/mnt/backup" });
  });
  it("keeps a Drive that is signed in without sending a remote", () => {
    const s = settings({ remote: { kind: "drive", signInSet: true } });
    const d = draftOf(s);
    expect(d.where).toBe("drive");
    expect(problems(d, s)).toEqual({});
    expect(bodyOf(d, s).remote).toBeUndefined();
  });
  it("checks the days kept", () => {
    const s = settings();
    const d = draftOf(s);
    d.keepDays = 5000;
    expect(problems(d, s).keepDays).toBeTruthy();
  });
});

describe("every kind of storage", () => {
  it("offers S3 and rclone with Drive and folders, and checks a new S3 remote's keys", () => {
    expect(WHERE.map((w) => w.value)).toEqual(["drive", "s3", "folder", "rclone"]);
    const s = settings();
    const d = draftOf(s);
    d.s3.accessKey = "AKIAEXAMPLE0001";
    d.s3.secretKey = "example-secret";
    expect(problems(d, s).where).toBeUndefined();
    expect(bodyOf(d, s).remote?.kind).toBe("s3");
  });
});

describe("the status in words", () => {
  it("says each job's state", () => {
    expect(jobLine(job({ running: true, files: 3, bytes: 4 * 1024 * 1024 }), NOW)).toEqual({ status: "ok", text: "Copying · 3 files, 4.0 MB so far" });
    expect(jobLine(job({ name: "site", note: "nothing to copy: no site backups yet" }), NOW).text).toBe("Nothing to copy: no site backups yet");
    expect(jobLine(job({ warning: "Service.mov (40 GB) can't be sent within the hours", lastOk: NOW / 1000 - 3600 }), NOW).status).toBe("warn");
    expect(jobLine(job({ lastOk: NOW / 1000 - 2 * 3600, files: 12, bytes: 2048 }), NOW).text).toBe("Copied 2 h ago · 12 files, 2.0 KB");
    expect(jobLine(job(), NOW)).toEqual({ status: "off", text: "Not copied yet" });
  });
  it("says when the next copy may start", () => {
    const s = settings();
    expect(nextLine(job({ running: true }), s, NOW)).toBe("Copying now");
    expect(nextLine(job({ retryAt: NOW / 1000 + 4 * 60 }), s, NOW)).toBe("Tried again in 4 min");
    expect(nextLine(job(), s, NOW)).toBe("Next night from 01:00");
    expect(nextLine(job(), settings({ fromHour: 3, toHour: 3 }), NOW)).toBe("Within the day");
    expect(nextLine(job(), settings({ on: false }), NOW)).toBe("Off");
    expect(hoursLine(1, 5)).toBe("01:00–05:00 (the server's time)");
    expect(hoursLine(2, 2)).toBe("Any time of day");
  });
  it("says each machine's state", () => {
    expect(machineLine({ fingerprint: "", name: "This server", here: true, online: true, jobs: [] }).text).toBe("Ready");
    expect(machineLine({ fingerprint: "a", name: "Stage PC", here: false, online: false, jobs: [] }).text).toBe("Offline");
    expect(machineLine({ fingerprint: "a", name: "Stage PC", here: false, online: true, jobs: [] }).text).toMatch(/Asked/);
    expect(machineLine({ fingerprint: "a", name: "Stage PC", here: false, online: true, holds: { library: false, recordings: false, settings: false, sync: false }, jobs: [] }).text).toBe("Nothing to copy on it");
    expect(machineLine({ fingerprint: "a", name: "Stage PC", here: false, online: true, jobs: [], problem: "backup program not installed (rclone, shipped with IDN)" }).status).toBe("error");
  });
  it("names the remote without a sign-in", () => {
    expect(remoteLine(settings().remote)).toBe("S3 storage: church-backup at https://s3.example.invalid · key …7890");
    expect(remoteLine({ kind: "drive", signInSet: true })).toBe("Google Drive (signed in)");
    expect(remoteLine({ kind: "folder", path: "/mnt/backup", signInSet: false })).toBe("Folder: /mnt/backup");
    expect(remoteLine({ kind: "rclone", signInSet: true })).toBe("Other (rclone connection string set)");
  });
  it("lists warnings and the overall state", () => {
    const cb: CloudBackup = {
      settings: settings(),
      program: { installed: true, running: false },
      machines: [{ fingerprint: "", name: "This server", here: true, online: true, jobs: [job({ warning: "a file too large for the hours" })] }],
      verify: {},
    };
    expect(warnings(cb)).toEqual([{ machine: "This server", job: "Media library", text: "a file too large for the hours" }]);
    expect(overall(cb)).toBe("on");
    expect(overall({ ...cb, program: { installed: false, running: false } })).toBe("missing");
    expect(overall({ ...cb, settings: settings({ remote: { kind: "none", signInSet: false } }) })).toBe("unset");
    expect(overall({ ...cb, settings: settings({ on: false }) })).toBe("off");
  });
});

describe("the late warning's setting", () => {
  it("is read, sent and checked as days (0: don't warn)", () => {
    const s = settings({ overdueDays: 3 });
    const d = draftOf(s);
    expect(d.overdueDays).toBe(3);
    expect(changed(d, s)).toBe(false);
    d.overdueDays = 0;
    expect(changed(d, s)).toBe(true);
    expect(problems(d, s)).toEqual({});
    expect(bodyOf(d, s).overdueDays).toBe(0);
    d.overdueDays = 366;
    expect(problems(d, s).overdueDays).toMatch(/0 to 365/);
    d.overdueDays = 1.5;
    expect(problems(d, s).overdueDays).toBeTruthy();
    expect(freshDraft().overdueDays).toBe(2);
  });
});

describe("failing and late copies", () => {
  const t = NOW / 1000;
  it("are red or amber on the job; a failure that is over is only a grey note", () => {
    const failing = job({ failing: true, failedAt: t - 7200, lastError: "the storage is full", lastOk: t - 3 * 86400 });
    expect(jobLine(failing, NOW)).toEqual({ status: "error", text: `Failing since ${dateText(t - 7200)}: the storage is full` });
    expect(pastFailure(failing)).toBeNull();
    expect(jobLine(job({ failing: true }), NOW)).toEqual({ status: "error", text: "Failing: the last copy failed" });
    expect(jobLine(job({ overdue: true, lastOk: t - 3 * 86400 }), NOW)).toEqual({ status: "warn", text: "Late: last copied 3 days ago" });
    expect(jobLine(job({ overdue: true }), NOW)).toEqual({ status: "warn", text: "Late: never copied" });
    // Failing beats late; a copy running now says so.
    expect(jobLine(job({ failing: true, overdue: true, lastError: "x" }), NOW).status).toBe("error");
    expect(jobLine(job({ failing: true, running: true, files: 1, bytes: 10 }), NOW).text).toMatch(/^Copying/);
    // lastError stays after a later good copy: not an error any more.
    const over = job({ lastError: "the remote didn't answer in time", failedAt: t - 4 * 86400, lastOk: t - 3600, files: 2, bytes: 2048 });
    expect(jobLine(over, NOW)).toEqual({ status: "ok", text: "Copied 1 h ago · 2 files, 2.0 KB" });
    expect(pastFailure(over)).toBe(`Last failure ${dateText(t - 4 * 86400)}: the remote didn't answer in time`);
    expect(pastFailure(job({ lastError: "x" }))).toBe("Last failure: x");
    expect(pastFailure(job())).toBeNull();
  });
  it("are named on their machine's line", () => {
    const m = (jobs: CloudJob[], over: Partial<CloudMachine> = {}): CloudMachine => ({ fingerprint: "a", name: "Stage PC", here: false, online: true, holds: { library: true, recordings: true, settings: false, sync: false }, jobs, ...over });
    expect(machineLine(m([job({ failing: true }), job({ name: "recordings", overdue: true })]))).toEqual({ status: "error", text: "Failing: Media library" });
    expect(machineLine(m([job({ overdue: true }), job({ name: "recordings", overdue: true })]))).toEqual({ status: "warn", text: "Late: Media library, Recordings" });
    expect(machineLine(m([job({ overdue: true })], { online: false }))).toEqual({ status: "warn", text: "Late: Media library · offline" });
    expect(machineLine(m([job({ lastError: "old", lastOk: t })])).text).toBe("Online");
  });
  it("make one banner and the tab's dot", () => {
    const cb = (machines: CloudMachine[]): CloudBackup => ({ settings: settings(), program: { installed: true, running: false }, machines, verify: {} });
    const here = (jobs: CloudJob[]): CloudMachine => ({ fingerprint: "", name: "This server", here: true, online: true, jobs });
    const chapel = (jobs: CloudJob[]): CloudMachine => ({ fingerprint: "c1", name: "Chapel Box", here: false, online: false, jobs });
    const quiet = cb([here([job({ lastOk: t, lastError: "old" })])]);
    expect(alertBanner(quiet)).toBeNull();
    expect(tabDot(quiet)).toBeNull();
    expect(tabDot(null)).toBeNull();

    const late = cb([here([job({ overdue: true })]), chapel([job({ overdue: true })])]);
    expect(alertBanner(late)).toMatchObject({ status: "warn", title: "2 copies are late" });
    expect(alertBanner(late)?.detail).toMatch(/^This server · Media library; Chapel Box · Media library\. /);
    expect(tabDot(late)).toBe("warn");

    const both = cb([here([job({ failing: true, overdue: true }), job({ name: "site", overdue: true })]), chapel([job({ overdue: true, running: true })])]);
    expect(alerts(both)).toEqual({ failing: [{ machine: "This server", job: "Media library" }], late: [{ machine: "This server", job: "Site backups" }] });
    expect(alertBanner(both)).toMatchObject({ status: "error", title: "1 copy is failing and 1 is late" });
    expect(tabDot(both)).toBe("error");
    expect(alertBanner(cb([here([job({ failing: true }), job({ name: "site", failing: true })])]))?.title).toBe("2 copies are failing");
  });
});

describe("Test my backup", () => {
  const result = (over: Partial<CloudVerifyResult> = {}): CloudVerifyResult => ({
    job: "library",
    machine: "Booth (3fa9c1)",
    folder: "Vesper backup/library/Booth (3fa9c1)",
    ok: true,
    checked: 12,
    missing: 0,
    mismatched: 0,
    unreadable: 0,
    missingPaths: [],
    mismatchedPaths: [],
    unreadablePaths: [],
    ...over,
  });
  const report = (over: Partial<CloudVerifyReport> = {}): CloudVerifyReport => ({
    ok: true,
    started: NOW / 1000 - 3 * 3600,
    tookMs: 3600_000,
    stopped: false,
    copies: 3,
    failed: 0,
    checked: 518,
    bytes: 3 * 1024 ** 3,
    missing: 0,
    mismatched: 0,
    unreadable: 0,
    results: [],
    ...over,
  });
  it("says which copy it reads", () => {
    expect(verifyRunningText({ started: 0, done: 0, of: 4 })).toBe("Checking copy 1 of 4");
    expect(verifyRunningText({ started: 0, done: 2, of: 4 })).toBe("Checking copy 3 of 4");
    expect(verifyRunningText({ started: 0, done: 4, of: 4 })).toBe("Checking copy 4 of 4");
    expect(verifyRunningText({ started: 0, done: 0, of: 0 })).toBe("Starting the check…");
  });
  it("reports in plain words", () => {
    expect(verifyHeadline(report(), NOW)).toEqual({ status: "ok", text: "All 3 copies are whole (518 files, 3.0 GB read), checked 2 h ago", detail: "" });
    expect(verifyHeadline(report({ copies: 1, checked: 1 }), NOW).text).toBe("The copy is whole (1 file, 3.0 GB read), checked 2 h ago");
    expect(verifyHeadline(report({ ok: false, failed: 2, copies: 4 }), NOW)).toMatchObject({ status: "error", text: "2 of 4 copies have problems", detail: "518 files, 3.0 GB read, checked 2 h ago." });
    expect(verifyHeadline(report({ ok: false, failed: 1 }), NOW).text).toBe("1 of 3 copies has problems");
    expect(verifyHeadline(report({ ok: false, error: "the storage refused the sign-in" }), NOW)).toMatchObject({ status: "error", text: "The check couldn't run: the storage refused the sign-in" });
    expect(verifyHeadline(report({ ok: false, stopped: true, copies: 2 }), NOW)).toMatchObject({ status: "warn", text: "The check was stopped before the end: 2 copies checked." });
    expect(verifyHeadline(report({ ok: false, stopped: true, copies: 2, failed: 1 }), NOW).text).toMatch(/1 of them has problems\.$/);
  });
  it("lists each copy's files, saying when IDN listed only some", () => {
    expect(verifyCopy(result())).toEqual({ title: "Booth (3fa9c1) · Media library", status: "ok", text: "Whole · 12 files read", lists: [] });
    const fifty = Array.from({ length: 50 }, (_, i) => `Media/clip ${i}.mp4`);
    const bad = verifyCopy(result({ ok: false, missing: 62, missingPaths: fifty, unreadable: 1, unreadablePaths: ["Media/a.mov"] }));
    expect(bad.status).toBe("error");
    expect(bad.text).toBe("62 missing, 1 unreadable · 12 files read");
    expect(bad.lists).toEqual([
      { label: "Missing", count: 62, paths: fifty, more: 12 },
      { label: "Unreadable", count: 1, paths: ["Media/a.mov"], more: 0 },
    ]);
    expect(verifyCopy(result({ ok: false, error: "the folder isn't there" }))).toMatchObject({ status: "error", text: "Couldn't be checked: the folder isn't there" });
    expect(verifyCopy(result({ job: "site", ok: false, mismatched: 1, mismatchedPaths: ["x"] })).title).toBe("Booth (3fa9c1) · Site backups");
  });
  it("tests one machine's copies by its fingerprint, this server's by its folder", () => {
    expect(verifyTarget({ fingerprint: "c1d2", name: "Chapel", here: false, online: true, jobs: [] })).toBe("c1d2");
    expect(verifyTarget({ fingerprint: "", name: "This server", here: true, online: true, folder: "Booth (ef405d)", jobs: [] })).toBe("Booth (ef405d)");
    expect(verifyTarget({ fingerprint: "", name: "This server", here: true, online: true, jobs: [] })).toBeNull();
  });
});

describe("after a machine is removed", () => {
  it("names it and says to change the keys", () => {
    const events = [
      { name: "device_online", machine: "Lobby Display", fingerprint: "aa" },
      { name: "device_revoked", machine: "Old Stage PC", fingerprint: "bb" },
      { name: "device_revoked", machine: "Old Stage PC", fingerprint: "bb" },
    ];
    expect(removedMachines(events)).toEqual(["Old Stage PC"]);
    expect(rotateAdvice({ kind: "s3", signInSet: true })).toMatch(/new access key/);
    expect(rotateAdvice({ kind: "drive", signInSet: true })).toMatch(/Sign in to Google again/);
  });
});

describe("the Google sign-in's address", () => {
  it("is the one the browser ends on", () => {
    expect(pastedLooksRight("http://127.0.0.1:53682/?state=abc&code=4/0Ab")).toBe(true);
    expect(pastedLooksRight("  http://localhost:53682/?code=x ")).toBe(true);
    expect(pastedLooksRight("https://accounts.google.com/o/oauth2/auth?x")).toBe(false);
    expect(pastedLooksRight("")).toBe(false);
  });
});

describe("Beta84's backup settings", () => {
  it("sends the settings copies and the hold-back share, and sees them changed", () => {
    const s = settings();
    const d = draftOf(s);
    expect(d.programSettings).toBe(false);
    expect(d.holdBackPercent).toBe(50);
    d.programSettings = true;
    d.holdBackPercent = 90;
    expect(changed(d, s)).toBe(true);
    expect(bodyOf(d, s)).toMatchObject({ programSettings: true, holdBackPercent: 90 });
    d.holdBackPercent = 101;
    expect(problems(d, s).holdBackPercent).toBeTruthy();
  });
  it("starts with the settings copies off and holds back past 50 %", () => {
    const d = freshDraft();
    expect(d.programSettings).toBe(false);
    expect(d.holdBackPercent).toBe(50);
  });
  it("counts the settings copies as something to back up", () => {
    const d = draftOf(settings({ site: false, library: false, recordings: false, programSettings: true }));
    expect(problems(d, settings()).what).toBeUndefined();
  });
  it("calls a machine with only settings copies one that holds something", () => {
    const m: CloudMachine = { fingerprint: "a", name: "Stage PC", here: false, online: true, holds: { library: false, recordings: false, settings: true, sync: false }, jobs: [] };
    expect(machineLine(m).text).not.toBe("Nothing to copy on it");
  });
  it("shows a plan the machine can't use as an error", () => {
    const m: CloudMachine = { fingerprint: "a", name: "Stage PC", here: false, online: true, planError: "the plan can't be read", jobs: [] };
    expect(machineLine(m)).toEqual({ status: "error", text: "Its backup plan can't be used: the plan can't be read" });
  });
  it("tells to set the remote again when the sign-in can't be opened here", () => {
    const base = { settings: settings(), program: { installed: true, running: false }, machines: [], verify: {} } as unknown as CloudBackup;
    expect(signInBanner(base)).toBeNull();
    const b = signInBanner({ ...base, signInError: "sealed for another machine" });
    expect(b?.detail).toMatch(/^Set the storage and its keys again/);
    expect(b?.detail).toContain("sealed for another machine");
    const g = signInBanner({ ...base, settings: settings({ remote: { kind: "drive", signInSet: true } }), signInError: "x" });
    expect(g?.detail).toMatch(/^Sign in to Google again/);
  });
});
