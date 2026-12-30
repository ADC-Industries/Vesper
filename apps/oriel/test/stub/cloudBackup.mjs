// Cloud backup in the stub (used by routes/site.mjs: `/site/cloud-backup…` and the
// storage locations, `/site/storage…`). Presets for the shots: "empty" (nothing set), "missing"
// (the backup program isn't installed), "s3" (S3 storage and a NAS set up, copies done, an old
// failure that is over), "warning" (copying now, a file too large for the hours, an offline
// machine, no site backups, a failed copy to be tried again), "refused" (the storage refuses the
// sign-in), "gone" (the location set was removed), "failing" (a copy failing now), "late" (copies
// late, one on an offline machine), "checking" ("Test my backup" running), "goodReport" /
// "badReport" (its report: all whole; missing, different and unreadable files). "Test my backup"
// in the stub moves on a copy every 3 s and ends with a good report.
// Synthetic names; no real storage.

const NOW = () => Math.floor(Date.now() / 1000);
const HERE = "Booth A (ef405d)";

const baseSettings = () => ({ on: false, location: "", folder: "", fromHour: 1, toHour: 5, keepDays: 30, overdueDays: 2, site: true, library: true, recordings: true, programSettings: false, holdBackPercent: 50 });

const job = (name, over = {}) => ({ name, folder: `Vesper backup/${name}/${HERE}`, running: false, held: false, locationFailed: false, failing: false, overdue: false, bytes: 0, files: 0, ...over });

const backups = (over = {}) => ({ on: false, everyHours: 24, keep: 14, passphraseSet: false, ...over });
const location = (id, name, remote, over = {}) => ({ id, name, remote, limit: "", state: "ok", lastOk: NOW() - 9 * 3600, usedBy: [], ...over });
const offsite = (over = {}) =>
  location("loc-1", "Offsite S3", { kind: "s3", provider: "Wasabi", endpoint: "https://s3.example.invalid", region: "us-east-1", bucket: "grace-chapel-backup", accessKey: "…7890", signInSet: true }, { limit: "2441K", usedBy: ["cloud copy"], ...over });
const nas = () => location("loc-2", "Office NAS", { kind: "smb", host: "nas.example.invalid", share: "Backup", user: "vesper", path: "church", signInSet: true }, { free: 1_800_000_000_000 });

const PRESETS = {
  empty: () => ({ settings: baseSettings(), program: { installed: true, needed: true, running: false }, machines: [{ fingerprint: "", name: "This server", here: true, online: true, folder: HERE, jobs: [] }], verify: {}, siteBackups: backups() }),
  missing: () => ({
    settings: baseSettings(),
    program: { installed: false, needed: true, problem: "backup program not installed (rclone, shipped with IDN)", running: false },
    machines: [{ fingerprint: "", name: "This server", here: true, online: true, folder: HERE, jobs: [] }],
    verify: {},
    siteBackups: backups(),
  }),
  s3: () => ({
    settings: {
      ...baseSettings(),
      on: true,
      location: "loc-1",
      folder: "Vesper backup",
    },
    program: { installed: true, needed: true, running: false },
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
    siteBackups: backups({ on: true, passphraseSet: true, lastAt: NOW() - 10 * 3600 }),
  }),
  warning: () => {
    const s = PRESETS.s3();
    s.program.running = true;
    s.nowAt = NOW() - 120;
    s.siteBackups = backups();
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
  // The storage location's sign-in refused, its machines waiting for it; the settings copies on, Cantor | Live's recordings and settings copied, and a
  // machine whose plan can't be read.
  refused: () => {
    const s = PRESETS.s3();
    s.machines[0].jobs[1] = job("library", { lastOk: NOW() - 33 * 3600, files: 412, bytes: 38_200_000_000, failing: true, locationFailed: true, failedAt: NOW() - 9 * 3600, lastError: "the sign-in was refused" });
    s.settings.programSettings = true;
    s.machines[0].jobs.push(
      job("recordings-desk", { lastOk: NOW() - 9 * 3600, files: 14, bytes: 6_300_000_000 }),
      job("settings-desk", { lastOk: NOW() - 9 * 3600, files: 2, bytes: 48_000 }),
    );
    s.machines.push({ fingerprint: "b7c8d9", name: "Overflow PC", here: false, online: true, folder: "Overflow PC (b7c8d9)", holds: { library: true, recordings: false, settings: true, sync: false }, planError: "the plan can't be read: unknown key \"kind\"", jobs: [] });
    return s;
  },
  // The storage location the setting names is gone.
  gone: () => {
    const s = PRESETS.s3();
    s.locationError = "no storage location loc-1";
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
          { job: "library", machine: HERE, folder: `Vesper backup/library/${HERE}`, ok: false, checked: 350, missing: 62, mismatched: 1, unreadable: 0, missingPaths: missing, mismatchedPaths: ["Media/Announcements/Welcome slide.png"], unreadablePaths: [], notCopied: 0, notCopiedFiles: [] },
          verified("recordings-voice", HERE, 3),
          { job: "library", machine: "Chapel Box (c1d2e3)", folder: "Vesper backup/library/Chapel Box (c1d2e3)", ok: false, checked: 92, missing: 0, mismatched: 0, unreadable: 2, missingPaths: [], mismatchedPaths: [], unreadablePaths: ["Media/Video/Baptism highlights.mov", "Media/Video/Youth camp recap.mp4"], notCopied: 0, notCopiedFiles: [] },
        ],
      },
    };
    return s;
  },
};

