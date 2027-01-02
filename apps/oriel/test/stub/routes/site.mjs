// The site's stub routes (see server.mjs's header for the interface): a synthetic two-box
// site. "Booth A" (this stub) is the site's server and holds the Codex; "Chapel Box" is a show
// box; the Codex's own membership ("builtIn"), an IDN display node that needs attention and one
// that is offline (an older Node: no machine details; the others report theirs). A machine asks to join, an Oriel computer waits for approval, the site code
// is up. The site's PCs (one row each, with their app keys and role), the rolling pairing code
// and one-time codes, the admin password, and unlocks per session (`X-Vesper-Session`). Settings backups (four sets), restores (one queued for the show box), nightly exports,
// a manual export download and an import with its preview. Names and hosts are made up;
// addresses are documentation ones (192.0.2.x).
//
// Stub control (not part of the API): `POST /api/v1/__stub/site` with
//   {"reset": true}                 everything as at start
//   {"access": "open"|"operatorPcs"|"users"} the access setup; with "operatorPcs" admin actions
//                                    answer 403 until `POST /site/unlock {"password": "correct horse"}`,
//                                    and only for requests with the session token it answered
//                                    (`X-Vesper-Session`); every session ends with a change
//   {"adminPasswordSet": false}     the admin password isn't set
//   {"exportDelay": 3000}           the manual export answers after that many ms
//   {"apiError": "…"|null}          the Site Manager runs without its API (its web page), for
//                                    that reason (null: with it again)
//   {"settingsDamaged": true|false} the server started from a damaged site.json (until a
//                                    settings save, as on the server)
//   {"idnNode": {…}}                the machine's IDN Node as the server has it (`idnNode`)
//   {"ownNode": false}               this server has no IDN Node, so no device of its own
//   {"setup": {setUp, youHold, holder?}} the set-up flag (`SiteStatus.setup`); `POST /site/setup`
//                                    sets the site up, `…/take-over` makes this PC its holder
//   {"local": true|false}           the requests come from the server machine itself (no PC:
//                                    always the site's admin; the server machine's own
//                                    local browser)
//   {"remote": "off"|"ddns"|"cgnat"|"tunnel"} remote access as in ../remoteAccess.mjs's presets
//   {"cloud": "empty"|"missing"|"s3"|"warning"|"refused"|"gone"|"failing"|"late"|"checking"|"goodReport"|"badReport"} cloud backup as in ../cloudBackup.mjs's presets
//   {"cloudLibrary": "off"|"on"|"problem"|"copiesLeft"|"takeOver"} the media library in the cloud, on the same page
//   {"phones": "start"|"none"|"deskOff"|{"paired": "Name"}} the site's phones as in ../phones.mjs's presets
//   {"revoked": "Name"}             a machine of that name was just removed from the site (an event)

import { remotePublic, remoteReset, remoteRoute } from "../remoteAccess.mjs";
import { countsOf } from "./faults.mjs";
import { packsControl, packsEnrol } from "../packs.mjs";
import { phonesPreset, phonesRoute } from "../phones.mjs";
import { cloudReset, cloudRoute, libraryPreset, libraryRoute, storageRoute } from "../cloudBackup.mjs";

// Times count back from the moment the stub (or a reset) set the site up.
let NOW = Date.now();
const at = (minAgo) => new Date(NOW - minAgo * 60_000).toISOString();
const later = (min) => new Date(NOW + min * 60_000).toISOString();
const SERVER_ID = "ef405d09-d621-4bc9-8846-beefcf530b86";
const CHAPEL_ID = "a7c3e512-60d4-4f0b-9b8e-3c21d5f0e7aa";
const ADMIN_PASSWORD = "correct horse";

// This PC (the one Oriel runs on in the shots): its row and its role.
const THIS_PC = { id: "6d6f636b-0000-4000-8000-000000000002", name: "Booth PC" };
const pcKey = (id, minAgo, used = 1) => ({ keyId: id, createdAt: at(minAgo), ...(used !== null ? { lastUsed: at(used) } : {}) });

