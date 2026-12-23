// Site ▸ Cloud backup in the stub (used by routes/site.mjs: `/site/cloud-backup`, `…/now`,
// `…/verify`, `…/drive/start`, `…/drive/finish`). Presets for the shots: "empty" (nothing set),
// "missing" (the backup program isn't installed), "s3" (S3 storage, copies done, an old failure
// that is over), "warning" (copying now, a file too large for the hours, an offline machine,
// the site job with nothing to copy, a failed copy to be tried again), "failing" (a copy failing
// now), "late" (copies late, one on an offline machine), "checking" ("Test my backup" running),
// "goodReport" / "badReport" (its report: all whole; missing, different and unreadable files).
// "Test my backup" in the stub moves on a copy every 3 s and ends with a good report.
// Synthetic names; no real storage.

const NOW = () => Math.floor(Date.now() / 1000);
const HERE = "Booth A (ef405d)";

const baseSettings = () => ({ on: false, remote: { kind: "none", signInSet: false }, folder: "", fromHour: 1, toHour: 5, limit: "", keepDays: 30, overdueDays: 2, site: true, library: true, recordings: true, programSettings: false, holdBackPercent: 50 });

const job = (name, over = {}) => ({ name, folder: `Vesper backup/${name}/${HERE}`, running: false, failing: false, overdue: false, bytes: 0, files: 0, ...over });