function verified(name, machine, checked) {
  return { job: name, machine, folder: `Vesper backup/${name}/${machine}`, ok: true, checked, missing: 0, mismatched: 0, unreadable: 0, missingPaths: [], mismatchedPaths: [], unreadablePaths: [], notCopied: 0, notCopiedFiles: [] };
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
    notCopied: 0,
    results: [verified("site", HERE, 7), verified("library", HERE, 412), verified("recordings-voice", HERE, 3), verified("library", "Chapel Box (c1d2e3)", 96)],
  };
}

/** The storage locations of each preset (none: `empty`, `missing`, `gone`). */
const storageOf = (preset) => ({
  locations: ["empty", "missing"].includes(preset)
    ? []
    : preset === "gone"
      ? [nas()]
      : [nas(), offsite(preset === "refused" ? { state: "refused", error: "SignatureDoesNotMatch: check the secret key", nextRetry: NOW() + 1800 } : {})],
  hold: { mode: "normal" },
  autoPause: true,
});

let state = PRESETS.empty();
let storage = storageOf("empty");
/** A check started here (not a preset's): moves on a copy every 3 s, then ends whole. */
let checkStarted = null;

export function cloudReset(preset = "empty") {
  state = (PRESETS[preset] ?? PRESETS.empty)();
  storage = storageOf(preset);
  checkStarted = null;
  libraryPreset("off");
}

// ---- the media library in the cloud (`/site/cloud-library`)

const GB = 1_000_000_000;
const files = (items, bytes) => ({ items, bytes });
const still = () => ({ waiting: 0, done: 0, total: 0 });
const LIBRARY = {
  off: () => ({ state: "off", location: "", keepFreeGb: 0, recordings: false, here: files(412, 96 * GB), both: files(0, 0), cloud: files(0, 0), up: still(), down: still(), paused: false, free: 31 * GB, problems: [], takeOver: false }),
  on: () => ({
    ...LIBRARY.off(),
    state: "on",
    location: storage.locations[0]?.id ?? "",
    keepFreeGb: 50,
    here: files(18, 4.2 * GB),
    both: files(131, 27 * GB),
    cloud: files(263, 64.8 * GB),
    up: { waiting: 17, name: "Winter Lights Loop.mp4", done: 0.31 * GB, total: 0.74 * GB },
    down: { waiting: 2, name: "Welcome Video.mp4", done: 0.12 * GB, total: 0.2 * GB },
    free: 72.4 * GB,
  }),
  problem: () => ({
    ...LIBRARY.on(),
    up: still(),
    down: still(),
    paused: true,
    problems: [
      `“${storage.locations[0]?.name}” doesn't answer. Files that are only there can't be used until it does; the others can.`,
      "“Old Countdown.mp4” can't come back: the copy in the cloud is gone or damaged. If you have the file, add it again.",
    ],
  }),
  copiesLeft: () => ({ ...LIBRARY.on(), state: "copiesLeft", here: files(0, 0), both: files(412, 96 * GB), cloud: files(0, 0), up: still(), down: still() }),
  takeOver: () => ({ ...LIBRARY.on(), here: files(0, 0), both: files(3, 0.4 * GB), cloud: files(409, 95.6 * GB), up: still(), takeOver: true }),
};
let library = LIBRARY.off();

export function libraryPreset(name) {
  library = LIBRARY[name]();
}

/** Handles `/site/cloud-library…` (admins, checked by the caller). */
export function libraryRoute(req, res, path, { json, apiError, readBody }) {
  if (path === "/site/cloud-library" && req.method === "GET") return json(res, 200, library), true;
  if (path === "/site/cloud-library" && req.method === "PUT") {
    readBody(req, (b) => {
      if (b.on && !storage.locations.some((l) => l.id === b.location)) return apiError(res, 400, "badRequest", "location: choose a storage location");
      const away = library.cloud.items + library.both.items > 0;
      library = b.on ? { ...library, state: "on", location: b.location, keepFreeGb: b.keepFreeGb, recordings: b.recordings } : { ...library, state: away ? "bringingBack" : "off" };
      json(res, 200, library);
    });
    return true;
  }
  if (req.method !== "POST") return false;
  if (path.endsWith("/delete-copies")) library = { ...LIBRARY.off(), here: library.both };
  else if (path.endsWith("/take-over")) library = { ...library, takeOver: false };
  else return false;
  return json(res, 200, library), true;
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
      if (b.on && !b.location) return apiError(res, 400, "badRequest", "choose where copies go first");
      state.settings = { ...state.settings, ...b };
      for (const l of storage.locations) l.usedBy = l.id === b.location ? ["cloud copy"] : [];
      delete state.locationError;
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
      if (!state.settings.location) return apiError(res, 400, "badRequest", "cloud backup has no storage location");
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
  if (path === "/site/cloud-backup/site-backups" && m === "PUT") {
    readBody(req, (b) => {
      const { passphrase, ...rest } = b;
      const set = state.siteBackups.passphraseSet || !!passphrase;
      if (b.on && !set) return apiError(res, 400, "badRequest", "the site's backups need a passphrase first");
      state.siteBackups = { ...state.siteBackups, ...rest, passphraseSet: set };
      push({ type: "siteChanged", parts: ["cloudBackup"] });
      json(res, 200, state);
    });
    return true;
  }
  return false;
}