function initial() {
  NOW = Date.now();
  const snap = (set, seq, minAgo, reason, items, by = { client: "server machine", machine: SERVER_ID }) => ({
    id: `${set}-s${seq}`,
    set,
    seq,
    takenAt: at(minAgo),
    reason,
    by,
    digest: `d${set}${seq}`,
    items,
    bytes: items * 2100,
  });
  const sets = [
    { set: { schemaVersion: 1, id: "set-booth", product: "vesper", machine: SERVER_ID, name: "Booth A", fingerprint: "fp-booth", createdAt: at(90 * 1440) }, thisBox: true, yours: false },
    { set: { schemaVersion: 1, id: "set-chapel", product: "vesper", machine: CHAPEL_ID, name: "Chapel Box", fingerprint: "fp-chapel", createdAt: at(60 * 1440) }, thisBox: false, yours: false },
    { set: { schemaVersion: 1, id: "set-oriel-booth", product: "oriel", machine: "local", name: "Booth PC", createdAt: at(30 * 1440) }, thisBox: false, yours: true },
    { set: { schemaVersion: 1, id: "set-oriel-stage", product: "oriel", machine: "k7", name: "Stage Laptop", createdAt: at(20 * 1440) }, thisBox: false, yours: false },
  ];
  const snapshots = {
    "set-booth": [snap("set-booth", 41, 480, "scheduled", 23), snap("set-booth", 40, 1920, "change", 23), snap("set-booth", 39, 3360, "manual", 22)],
    "set-chapel": [snap("set-chapel", 18, 500, "scheduled", 15, { client: "server machine", machine: CHAPEL_ID }), snap("set-chapel", 17, 2000, "change", 15)],
    "set-oriel-booth": [snap("set-oriel-booth", 9, 35, "upload", 1, { client: "Oriel – Booth PC" })],
    "set-oriel-stage": [snap("set-oriel-stage", 4, 4400, "upload", 1, { client: "Oriel – Stage Laptop" })],
  };
  return {
    access: "open",
    setup: { setUp: true, youHold: false },
    local: false,
    // The alerts somebody acknowledged: one of Chapel Box's (routes/faults.mjs).
    acknowledged: [{ key: "fault:fp-chapel:IDN connection:warning:clock_unlocked", text: "The clock isn't in step with the site", machine: "Chapel Box", by: "Booth PC", at: at(9) }],
    // Unlocked sessions (their tokens), and the admin password.
    sessions: new Set(),
    sessionSeq: 0,
    adminPasswordSet: true,
    pcs: [
      { id: THIS_PC.id, name: THIS_PC.name, role: "operator", launcher: pcKey("k20", 30 * 1440), apps: [{ app: "oriel", key: pcKey("k1", 30 * 1440), state: "inUse" }, { app: "transept", key: pcKey("k25", 30 * 1440, null), state: "notInstalled" }, { app: "cantor", key: pcKey("k27", 30 * 1440, null), state: "notInstalled" }], pairedAt: at(30 * 1440), lastSeen: at(0.2) },
      { id: "pc-1a2b3c4d5e6f7a8b", name: "Stage Laptop", role: "operator", apps: [{ app: "oriel", key: pcKey("k7", 20 * 1440, 2 * 1440), state: "inUse" }], via: "Chapel Box", pairedAt: at(20 * 1440), lastSeen: at(2 * 1440) },
      { id: "6d6f636b-0000-4000-8000-000000000003", name: "Chapel Box", role: "operator", launcher: pcKey("k21", 60 * 1440), apps: [{ app: "oriel", key: pcKey("k22", 60 * 1440, null), state: "notInstalled" }, { app: "transept", key: pcKey("k26", 60 * 1440, 1), state: "inUse" }, { app: "cantor", key: pcKey("k28", 60 * 1440, 2), state: "inUse" }], pairedAt: at(60 * 1440), lastSeen: at(1) },
      { id: "6d6f636b-0000-4000-8000-000000000004", name: "Lobby Display", role: "operator", launcher: pcKey("k23", 40 * 1440), apps: [], pairedAt: at(40 * 1440), lastSeen: at(3) },
      { id: "pc-99aa88bb77cc66dd", name: "Office Browser", role: "operator", apps: [{ app: "oriel", key: pcKey("k24", 12 * 1440, 300), state: "inUse" }], browser: true, pairedAt: at(12 * 1440), lastSeen: at(300) },
    ],
    rollingCode: { code: "604217", role: "operator", kind: "rolling", expiresInSeconds: 412 },
    codesAt: Date.now(),
    minted: [{ code: "771940", role: "operator", kind: "minted", expiresInSeconds: 318, id: 4, madeBy: "admin on Booth PC" }],
    mintedSeq: 4,
    exportDelay: 0,
    apiError: null,
    settingsDamaged: false,
    noAdminUser: false,
    joinMode: "code_or_approval",
    pairingOpen: false,
    idnNode: { mode: "hosted", fingerprint: "fp-booth", siteAddress: "192.0.2.10", siteState: "enrolled", clockLocked: true },
    revision: "r12",
    // The site's name (synthetic); not set: the server's name.
    name: null,
    // What the site needs of a machine's link (IDN's defaults).
    linkNeed: { upKbps: 0, downKbps: 0, rttMs: 500, lossPct: 5 },
    // Off-site join tokens (never the token in the list): one a machine asks with, one used,
    // one ran out.
    offSiteJoins: [
      { id: "t3", name: "Home Office PC", createdAt: at(60), expiresAt: later(1380), state: "asking", usedBy: "fp-home" },
      { id: "t2", name: "Mission Campus Box", createdAt: at(3 * 1440), expiresAt: at(2 * 1440), state: "used", usedBy: "fp-mission" },
      { id: "t1", createdAt: at(9 * 1440), expiresAt: at(8 * 1440), state: "expired" },
    ],
    devices: [
      { fingerprint: "fp-codex", name: "Codex", kind: "app", admin: false, health: "online", problems: [], restarting: [], services: [], node: false, builtIn: true, connections: ["lan"] },
      { fingerprint: "fp-cantor", name: "Cantor", kind: "app", admin: false, health: "online", problems: [], restarting: [], services: [], node: false, builtIn: true, connections: ["lan"] },
      // This server's own IDN Node (`idnNode`): its machine, "Booth A" in routes/updates.mjs.
      { fingerprint: "fp-booth", name: "Booth A", kind: "output", admin: false, health: "online", problems: [], version: "0.4.0-Beta39", connections: ["lan"], idnCompat: "ok", updateManagedBy: "vesper", restarting: [], services: [], node: true, nodeStartedAt: at(3 * 1440 + 240) },
      {
        fingerprint: "fp-chapel",
        // A Vesper box joins its site as "<name> (Vesper)".
        name: "Chapel Box (Vesper)",
        pc: "6d6f636b-0000-4000-8000-000000000003",
        kind: "app",
        admin: false,
        health: "online",
        problems: [],
        version: "0.4.0-Beta39",
        connections: ["lan"],
        idnCompat: "ok",
        restarting: [],
        services: [],
        node: true,
        // A Vesper box: the site's server marks it a pairing relay (output boxes never are).
        relay: true,
        nodeStartedAt: at(3 * 1440 + 238),
        machine: {
          cpu: "Example CPU 8-Core",
          cpus: 16,
          gpus: ["Example GPU 4070"],
          os: "Ubuntu",
          osVersion: "24.04",
          kernel: "6.8.0-49-generic",
          bootedAt: at(3 * 1440 + 240),
          memoryTotal: 32 * 2 ** 30,
          memoryFree: 21.4 * 2 ** 30,
          reportedAt: at(0.2),
        },
      },
      {
        fingerprint: "fp-lobby",
        pc: "6d6f636b-0000-4000-8000-000000000004",
        name: "Lobby Display",
        kind: "output",
        admin: false,
        health: "needsAttention",
        reason: "Running at 1280×720; the source is 1920×1080",
        problems: [{ key: "resolution_mismatch:warning", problem: "resolution_mismatch", level: "warning", text: "Running at 1280×720; the source is 1920×1080", fields: {} }],
        version: "0.4.0-Beta39",
        connections: ["lan"],
        idnCompat: "ok",
        updateManagedBy: "vesper-mosaic-display",
        restarting: [],
        services: [
          { id: "display", name: "Display", state: "running" },
          { id: "audio", name: "Audio", state: "failed" },
          { id: "switcher", name: "Switcher", state: "off" },
          { id: "desktop", name: "Desktop capture", state: "no_session" },
          { id: "recorder", name: "Recorder", state: "unsupported" },
        ],
        node: true,
        // Its Node restarted since the machine started.
        nodeStartedAt: at(125),
        machine: {
          cpu: "Example Mobile CPU 4-Core",
          cpus: 8,
          gpus: ["Example Integrated Graphics", "Example GPU 3060"],
          os: "Windows 11 Pro",
          osVersion: "24H2",
          kernel: "26100.2314",
          bootedAt: at(9 * 60 + 12),
          memoryTotal: 16 * 2 ** 30,
          memoryFree: 5.2 * 2 ** 30,
          reportedAt: at(0.4),
        },
      },
      { fingerprint: "fp-side", name: "Side Screen Node", kind: "output", admin: false, health: "offline", lastSeen: at(3 * 1440 + 200), problems: [], version: "0.3.12-Beta32", idnCompat: "tooOld", restarting: [], services: [{ id: "display", name: "Display", state: "running" }], node: true },
    ],
    joinRequests: [{ id: 7, name: "node-7f3a", kind: "output", fingerprint: "fp-7f3a", code: "527180", address: "192.0.2.71", byCode: false, askedAt: at(2) }],
    pairings: [
      { id: "p3", client: "Youth Laptop", via: "Booth A", address: "192.0.2.88", relayed: false, askedAt: at(4) },
      { id: "p4", client: "Choir Room PC", via: "Booth A", address: "192.0.2.89", relayed: false, askedAt: at(3), launcher: "6d6f636b-0000-4000-8000-000000000001", appKeys: true, checkCode: "305718" },
      // A machine asking off site to join with an off-site join token: not on the site yet.
      { id: "j6", client: "Home Office PC", via: "Booth A", relayed: false, askedAt: at(2), appKeys: false, offSiteJoin: "Home Office PC", askingToJoin: true },
    ],
    joinCode: { id: 12, code: "482913", expiresAt: later(9.7), expiresInSeconds: 581, triesLeft: 5, issuer: "Oriel – Booth PC" },
    events: [
      { name: "join_code_issued", level: "info", text: "A new site code was made", at: at(0.5), codeId: 12, detail: {} },
      { name: "join_requested", level: "info", text: "node-7f3a asks to join the site", at: at(2), fingerprint: "fp-7f3a", requestId: 7, detail: {} },
      { name: "key_requested", level: "info", text: "Youth Laptop asks to pair with Booth A", at: at(4), machine: "Booth A", detail: { pairing: "p3" } },
      // The sound desk late for a moment, and a line whose repeats the log held back.
      { name: "behind", level: "ok", text: "the desk is on time again: it was behind real time for 1005 ms, up to 7.7 ms late", at: at(5), detail: { now: false, count: 12, times: 2, episode_worst_ms: 7.7, lasted_ms: 1005, repeats: 4, threshold_ms: 5 } },
      { name: "behind", level: "warning", text: "the desk fell behind real time: a block started 7.7 ms late (more than 5.0 ms)", at: at(5), detail: { now: true, count: 11, last_ms: 7.7, repeats: 4, threshold_ms: 5 } },
      { name: "link_down", level: "warning", text: "Lobby Box: network link Ethernet 2 is down", at: at(6), detail: { repeats: 3 } },
      { name: "device_offline", level: "warning", text: "Side Screen Node went offline", at: at(3 * 1440 + 200), fingerprint: "fp-side", detail: {} },
      { name: "device_joined", level: "ok", text: "Chapel Box joined the site", at: at(60 * 1440), fingerprint: "fp-chapel", detail: {} },
    ],
    apiKeys: [
      { id: "k1", name: "Oriel – Booth PC", engine: "app:vesper", machine: "*", scope: "control", createdAt: at(30 * 1440), by: "admin", expiresAt: later(3650 * 1440), revoked: false, lastUsed: at(1), lastMachine: "Booth A", pc: THIS_PC.id },
      { id: "k7", name: "Oriel – Stage Laptop", engine: "app:vesper", machine: "*", scope: "control", createdAt: at(20 * 1440), by: "admin (via Chapel Box)", expiresAt: later(3650 * 1440), revoked: false, lastUsed: at(2 * 1440), lastMachine: "Chapel Box", pc: "pc-1a2b3c4d5e6f7a8b" },
      { id: "k9", name: "Oriel – Browser", engine: "app:vesper", machine: "*", scope: "control", createdAt: at(12 * 1440), by: "admin", expiresAt: later(353 * 1440), revoked: true, revokedAt: at(5 * 1440) },
      { id: "k30", name: "Stream Deck – Booth", engine: "app:vesper", machine: "*", scope: "control", createdAt: at(9 * 1440), by: "admin", expiresAt: later(356 * 1440), revoked: false, lastUsed: at(40), lastMachine: "Booth A" },
    ],
    users: [
      { name: "pat.admin", role: "admin", revision: "u1" },
      { name: "sam.ops", role: "operator", revision: "u2" },
    ],
    audit: [
      { at: at(0.5), user: "admin", peer: "192.0.2.15", client: "Oriel – Booth PC", action: "join_code", ok: true, detail: {}, source: "siteManager" },
      { at: at(300), user: "admin", peer: "192.0.2.15", client: "Oriel – Booth PC", action: "codex.backupNow", ok: true, detail: {}, source: "vesper" },
      { at: at(2 * 1440), user: "viewer", peer: "192.0.2.40", client: "Oriel – Stage Laptop", action: "unlock", ok: false, error: "wrong admin password", detail: {}, source: "vesper" },
      { at: at(60 * 1440), user: "admin", peer: "192.0.2.15", client: "Oriel – Booth PC", action: "approve", ok: true, detail: { machine: "Chapel Box" }, source: "siteManager" },
    ],
    membership: { state: "none", connected: false },
    sets,
    snapshots,
    restores: [
      {
        id: "q2",
        set: "set-chapel",
        snapshot: "set-chapel-s17",
        target: CHAPEL_ID,
        targetName: "Chapel Box",
        state: "applied",
        queuedAt: at(3000),
        updatedAt: at(2990),
        expiresAt: at(3000 - 1440),
        by: { client: "Oriel – Booth PC" },
        result: { beforeRestore: snapshots["set-chapel"][1], applied: [], summary: "1 screen changed", restart: [] },
      },
    ],
    exportSettings: { enabled: true, time: "00:30", keepNightly: 7, keepWeekly: 4 },
    passphraseSet: true,
    scheduled: [
      { file: "vesper-codex-2026-11-23.vcodex", createdAt: at(720), bytes: 18_400_000 },
      { file: "vesper-codex-2026-11-22.vcodex", createdAt: at(720 + 1440), bytes: 18_350_000 },
      { file: "vesper-codex-2026-11-21.vcodex", createdAt: at(720 + 2880), bytes: 18_100_000 },
    ],
    imports: {},
    oriel: null,
  };
}