const PRESETS = {
  empty: () => ({ settings: baseSettings(), program: { installed: true, running: false }, machines: [{ fingerprint: "", name: "This server", here: true, online: true, folder: HERE, jobs: [] }], verify: {} }),
  missing: () => ({
    settings: baseSettings(),
    program: { installed: false, problem: "backup program not installed (rclone, shipped with IDN)", running: false },
    machines: [{ fingerprint: "", name: "This server", here: true, online: true, folder: HERE, jobs: [] }],
    verify: {},
  }),
  s3: () => ({
    settings: {
      ...baseSettings(),
      on: true,
      remote: { kind: "s3", provider: "Wasabi", endpoint: "https://s3.example.invalid", region: "us-east-1", bucket: "grace-chapel-backup", accessKey: "…7890", signInSet: true },
      folder: "Vesper backup",
      limit: "2441K",
    },
    program: { installed: true, running: false },
    nowAt: NOW() - 26 * 3600,
    machines: [
      {
        fingerprint: "",
        name: "This server",
        here: true,
        online: true,
        folder: HERE,
        jobs: [
          job("site", { lastOk: NOW() - 9 * 3600, files: 7, bytes: 18_400_000, lastError: "the remote didn't answer in time", failedAt: NOW() - 4 * 86400 }),
          job("library", { lastOk: NOW() - 9 * 3600, files: 412, bytes: 38_200_000_000 }),
          job("recordings-voice", { lastOk: NOW() - 9 * 3600, files: 3, bytes: 210_000_000 }),
        ],
      },
      { fingerprint: "c1d2e3", name: "Chapel Box", here: false, online: true, folder: "Chapel Box (c1d2e3)", holds: { library: true, recordings: false, settings: false, sync: false }, jobs: [{ ...job("library", { lastOk: NOW() - 8 * 3600, files: 96, bytes: 4_100_000_000 }), folder: "Vesper backup/library/Chapel Box (c1d2e3)" }] },
    ],
    verify: {},
  }),
  warning: () => {
    const s = PRESETS.s3();
    s.program.running = true;
    s.nowAt = NOW() - 120;
    s.machines[0].jobs = [
      job("site", { note: "nothing to copy: no site backups yet (turn on scheduled backups)" }),
      job("library", { running: true, files: 38, bytes: 2_600_000_000, lastOk: NOW() - 33 * 3600, warning: "Easter service.mov (48 GB) can't be sent within the hours at the speed cap: it was cut off at 05:00 and starts again whole next night" }),
      job("recordings-voice", { lastOk: NOW() - 9 * 3600, files: 3, bytes: 210_000_000 }),
    ];
    s.machines.push({ fingerprint: "f9e8d7", name: "Lobby Display", here: false, online: false, folder: "Lobby Display (f9e8d7)", holds: { library: false, recordings: false, settings: false, sync: false }, jobs: [] });
    s.machines.push({ fingerprint: "a1b2c3", name: "Stage PC", here: false, online: true, folder: "Stage PC (a1b2c3)", holds: { library: false, recordings: true, settings: false, sync: false }, jobs: [{ ...job("recordings", { lastError: "the remote refused the sign-in: SignatureDoesNotMatch", failing: true, failedAt: NOW() - 20 * 60, retryAt: NOW() + 4 * 60 }), folder: "Vesper backup/recordings/Stage PC (a1b2c3)" }] });
    return s;
  },
  // A copy failing now (two nights running), another one's old failure that is over.
  // A site backup restored onto this server: the sign-in can't be opened here (set the remote
  // again); the settings copies on, Cantor | Live's recordings and settings copied, and a
  // machine whose plan can't be read.
  signin: () => {
    const s = PRESETS.s3();
    s.signInError = "the sign-in was sealed for another machine";
    s.settings.programSettings = true;
    s.machines[0].jobs.push(
      job("recordings-desk", { lastOk: NOW() - 9 * 3600, files: 14, bytes: 6_300_000_000 }),
      job("settings-desk", { lastOk: NOW() - 9 * 3600, files: 2, bytes: 48_000 }),
    );
    s.machines.push({ fingerprint: "b7c8d9", name: "Overflow PC", here: false, online: true, folder: "Overflow PC (b7c8d9)", holds: { library: true, recordings: false, settings: true, sync: false }, planError: "the plan can't be read: unknown key \"kind\"", jobs: [] });
    return s;
  },
  failing: () => {
    const s = PRESETS.s3();
    s.machines[0].jobs[1] = job("library", { lastOk: NOW() - 3 * 86400, files: 412, bytes: 38_200_000_000, lastError: "the storage is full: QuotaExceeded (the bucket's limit is 50 GB)", failing: true, failedAt: NOW() - 2 * 86400 + 3600, retryAt: NOW() + 40 * 60 });
    return s;
  },
  // Copies late: this server's recordings (not finished for 3 days, cut off each night) and an
  // offline machine's library.
  late: () => {
    const s = PRESETS.s3();
    s.machines[0].jobs[2] = job("recordings-voice", { lastOk: NOW() - 3 * 86400 - 5 * 3600, files: 1, bytes: 900_000_000, overdue: true, warning: "Christmas Eve.wav (31 GB) can't be sent within the hours at the speed cap: it was cut off at 05:00 and starts again whole next night" });
    s.machines[1] = { ...s.machines[1], online: false, jobs: [{ ...s.machines[1].jobs[0], lastOk: NOW() - 6 * 86400, overdue: true }] };
    return s;
  },
  checking: () => {
    const s = PRESETS.s3();
    s.verify = { running: { started: NOW() - 25 * 60, done: 2, of: 4, copy: "Vesper backup/recordings-voice/Booth A (ef405d)" } };
    return s;
  },
  goodReport: () => {
    const s = PRESETS.s3();
    s.verify = { last: goodReport(NOW() - 3 * 3600) };
    return s;
  },
  badReport: () => {
    const s = PRESETS.s3();
    const missing = Array.from({ length: 50 }, (_, i) => `Media/Backgrounds/Motion loop ${String(i + 1).padStart(3, "0")}.mp4`);
    s.verify = {
      last: {
        ok: false,
        started: NOW() - 2 * 3600,
        tookMs: 47 * 60_000,
        stopped: false,
        copies: 4,
        failed: 2,
        checked: 452,
        bytes: 41_900_000_000,
        missing: 62,
        mismatched: 1,
        unreadable: 2,
        results: [
          verified("site", HERE, 7),
          { job: "library", machine: HERE, folder: `Vesper backup/library/${HERE}`, ok: false, checked: 350, missing: 62, mismatched: 1, unreadable: 0, missingPaths: missing, mismatchedPaths: ["Media/Announcements/Welcome slide.png"], unreadablePaths: [] },
          verified("recordings-voice", HERE, 3),
          { job: "library", machine: "Chapel Box (c1d2e3)", folder: "Vesper backup/library/Chapel Box (c1d2e3)", ok: false, checked: 92, missing: 0, mismatched: 0, unreadable: 2, missingPaths: [], mismatchedPaths: [], unreadablePaths: ["Media/Video/Baptism highlights.mov", "Media/Video/Youth camp recap.mp4"] },
        ],
      },
    };
    return s;
  },
};

function verified(name, machine, checked) {
  return { job: name, machine, folder: `Vesper backup/${name}/${machine}`, ok: true, checked, missing: 0, mismatched: 0, unreadable: 0, missingPaths: [], mismatchedPaths: [], unreadablePaths: [] };
}