/** A remote with its sign-in as answers show it. */
const shown = (r) =>
  ({
    s3: { kind: "s3", provider: r.provider, endpoint: r.endpoint || undefined, region: r.region || undefined, bucket: r.bucket, path: r.path || undefined, accessKey: r.accessKey ? `…${r.accessKey.slice(-4)}` : undefined, signInSet: true },
    smb: { kind: "smb", host: r.host, share: r.share, user: r.user || "guest", path: r.path || undefined, signInSet: true },
    folder: { kind: "folder", path: r.path, signInSet: false },
    rclone: { kind: "rclone", signInSet: true },
  })[r.kind];

/** Handles `/site/storage…` (every route is an admin's, checked by the caller). */
export function storageRoute(req, res, path, { json, apiError, readBody, push }) {
  const m = req.method;
  const changed = () => push({ type: "siteChanged", parts: ["storage"] });
  const add = (name, remote, limit) => {
    const l = location(`loc-${storage.locations.length + 1}-new`, name, remote, { limit: limit ?? "", state: "neverUsed", lastOk: undefined });
    storage.locations = [...storage.locations, l].sort((a, b) => a.name.localeCompare(b.name));
    changed();
    return { id: l.id, storage };
  };
  if (path === "/site/storage" && m === "GET") return json(res, 200, storage), true;
  if (path === "/site/storage/locations" && m === "POST") {
    readBody(req, (b) => {
      if (storage.locations.some((l) => l.name === b.name)) return apiError(res, 400, "badRequest", `name: there is a location ${b.name} already`);
      json(res, 200, add(b.name, shown(b.remote), b.limit));
    });
    return true;
  }
  if (path === "/site/storage/auto-pause" && m === "PUT") {
    readBody(req, (b) => {
      storage.autoPause = b.on;
      changed();
      json(res, 200, storage);
    });
    return true;
  }
  if (path === "/site/storage/hold" && m === "PUT") {
    readBody(req, (b) => {
      storage.hold = b.mode === "normal" ? { mode: "normal" } : { mode: b.mode, limit: b.limit, liftsAt: NOW() + (b.liftAfterS ?? 21600) };
      changed();
      json(res, 200, storage);
    });
    return true;
  }
  if (path === "/site/storage/recovery" && m === "POST") return json(res, 200, { name: "vesper-recovery.idnrecovery", data: "c3ludGhldGlj" }), true;
  if (path === "/site/storage/drive/start" && m === "POST") {
    return json(res, 200, { url: "https://accounts.google.com/o/oauth2/auth?access_type=offline&client_id=example.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2F&response_type=code&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file&state=synthetic" }), true;
  }
  if (path === "/site/storage/drive/finish" && m === "POST") {
    readBody(req, (b) => {
      if (!String(b.url ?? "").includes("code=")) return apiError(res, 400, "badRequest", "that address has no sign-in code");
      json(res, 200, b.id ? { id: b.id, storage } : add(b.name, { kind: "drive", path: "IDN", signInSet: true }, b.limit));
    });
    return true;
  }
  const [, id, test] = /^\/site\/storage\/locations\/([^/]+)(\/test)?$/.exec(path) ?? [];
  const l = storage.locations.find((x) => x.id === id);
  if (!l) return false;
  if (test && m === "POST") {
    if (l.state !== "refused") Object.assign(l, { state: "ok", lastOk: NOW() });
    changed();
    return json(res, 200, storage), true;
  }
  if (m === "DELETE") {
    if (l.usedBy.length) return apiError(res, 400, "badRequest", `it is used by ${l.usedBy.join(", ")}`), true;
    storage.locations = storage.locations.filter((x) => x !== l);
    changed();
    return json(res, 200, storage), true;
  }
  if (m === "PUT") {
    readBody(req, (b) => {
      if (b.name) l.name = b.name;
      if (b.limit != null) l.limit = b.limit;
      if (b.remote) Object.assign(l, { remote: { ...shown(b.remote), accessKey: shown(b.remote).accessKey ?? l.remote.accessKey }, state: "neverUsed", error: undefined });
      changed();
      json(res, 200, { id: l.id, storage });
    });
    return true;
  }
  return false;
}