let site = initial();

/** The "link" preset: two machines reached over the site's link (a PC at the youth room, a box
 *  at another campus whose link is slow and busy), and a site that needs 4 Mbit/s each way. */
function linkPreset() {
  const ago = (min) => new Date(Date.now() - min * 60_000).toISOString();
  site.linkNeed = { upKbps: 4000, downKbps: 4000, rttMs: 500, lossPct: 5 };
  site.devices = [
    ...site.devices.filter((d) => d.fingerprint !== "fp-youth" && d.fingerprint !== "fp-mission"),
    {
      fingerprint: "fp-youth",
      name: "Youth Room PC",
      kind: "app",
      admin: false,
      health: "online",
      problems: [],
      version: "0.4.32-Beta67",
      connections: ["link"],
      idnCompat: "ok",
      restarting: [],
      services: [],
      node: true,
      link: {
        machine: "fp-youth",
        transport: "quic",
        rttMs: 38.4,
        upKbps: 180,
        downKbps: 1450,
        upLossPct: 0.2,
        sampledAt: ago(0.1),
        test: { state: "done", startedAt: ago(122), endedAt: ago(121.9), maxBytes: 16 * 1048576, maxMs: 5000, needUpKbps: 4000, needDownKbps: 4000, down: { kbps: 41_200, bytes: 16 * 1048576, ms: 3260, limitedBy: "bytes" }, up: { kbps: 11_800, bytes: 7_375_000, ms: 5000, limitedBy: "time" }, enough: true },
      },
    },
    {
      fingerprint: "fp-mission",
      name: "Mission Campus Box (Vesper)",
      kind: "app",
      admin: false,
      health: "needsAttention",
      reason: "Its link to the site counts as slow",
      problems: [{ key: "site_link_slow:warning", problem: "site_link_slow", level: "warning", text: "Its link to the site counts as slow", fields: {} }],
      version: "0.4.32-Beta67",
      connections: ["link"],
      idnCompat: "ok",
      restarting: [],
      services: [],
      node: true,
      link: {
        machine: "fp-mission",
        transport: "websocket",
        rttMs: 640,
        upKbps: 420,
        downKbps: 3100,
        sampledAt: ago(0.1),
        slow: ["rtt", "test_up"],
        slowSince: ago(35),
        test: { state: "done", startedAt: ago(41), endedAt: ago(40.9), maxBytes: 16 * 1048576, maxMs: 5000, needUpKbps: 4000, needDownKbps: 4000, down: { kbps: 6_900, bytes: 4_312_000, ms: 5000, limitedBy: "time" }, up: { kbps: 1_850, bytes: 1_156_000, ms: 5000, limitedBy: "time" }, enough: false },
      },
    },
  ];
}

/** The stub site's state now (for the other stub routes: admin.mjs's). */
export const stubSite = () => site;

const NOTE = "Media files aren't included: back up the media folder separately.";