function goodReport(started) {
  return {
    ok: true,
    started,
    tookMs: 52 * 60_000,
    stopped: false,
    copies: 4,
    failed: 0,
    checked: 518,
    bytes: 42_528_400_000,
    missing: 0,
    mismatched: 0,
    unreadable: 0,
    results: [verified("site", HERE, 7), verified("library", HERE, 412), verified("recordings-voice", HERE, 3), verified("library", "Chapel Box (c1d2e3)", 96)],
  };
}

let state = PRESETS.empty();
/** A check started here (not a preset's): moves on a copy every 3 s, then ends whole. */
let checkStarted = null;

export function cloudReset(preset = "empty") {
  state = (PRESETS[preset] ?? PRESETS.empty)();
  checkStarted = null;
}

/** The started check moved on to now. */
function tick() {
  if (checkStarted == null) return;
  const of = state.verify.running?.of ?? 1;
  const done = Math.floor((Date.now() - checkStarted) / 3000);
  if (done < of) {
    state.verify = { ...state.verify, running: { ...state.verify.running, done, copy: state.machines.flatMap((m) => m.jobs.map((j) => j.folder))[done] } };
    return;
  }
  state.verify = { last: goodReport(Math.floor(checkStarted / 1000)) };
  checkStarted = null;
}

/** Handles `/site/cloud-backup…` (admin rights are checked by the caller: every route is an admin's). */
export function cloudRoute(req, res, path, { json, apiError, readBody, push }) {
  const m = req.method;
  tick();
  if (path === "/site/cloud-backup" && m === "GET") return json(res, 200, state), true;
  if (path === "/site/cloud-backup" && m === "PUT") {
    readBody(req, (b) => {
      if (b.fromHour > 23 || b.toHour > 23) return apiError(res, 400, "badRequest", "the hours are 0 to 23");
      const { remote, ...rest } = b;
      let r = state.settings.remote;
      if (remote) {
        if (remote.kind === "s3") r = { kind: "s3", provider: remote.provider, endpoint: remote.endpoint, region: remote.region, bucket: remote.bucket, accessKey: `…${remote.accessKey.slice(-4)}`, signInSet: true };
        else if (remote.kind === "folder") r = { kind: "folder", path: remote.path, signInSet: false };
        else if (remote.kind === "rclone") r = { kind: "rclone", signInSet: true };
      }
      state.settings = { ...state.settings, ...rest, remote: r };
      push({ type: "siteChanged", parts: ["cloudBackup"] });
      json(res, 200, state);
    });
    return true;
  }
  if (path === "/site/cloud-backup/now" && m === "POST") {
    if (!state.program.installed) return apiError(res, 503, "unavailable", state.program.problem), true;
    state.nowAt = NOW();
    return json(res, 200, state), true;
  }
  if (path === "/site/cloud-backup/verify" && m === "POST") {
    readBody(req, (b) => {
      if (state.settings.remote.kind === "none") return apiError(res, 400, "badRequest", "cloud backup has no remote set");
      if (state.verify.running) return apiError(res, 409, "conflict", "a check already runs");
      const want = b?.machine;
      const of = state.machines.filter((x) => !want || x.fingerprint === want || x.folder === want).flatMap((x) => x.jobs.filter((j) => j.lastOk)).length;
      checkStarted = Date.now();
      state.verify = { ...state.verify, running: { started: NOW(), done: 0, of: Math.max(1, of) } };
      tick();
      push({ type: "siteChanged", parts: ["cloudBackup"] });
      json(res, 200, state);
    });
    return true;
  }
  if (path === "/site/cloud-backup/drive/start" && m === "POST") {
    return json(res, 200, { url: "https://accounts.google.com/o/oauth2/auth?access_type=offline&client_id=example.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2F&response_type=code&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file&state=synthetic" }), true;
  }
  if (path === "/site/cloud-backup/drive/finish" && m === "POST") {
    readBody(req, (b) => {
      if (!String(b.url ?? "").includes("code=")) return apiError(res, 400, "badRequest", "that address has no sign-in code");
      state.settings = { ...state.settings, remote: { kind: "drive", signInSet: true } };
      push({ type: "siteChanged", parts: ["cloudBackup"] });
      json(res, 200, state);
    });
    return true;
  }
  return false;
}