function preview(set, snapshot, target = null) {
  const snap = (site.snapshots[set] ?? []).find((s) => s.id === snapshot) ?? site.snapshots[set]?.[0];
  // Onto this box (`?target=`, a replacement for another box): compared with this box's
  // settings now, which the old box's snapshot doesn't hold all of.
  if (target && !set.startsWith("set-oriel"))
    return {
      snapshot: snap,
      changes: [
        { key: "portable/screen/main.json", kind: "screen", id: "main", name: "Main Screen", change: "changed" },
        { key: "portable/look/lyrics.json", kind: "look", id: "lyrics", name: "Lyrics Only", change: "added" },
        { key: "machine/outputBinding/hall.json", kind: "outputBinding", id: "hall", name: "Hall projector", change: "removed" },
        { key: "machine/server.json", kind: "server", name: "Server name", change: "changed", restart: true },
      ],
      unchanged: 9,
      summary: "1 screen changed; 1 look added; 1 output binding removed; the server's name changed",
      restart: ["the server's name"],
    };
  if (set.startsWith("set-oriel"))
    return { snapshot: snap, changes: [{ key: "oriel/preferences.json", kind: "orielPreferences", change: "changed" }], unchanged: 0, summary: "Oriel's preferences changed", restart: [] };
  return {
    snapshot: snap,
    currentAsOf: set === "set-booth" ? undefined : site.snapshots[set]?.[0]?.takenAt,
    changes: [
      { key: "portable/screen/main.json", kind: "screen", id: "main", name: "Main Screen", change: "changed" },
      { key: "portable/screen/confidence.json", kind: "screen", id: "confidence", name: "Confidence", change: "changed" },
      { key: "portable/screen/side.json", kind: "screen", id: "side", name: "Side Wall", change: "changed" },
      { key: "portable/look/lyrics.json", kind: "look", id: "lyrics", name: "Lyrics Only", change: "changed" },
      { key: "portable/look/lower.json", kind: "look", id: "lower", name: "Lower Third", change: "changed" },
      { key: "machine/output/ndi-1.json", kind: "output", id: "ndi-1", name: "Stream feed", change: "added" },
      { key: "machine/server.json", kind: "server", name: "Server name", change: "changed", restart: true },
    ],
    unchanged: 16,
    summary: "3 screens, 2 looks changed; 1 output binding added; the server's name changed",
    restart: ["the server's name"],
  };
}

function importPreview(id) {
  const col = (cid, name, documents, seq, minAgo) => ({ id: cid, name, documents, seq, lastChangeAt: at(minAgo) });
  const collections = [
    { collection: col("6c931ace-df87-4f16-960c-43669b655534", "Booth A", 19, 412, 200), comparison: "same", here: col("6c931ace-df87-4f16-960c-43669b655534", "Booth A", 19, 412, 200), active: true, tooNew: false },
    { collection: col("c-main", "Main Hall", 61, 980, 60), comparison: "newer", here: col("c-main", "Main Hall", 58, 951, 1500), active: false, tooNew: false },
    { collection: col("c-youth", "Youth Room", 9, 77, 9000), comparison: "older", here: col("c-youth", "Youth Room", 11, 90, 300), active: false, tooNew: false },
    { collection: col("c-retreat", "Retreat Weekend", 24, 130, 20000), comparison: "new", active: false, tooNew: false },
    { collection: col("c-old", "Old Chapel Songs", 40, 300, 40000), comparison: "inTrash", here: col("c-old", "Old Chapel Songs", 40, 300, 40000), active: false, tooNew: false },
  ];
  return {
    id,
    manifest: {
      format: "vesper-codex",
      formatVersion: 1,
      createdAt: at(1500),
      reason: "manual",
      codexId: "2adb06a5-2d13-4c9f-a48b-59728c980931",
      serverId: SERVER_ID,
      serverName: "Booth A",
      version: "1.4.2",
      collections: collections.map((c) => c.collection),
      backupSets: 3,
      snapshots: 11,
      site: true,
      mediaIncluded: false,
    },
    sealedAt: at(1500),
    collections,
    backupSets: [
      { id: "set-booth", product: "vesper", machine: SERVER_ID, name: "Booth A", snapshots: 6, present: true },
      { id: "set-hall", product: "vesper", machine: "b1d2", name: "Hall Box (removed)", snapshots: 4, present: false },
      { id: "set-oriel-booth", product: "oriel", machine: "local", name: "Booth PC", snapshots: 1, present: true },
    ],
    site: true,
    mediaIncluded: false,
    note: NOTE,
  };
}

const ADMIN_WRITES = /^\/site\/(name|settings|join-requests|pairing|join-code|join-codes|devices|pairings|pcs|pairing-codes|admin-password|api-keys|users|password|join|leave|remote-access|cloud-backup|cloud-library|storage|link-need|off-site-joins|alerts)|^\/codex\/(backups\/.+\/restore|backups\/restores|backups\/snapshots$|export)/;
/** Reads only an admin may make. */
const ADMIN_READS = /^\/site\/(settings|pairing-code|pairing-codes|cloud-backup|cloud-library|storage|off-site-joins)$/;

export default function siteRoutes(ctx) {
  const { json, apiError } = ctx;

  const readBody = (req, fn) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      let v = {};
      try {
        v = body ? JSON.parse(body) : {};
      } catch {
        v = { _raw: body.length };
      }
      fn(v);
    });
  };
  const pcRow = () => site.pcs.find((p) => p.id === THIS_PC.id);
  /** The request's session is unlocked (its `X-Vesper-Session` names an unlocked one). */
  const unlockedFor = (req) => site.access === "operatorPcs" && site.sessions.has(String(req.headers["x-vesper-session"] ?? ""));
  /** Who a request acts as: this PC, with its role (Operator PCs), unlocked per session. */
  const you = (req) => {
    // Signed in with the admin password from a computer that isn't paired: no PC.
    if (req.headers.authorization === "Bearer vlogin1-stub") return { access: site.access, signedIn: false, unlocked: true, unlockSecondsLeft: 1800, role: "admin" };
    // The server machine itself: always the site's admin, no PC.
    if (site.local) return { access: site.access, signedIn: false, unlocked: false, role: "admin" };
    const unlocked = unlockedFor(req);
    const role = site.access === "open" || unlocked ? "admin" : site.access === "operatorPcs" ? (pcRow()?.role ?? "operator") : "viewer";
    return {
      access: site.access,
      signedIn: false,
      unlocked,
      ...(unlocked ? { unlockSecondsLeft: 1800 } : {}),
      role,
      pc: { id: THIS_PC.id, name: pcRow()?.name ?? THIS_PC.name, role: pcRow()?.role ?? "operator" },
    };
  };
  const isAdmin = (req) => you(req).role === "admin";
  /** The codes with their time counted from when they were made or read. */
  const codesNow = () => {
    const gone = Math.floor((Date.now() - site.codesAt) / 1000);
    site.codesAt = Date.now();
    site.rollingCode.expiresInSeconds -= gone;
    if (site.rollingCode.expiresInSeconds <= 0) site.rollingCode = { ...site.rollingCode, code: String(100000 + Math.floor(Math.random() * 900000)), expiresInSeconds: 600 };
    site.minted = site.minted.map((c) => ({ ...c, expiresInSeconds: c.expiresInSeconds - gone })).filter((c) => c.expiresInSeconds > 0);
  };
  const status = (req) => ({
    name: site.name ?? "Booth Mac",
    nameSet: site.name !== null,
    enabled: true,
    running: true,
    joinMode: site.joinMode,
    pairingOpen: site.pairingOpen,
    siteId: "3f9a0c12d4e5b6a7",
    discoveryPort: 5959,
    ...(site.apiError ? { apiError: site.apiError } : { apiPort: 29202 }),
    ...(site.settingsDamaged ? { settingsDamaged: true } : {}),
    ...(site.noAdminUser ? { noAdminUser: true } : {}),
    you: you(req),
    revision: site.revision,
    setup: site.setup,
    membership: site.membership,
    // The machine's IDN Node, hosted in the server (synthetic values).
    idnNode: site.idnNode,
  });
  const exportStatus = () => ({
    settings: site.exportSettings,
    folder: site.exportSettings.folder || "/var/lib/vesper/codex/exports",
    passphraseSet: site.passphraseSet,
    active: site.exportSettings.enabled && site.passphraseSet,
    problem: !site.passphraseSet && site.exportSettings.enabled ? "No passphrase is stored: nightly exports don't run until one is set." : undefined,
    last: site.scheduled[0],
    nextAt: site.exportSettings.enabled ? later(12 * 60) : undefined,
    mediaIncluded: false,
    note: NOTE,
  });
  const ok = (res) => {
    res.writeHead(204);
    res.end();
    return true;
  };

  return function handle(req, res, { path, parts, query }) {
    const m = req.method;
    if (path === "/__stub/site" && m === "POST") {
      readBody(req, (b) => {
        if (b.reset) {
          site = initial();
          remoteReset();
          cloudReset();
          phonesPreset();
          ctx.push({ type: "siteChanged", parts: ["status"] });
        }
        if (b.access) {
          site.access = b.access;
          site.sessions.clear();
        }
        if (b.adminPasswordSet !== undefined) site.adminPasswordSet = b.adminPasswordSet;
        if (b.exportDelay !== undefined) site.exportDelay = b.exportDelay;
        if (b.apiError !== undefined) site.apiError = b.apiError;
        if (b.settingsDamaged !== undefined) site.settingsDamaged = b.settingsDamaged;
        if (b.noAdminUser !== undefined) site.noAdminUser = b.noAdminUser;
        if (b.idnNode) site.idnNode = b.idnNode;
        if (b.ownNode === false) {
          site.devices = site.devices.filter((d) => d.fingerprint !== "fp-booth");
          site.idnNode = { mode: "unavailable" };
        }
        if (b.setup) {
          site.setup = b.setup;
          ctx.push({ type: "siteChanged", parts: ["status"] });
        }
        if (b.local !== undefined) site.local = b.local;
        if (b.remote) {
          remoteReset(b.remote);
          ctx.push({ type: "siteChanged", parts: ["remoteAccess"] });
        }
        if (b.cloud) {
          cloudReset(b.cloud);
          ctx.push({ type: "siteChanged", parts: ["cloudBackup", "storage"] });
        }
        if (b.cloudLibrary) libraryPreset(b.cloudLibrary);
        if (b.phones) {
          phonesPreset(b.phones);
          ctx.push({ type: "siteChanged", parts: ["phones"] });
        }
        if (b.link) {
          linkPreset();
          ctx.push({ type: "siteChanged", parts: ["devices"] });
        }
        if (b.revoked) site.events = [{ name: "device_revoked", level: "info", text: `${b.revoked} was removed from the site`, at: new Date().toISOString(), machine: b.revoked, fingerprint: "d4c3b2a1", detail: {} }, ...site.events];
        json(res, 200, { ok: true });
      });
      return true;
    }
    if (path === "/__stub/packs" && m === "POST") return readBody(req, (b) => (packsControl(b), json(res, 200, { ok: true }))), true;
    if (path === "/phones/enrol" && m === "POST") return readBody(req, (b) => packsEnrol(res, b, { json, apiError })), true;
    if (parts[0] === "phones") return phonesRoute(req, res, path, { json, apiError, readBody, push: (e) => ctx.push(e), admin: isAdmin(req) });
    if (parts[0] !== "site" && !(parts[0] === "codex" && (parts[1] === "backups" || parts[1] === "export"))) return false;

    // Admin actions (and admin reads) of a window that isn't an admin: 403 (the unlock itself
    // and `DELETE /site/pcs/me` never are).
    const adminNeeded =
      (m !== "GET" && ADMIN_WRITES.test(path) && path !== "/site/unlock" && path !== "/site/pcs/me" && !path.endsWith("/link-test")) || (m === "GET" && ADMIN_READS.test(path));
    if (adminNeeded && !isAdmin(req)) {
      apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first.");
      return true;
    }
    const settings = () => ({ enabled: true, joinMode: site.joinMode, access: site.access, adminPasswordSet: site.adminPasswordSet, revision: site.revision });

    if (path === "/site/remote-access") return remoteRoute(req, res, { json, apiError, readBody, push: (e) => ctx.push(e) });
    if (path.startsWith("/site/storage") && storageRoute(req, res, path, { json, apiError, readBody, push: (e) => ctx.push(e) })) return true;
    if (path.startsWith("/site/cloud-library") && libraryRoute(req, res, path, { json, apiError, readBody })) return true;
    if (path.startsWith("/site/cloud-backup") && cloudRoute(req, res, path, { json, apiError, readBody, push: (e) => ctx.push(e) })) return true;

    // ---------------------------------------------------------------- site access
    if (path === "/site/pcs" && m === "GET") return json(res, 200, [...site.pcs].sort((a, b) => a.name.localeCompare(b.name))), true;
    if (path === "/site/pcs/me" && m === "DELETE") return apiError(res, 409, "conflict", "This PC's row has a Launcher key"), true;
    if (parts[1] === "pcs" && parts[2]) {
      const pc = site.pcs.find((p) => p.id === parts[2]);
      if (!pc) return apiError(res, 404, "notFound", "No such PC"), true;
      if (m === "DELETE") {
        site.pcs = site.pcs.filter((p) => p !== pc);
        site.apiKeys = site.apiKeys.map((k) => (k.pc === pc.id ? { ...k, revoked: true, revokedAt: new Date().toISOString() } : k));
        ctx.push({ type: "siteChanged", parts: ["pcs", "apiKeys"] });
        return ok(res);
      }
      readBody(req, (b) => {
        if (b.name !== undefined) {
          const n = String(b.name).trim();
          if (!n || [...n].length > 40) return apiError(res, 400, "badRequest", "a PC's name is 1 to 40 characters");
          pc.name = n;
        }
        if (b.role) pc.role = b.role;
        ctx.push({ type: "siteChanged", parts: ["pcs"] });
        json(res, 200, pc);
      });
      return true;
    }
    if (path === "/site/pairing-code" && m === "GET") return codesNow(), json(res, 200, site.rollingCode), true;
    if (path === "/site/pairing-codes" && m === "GET") return codesNow(), json(res, 200, site.minted), true;
    if (path === "/site/pairing-codes" && m === "POST") {
      readBody(req, (b) => {
        codesNow();
        if (site.minted.length >= 8) return apiError(res, 409, "conflict", "8 one-time codes are waiting already");
        const c = { code: String(100000 + Math.floor(Math.random() * 900000)), role: b.role === "admin" ? "admin" : "operator", kind: "minted", expiresInSeconds: 600, id: ++site.mintedSeq, madeBy: "admin on Booth PC" };
        site.minted = [c, ...site.minted];
        ctx.push({ type: "siteChanged", parts: ["pairingCodes"] });
        json(res, 201, c);
      });
      return true;
    }
    if (parts[1] === "pairing-codes" && parts[2] && m === "DELETE") {
      const before = site.minted.length;
      site.minted = site.minted.filter((c) => String(c.id) !== parts[2]);
      if (site.minted.length === before) return apiError(res, 404, "notFound", "No such code"), true;
      ctx.push({ type: "siteChanged", parts: ["pairingCodes"] });
      return ok(res);
    }
    if (path === "/site/admin-password" && m === "PUT") {
      readBody(req, (b) => {
        // (The server machine itself resets it without the current one.)
        if (site.adminPasswordSet && !(site.local && b.current === undefined) && b.current !== ADMIN_PASSWORD) return apiError(res, 401, "unauthorized", "Wrong admin password");
        if (!b.password || [...b.password].length < 8) return apiError(res, 400, "badRequest", "The admin password needs at least 8 characters");
        site.adminPasswordSet = true;
        ok(res);
      });
      return true;
    }

    // ---------------------------------------------------------------- site
    if (path === "/site" && m === "GET") return json(res, 200, status(req)), true;
    if (path === "/site/setup" && m === "POST") {
      readBody(req, (b) => {
        if (site.setup.setUp) return apiError(res, 409, "conflict", "This site is set up already");
        if (!site.setup.youHold && !site.local) return apiError(res, 409, "conflict", `The setup is held by ${site.setup.holder?.name ?? "another PC"}`);
        if (b.adminPassword !== undefined && [...b.adminPassword].length < 8) return apiError(res, 400, "badRequest", "The admin password needs at least 8 characters");
        if (b.access === "operatorPcs" && !site.adminPasswordSet && !b.adminPassword) return apiError(res, 400, "badRequest", "Operator PCs needs the admin password");
        if (b.adminPassword) site.adminPasswordSet = true;
        site.access = b.access ?? site.access;
        site.sessions.clear();
        site.setup = { setUp: true, youHold: false };
        site.pcs = site.pcs.map(({ setupHolder: _h, ...p }) => p);
        ctx.push({ type: "siteChanged", parts: ["status", "session"] });
        json(res, 200, status(req));
      });
      return true;
    }
    if (path === "/site/setup/take-over" && m === "POST") {
      if (site.setup.setUp) return apiError(res, 409, "conflict", "This site is set up already"), true;
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "Taking over the setup is for the site's admins"), true;
      site.setup = { setUp: false, youHold: true, holder: { pcId: THIS_PC.id, name: pcRow()?.name ?? THIS_PC.name } };
      site.pcs = site.pcs.map((p) => ({ ...p, setupHolder: p.id === THIS_PC.id || undefined }));
      ctx.push({ type: "siteChanged", parts: ["status", "pcs"] });
      return json(res, 200, status(req)), true;
    }
    if (path === "/site/settings") {
      if (m === "GET") return json(res, 200, settings()), true;
      readBody(req, (b) => {
        // Like the server: whole settings, or 400.
        const missing = ["enabled", "joinMode", "access"].find((k) => b[k] === undefined);
        if (missing) return apiError(res, 400, "badRequest", `invalid JSON: missing field \`${missing}\``);
        if (b.joinMode) site.joinMode = b.joinMode;
        if (b.access && b.access !== site.access) {
          if (b.access === "operatorPcs" && !site.adminPasswordSet) return apiError(res, 409, "conflict", "Set the admin password first");
          if (b.access === "users" && !site.users.some((u) => u.role === "admin")) return apiError(res, 409, "conflict", "Add an admin user first");
          site.access = b.access;
          // A change of the setup ends every session.
          site.sessions.clear();
          ctx.push({ type: "siteChanged", parts: ["status", "session"] });
        }
        // Setting the access again (even the same) ends the lockdown after damaged settings.
        site.settingsDamaged = false;
        site.revision = `r${Number(site.revision.slice(1)) + 1}`;
        json(res, 200, settings());
      });
      return true;
    }
    if (path === "/site/name" && m === "PUT") {
      readBody(req, (b) => {
        const n = String(b.name ?? "").trim();
        if (!n || [...n].length > 60) return apiError(res, 400, "badRequest", "the site's name is 1 to 60 characters");
        site.name = n;
        json(res, 200, { name: n });
      });
      return true;
    }
    if (path === "/site/session") {
      if (m === "GET") return json(res, 200, you(req)), true;
      if (m === "DELETE") return site.sessions.delete(String(req.headers["x-vesper-session"] ?? "")), ok(res);
      readBody(req, () => apiError(res, 401, "unauthorized", "Wrong user name or password"));
      return true;
    }
    if (path === "/site/unlock") {
      if (m === "DELETE") return site.sessions.delete(String(req.headers["x-vesper-session"] ?? "")), ok(res);
      readBody(req, (b) => {
        if (site.access !== "operatorPcs") return apiError(res, 409, "conflict", "Unlocking is for access operatorPcs");
        if (b.password !== ADMIN_PASSWORD) return apiError(res, 401, "unauthorized", "Wrong admin password");
        // A new session for this window (or the one it sent, unlocked again).
        const token = String(req.headers["x-vesper-session"] ?? "") || `stub-session-${++site.sessionSeq}`;
        site.sessions.add(token);
        req.headers["x-vesper-session"] = token;
        json(res, 200, { ...you(req), session: token });
      });
      return true;
    }
    if (path === "/site/devices" && m === "GET") {
      const acked = new Set(site.acknowledged.map((a) => a.key));
      return json(res, 200, site.devices.map((d) => ({ ...d, faults: d.health === "offline" ? undefined : countsOf(d.fingerprint, acked) }))), true;
    }
    if (path === "/site/alerts/acknowledged" && m === "GET") return json(res, 200, site.acknowledged), true;
    if ((path === "/site/alerts/acknowledged" || path === "/site/alerts/acknowledged/undo") && m === "POST") {
      readBody(req, (b) => {
        const by = you(req).pc?.name ?? "The server's own PC";
        const now = new Date().toISOString();
        const was = site.acknowledged.find((a) => a.key === b.key);
        const say = (name, text, a) => {
          site.events = [{ name, level: "info", text: `${by} ${text}: ${a.text}${a.machine ? ` (${a.machine})` : ""}`, at: now, ...(a.machine ? { machine: a.machine } : {}), detail: { key: a.key } }, ...site.events];
          ctx.push({ type: "siteEvent", event: site.events[0] });
          ctx.push({ type: "siteChanged", parts: ["alerts", "devices"] });
        };
        if (path.endsWith("/undo")) {
          site.acknowledged = site.acknowledged.filter((a) => a.key !== b.key);
          if (was) say("alert_acknowledge_undone", "put back as open", was);
        } else if (!was) {
          const a = { key: b.key, text: b.text, ...(b.machine ? { machine: b.machine } : {}), by, at: now };
          site.acknowledged = [a, ...site.acknowledged];
          say("alert_acknowledged", "acknowledged", a);
        }
        json(res, 200, site.acknowledged);
      });
      return true;
    }
    if (path === "/site/off-site-joins" && m === "GET") return json(res, 200, site.offSiteJoins), true;
    if (path === "/site/off-site-joins" && m === "POST") {
      readBody(req, (b) => {
        if (!remotePublic()) return apiError(res, 409, "conflict", "Set up remote access first (Vesper Site Manager ▸ Remote access: a public address): without one, a machine outside the site's network can't reach the site with the token");
        const hours = b.hours ?? 24;
        if (hours < 1 || hours > 168) return json(res, 400, { error: { code: "badRequest", message: "an off-site join token lasts 1 to 168 hours", field: "hours" } });
        const id = `t${site.offSiteJoins.length + 1}`;
        const join = { id, ...(b.name ? { name: b.name } : {}), createdAt: new Date().toISOString(), expiresAt: new Date(Date.now() + hours * 3600_000).toISOString(), state: "waiting" };
        site.offSiteJoins = [join, ...site.offSiteJoins];
        // A synthetic token (not a real one) and its QR code: a fixed pattern of squares.
        const token = "IDNJ1-eyJ2IjoxLCJzaXRlIjoic3ludGhldGljLWV4YW1wbGUiLCJ1cmxzIjpbImlkbjovL2dyYWNlLWNoYXBlbC10ZXN0LmR1Y2tkbnMub3JnOjI5MjA2Il0sInNlY3JldCI6IkVYQU1QTEUtT05MWS0wMDAwIn0";
        let path = "";
        for (let y = 0; y < 29; y++) for (let x = 0; x < 29; x++) if ((x * 7 + y * 13 + x * y) % 3 === 0 || (x < 7 && y < 7) || (x > 21 && y < 7) || (x < 7 && y > 21)) path += `M${x + 4},${y + 4}h1v1h-1z`;
        const qrSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 37 37" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="${path}" fill="#000"/></svg>`;
        json(res, 201, { join, token, qrSvg });
      });
      return true;
    }
    if (parts[1] === "off-site-joins" && parts[2] && m === "DELETE") {
      const j = site.offSiteJoins.find((x) => x.id === parts[2]);
      if (!j) return apiError(res, 404, "notFound", `no off-site join token ${parts[2]}`), true;
      if (j.state === "used") return apiError(res, 409, "conflict", "that token was used: a machine joined with it"), true;
      if (j.state === "refused") return apiError(res, 409, "conflict", "the machine that asked with that token was refused already"), true;
      if (j.state === "asking") {
        // Taken back while a machine asks with it: that machine is refused.
        j.state = "refused";
        site.pairings = site.pairings.filter((x) => !(x.askingToJoin && x.offSiteJoin === (j.name ?? j.id)));
        return ok(res);
      }
      site.offSiteJoins = site.offSiteJoins.filter((x) => x !== j);
      return ok(res);
    }
    if (path === "/site/link-need" && m === "GET") return json(res, 200, site.linkNeed), true;
    if (path === "/site/link-need" && m === "PUT") {
      readBody(req, (b) => {
        site.linkNeed = { ...site.linkNeed, ...b };
        json(res, 200, site.linkNeed);
      });
      return true;
    }
    if (parts[1] === "devices" && parts[3] === "link-test" && m === "POST") {
      const d = site.devices.find((x) => x.fingerprint === parts[2]);
      if (!d) return apiError(res, 404, "notFound", "No such device"), true;
      if (!d.link) return apiError(res, 409, "conflict", `${d.name} isn't connected over the site's link now: the test measures that link`), true;
      // The campus box's link carries a stream: IDN refuses a test over 2 Mbit/s.
      if (d.fingerprint === "fp-mission") return apiError(res, 409, "conflict", "Busy: try when it is idle (the link carries 3100 kbit/s down, over the 2000 kbit/s a test allows)"), true;
      if (d.link.test?.state === "running") return apiError(res, 409, "conflict", "Busy: try when it is idle (a test of this machine runs)"), true;
      const started = new Date().toISOString();
      d.link.test = { state: "running", startedAt: started, maxBytes: 16 * 1048576, maxMs: 5000, needUpKbps: site.linkNeed.upKbps, needDownKbps: site.linkNeed.downKbps };
      setTimeout(() => {
        d.link.test = {
          ...d.link.test,
          state: "done",
          endedAt: new Date().toISOString(),
          down: { kbps: 38_400, bytes: 16 * 1048576, ms: 3495, limitedBy: "bytes" },
          up: { kbps: 9_350, bytes: 5_843_000, ms: 5000, limitedBy: "time" },
          enough: true,
        };
        site.events = [{ name: "site_link_tested", level: "info", text: `Link test of ${d.name}: 38.4 Mbit/s down, 9.4 Mbit/s up`, at: new Date().toISOString(), fingerprint: d.fingerprint, machine: d.name, detail: {} }, ...site.events];
        ctx.push({ type: "siteChanged", parts: ["devices"] });
      }, 3000);
      return json(res, 200, d), true;
    }
    if (parts[1] === "devices" && parts[2]) {
      const d = site.devices.find((x) => x.fingerprint === parts[2]);
      if (!d) return apiError(res, 404, "notFound", "No such device"), true;
      if (parts.length === 3 && m === "DELETE") {
        if (d.builtIn) return apiError(res, 409, "conflict", "The Codex's own membership can't be removed"), true;
        site.devices = site.devices.filter((x) => x !== d);
        site.events = [{ name: "device_revoked", level: "info", text: `${d.name} was removed from the site`, at: new Date().toISOString(), fingerprint: d.fingerprint, detail: {} }, ...site.events];
        return ok(res);
      }
      if (parts[3] === "relay" && m === "POST") {
        if (d.builtIn) return apiError(res, 409, "conflict", "The Codex's own membership relays nothing"), true;
        readBody(req, (b) => {
          // Only a Vesper box (an app joined as "<name> (Vesper)") is marked (M-6).
          if (b.on && !(d.kind === "app" && / \(Vesper\)$/.test(d.name) && d.name.length > " (Vesper)".length))
            return apiError(res, 409, "conflict", `${d.name} isn't a Vesper box: only a Vesper box relays Oriel pairings`);
          if (b.on) d.relay = true;
          else delete d.relay;
          ok(res);
        });
        return true;
      }
      if (parts[3] === "logs" && m === "GET" && !parts[4])
        return (
          json(res, 200, [
            { snapshot: "2026-11-23T13-58-00Z", files: [{ name: "node.log", size: 48_210 }, { name: "display.log", size: 12_004 }] },
            { snapshot: "2026-11-20T09-12-00Z", files: [{ name: "node.log", size: 31_870 }] },
          ]),
          true
        );
      if (parts[3] === "logs" && parts[5] && m === "GET") {
        res.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" });
        res.end(
          [
            `13:52:01 INFO  ${d.name}: node started (1.4.1)`,
            "13:52:02 INFO  joined site 3f9a0c12d4e5b6a7",
            "13:52:04 INFO  output 1: 1280x720 @ 60 Hz",
            "13:52:04 WARN  source is 1920x1080, scaling down",
            "13:57:40 INFO  identify requested (10 s)",
          ].join("\n"),
        );
        return true;
      }
      return ok(res);
    }
    if (path === "/site/join-requests" && m === "GET") return json(res, 200, site.joinRequests), true;
    if (parts[1] === "join-requests" && parts[3]) {
      const id = Number(parts[2]);
      const r = site.joinRequests.find((x) => x.id === id);
      readBody(req, (b) => {
        site.joinRequests = site.joinRequests.filter((x) => x.id !== id);
        if (r && parts[3] === "approve") {
          const name = b.name || r.name;
          site.devices = [...site.devices, { fingerprint: r.fingerprint, name, kind: r.kind, admin: false, health: "online", problems: [], version: "1.4.2", restarting: [], services: [], node: true }];
          site.events = [{ name: "device_joined", level: "ok", text: `${name} joined the site`, at: new Date().toISOString(), detail: {} }, ...site.events];
        } else if (r) site.events = [{ name: "join_denied", level: "info", text: `${r.name} was refused`, at: new Date().toISOString(), detail: {} }, ...site.events];
        ok(res);
      });
      return true;
    }
    if (path === "/site/pairings" && m === "GET") return json(res, 200, site.pairings), true;
    if (parts[1] === "pairings" && parts[3]) {
      const p = site.pairings.find((x) => x.id === parts[2]);
      readBody(req, (b) => {
        site.pairings = site.pairings.filter((x) => x !== p);
        if (p && parts[3] === "approve") {
          const id = p.launcher ?? `pc-${String(Date.now()).padStart(16, "0").slice(-16)}`;
          const k = (kid) => ({ keyId: kid, createdAt: new Date().toISOString() });
          site.pcs = [
            ...site.pcs,
            { id, name: p.client, role: b.role ?? "operator", ...(p.launcher ? { launcher: k("k12l") } : {}), apps: p.launcher ? (p.appKeys ? [{ app: "oriel", key: k("k12"), state: "notInstalled" }, { app: "transept", key: k("k12t"), state: "notInstalled" }, { app: "cantor", key: k("k12c"), state: "notInstalled" }] : []) : [{ app: "oriel", key: k("k12"), state: "inUse" }], pairedAt: new Date().toISOString() },
          ];
          site.apiKeys = [{ id: "k12", name: `Oriel – ${p.client}`, engine: "app:vesper", machine: "*", scope: "control", createdAt: new Date().toISOString(), by: "admin", expiresAt: later(3650 * 1440), revoked: false, pc: id }, ...site.apiKeys];
        }
        if (p) site.events = [{ name: parts[3] === "approve" ? "key_request_cancelled" : "key_request_cancelled", level: "info", text: `${p.client} was ${parts[3] === "approve" ? "approved" : "refused"}`, at: new Date().toISOString(), detail: {} }, ...site.events];
        ok(res);
      });
      return true;
    }
    if (path === "/site/pairing") {
      site.pairingOpen = m === "POST";
      return ok(res);
    }
    if (path === "/site/join-code") {
      if (m === "GET") return site.joinCode ? json(res, 200, site.joinCode) : apiError(res, 404, "notFound", "No site code"), true;
      const n = String(100000 + Math.floor(Math.random() * 900000));
      site.joinCode = { id: site.joinCode ? site.joinCode.id + 1 : 1, code: n, expiresAt: later(10), expiresInSeconds: 600, triesLeft: 5, issuer: "Oriel – Booth PC" };
      return json(res, 201, site.joinCode), true;
    }
    if (path === "/site/api-keys" && m === "GET") return json(res, 200, site.apiKeys), true;
    if (parts[1] === "api-keys" && parts[2] && m === "DELETE") {
      site.apiKeys = site.apiKeys.map((k) => (k.id === parts[2] ? { ...k, revoked: true, revokedAt: new Date().toISOString() } : k));
      return ok(res);
    }
    if (path === "/site/users" && m === "GET") return json(res, 200, site.users), true;
    if (path === "/site/audit" && m === "GET") return json(res, 200, site.audit), true;
    if (path === "/site/events" && m === "GET") return json(res, 200, site.events.slice(0, Number(query.get?.("n") ?? 50) || 50)), true;
    if (path === "/site/membership" && m === "GET") return json(res, 200, site.membership), true;
    if (path === "/site/join") {
      readBody(req, (b) => {
        site.membership = { state: "waitingForApproval", server: b.server, code: "604118", connected: false };
        json(res, 200, site.membership);
      });
      return true;
    }
    if (path === "/site/leave") {
      site.membership = { state: "none", connected: false };
      return ok(res);
    }

    // ---------------------------------------------------------------- settings backups
    if (path === "/codex/backups" && m === "GET")
      return json(res, 200, site.sets.map((s) => ({ ...s, snapshots: site.snapshots[s.set.id].length, latest: site.snapshots[s.set.id][0] }))), true;
    if (path === "/codex/backups/snapshots" && m === "POST") {
      const list = site.snapshots["set-booth"];
      const s = { ...list[0], id: `set-booth-s${list[0].seq + 1}`, seq: list[0].seq + 1, takenAt: new Date().toISOString(), reason: "manual", by: { client: "Oriel – Booth PC" } };
      list.unshift(s);
      return json(res, 201, { snapshot: s, created: true }), true;
    }
    if (path === "/codex/backups/restores" && m === "GET") return json(res, 200, site.restores), true;
    if (parts[2] === "restores" && parts[3]) {
      site.restores = site.restores.map((r) => (r.id === parts[3] && r.state === "queued" ? { ...r, state: "cancelled", updatedAt: new Date().toISOString() } : r));
      return ok(res);
    }
    if (path === "/codex/backups/oriel") {
      if (m === "GET") return site.oriel ? json(res, 200, site.oriel) : apiError(res, 404, "notFound", "No preferences backed up"), true;
      readBody(req, (b) => {
        const snapshot = { ...site.snapshots["set-oriel-booth"][0], takenAt: new Date().toISOString() };
        site.oriel = { schemaVersion: b.schemaVersion ?? 1, preferences: b.preferences ?? {}, snapshot };
        json(res, 201, { snapshot, created: true });
      });
      return true;
    }
    if (parts[1] === "backups" && parts[3] === "snapshots" && !parts[4] && m === "GET") return json(res, 200, site.snapshots[parts[2]] ?? []), true;
    if (parts[1] === "backups" && parts[5] === "preview" && m === "GET") return json(res, 200, preview(parts[2], parts[4], query.get?.("target") ?? null)), true;
    if (parts[1] === "backups" && parts[5] === "restore" && m === "POST") {
      readBody(req, (b) => {
        const pv = preview(parts[2], parts[4]);
        const applied = b.items ? pv.changes.filter((c) => b.items.includes(c.key)) : pv.changes;
        const result = { beforeRestore: site.snapshots["set-booth"][0], applied, summary: pv.summary, restart: applied.some((c) => c.restart) ? pv.restart : [] };
        if (parts[2] === "set-chapel") {
          const q = {
            id: `q${site.restores.length + 3}`,
            set: parts[2],
            snapshot: parts[4],
            target: CHAPEL_ID,
            targetName: "Chapel Box",
            items: b.items,
            state: "queued",
            queuedAt: new Date().toISOString(),
            updatedAt: new Date().toISOString(),
            expiresAt: later(1440),
            by: { client: "Oriel – Booth PC" },
          };
          site.restores = [q, ...site.restores];
          return json(res, 202, q);
        }
        json(res, 200, result);
      });
      return true;
    }

    // ---------------------------------------------------------------- export and import
    if (path === "/codex/export" && m === "POST") {
      readBody(req, (b) => {
        if (!b.passphrase || b.passphrase.length < 8) return apiError(res, 400, "badRequest", "The passphrase needs at least 8 characters");
        setTimeout(() => {
          res.writeHead(200, {
            "Content-Type": "application/octet-stream",
            "Content-Disposition": 'attachment; filename="vesper-codex-2026-11-23.vcodex"',
            "X-Codex-Media-Included": "false",
            "X-Codex-Export-Note": NOTE,
          });
          res.end(Buffer.from("VCODEX synthetic export for the stub\n"));
        }, site.exportDelay);
      });
      return true;
    }
    if (path === "/codex/export/settings") {
      if (m === "GET") return json(res, 200, exportStatus()), true;
      readBody(req, (b) => {
        site.exportSettings = { ...site.exportSettings, ...b };
        json(res, 200, exportStatus());
      });
      return true;
    }
    if (path === "/codex/export/passphrase") {
      if (m === "DELETE") return (site.passphraseSet = false), json(res, 200, exportStatus()), true;
      readBody(req, () => {
        site.passphraseSet = true;
        json(res, 200, exportStatus());
      });
      return true;
    }
    if (path === "/codex/export/scheduled" && m === "GET") return json(res, 200, site.scheduled), true;
    if (path === "/codex/export/imports" && m === "POST") {
      let n = 0;
      req.on("data", (d) => (n += d.length));
      req.on("end", () => {
        const id = `imp${Object.keys(site.imports).length + 1}`;
        site.imports[id] = { bytes: n };
        json(res, 201, { id, bytes: n, expiresAt: later(60) });
      });
      return true;
    }
    if (parts[2] === "imports" && parts[3]) {
      const id = parts[3];
      if (m === "DELETE") return delete site.imports[id], ok(res);
      readBody(req, (b) => {
        if (b.passphrase !== "correct horse" && b.passphrase?.length < 8) return apiError(res, 400, "badRequest", "Wrong passphrase, or the file is damaged");
        if (b.passphrase === "wrong passphrase") return apiError(res, 400, "badRequest", "Wrong passphrase, or the file is damaged");
        if (parts[4] === "preview") return json(res, 200, importPreview(id));
        const pv = importPreview(id);
        const added = pv.collections.filter((c) => c.comparison === "new" && !(b.skip ?? []).includes(c.collection.id)).map((c) => c.collection.id);
        json(res, 200, {
          added,
          replaced: b.replace ?? [],
          skipped: pv.collections.map((c) => c.collection.id).filter((x) => !added.includes(x) && !(b.replace ?? []).includes(x)),
          backupSets: b.backups === false ? 0 : 1,
          snapshots: b.backups === false ? 0 : 4,
          siteStaged: !!b.site,
          restartNeeded: !!b.site,
          mediaIncluded: false,
          note: NOTE,
        });
      });
      return true;
    }
    return false;
  };
}
