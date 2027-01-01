// Cantor's routes for Oriel's stub server (apps/oriel/test/stub/server.mjs, `addRoutes`): the
// server says it has Cantor, who this window is (`GET /site/session`) and Cantor's status
// (`GET /api/v1/cantor`: `CantorState`; `PUT` sets the block size); its service turned on and
// off (`/server/services`, with `cantorChanged`). `control` sets the role, the site's access,
// the setting and the desk's state between shots; `PATCH` applies the Console's commands to a
// synthetic desk (test/stub/cantorDesk.mjs); `GET /cantor/plugins` and `/cantor/plugin-params`
// answer synthetic plugins. Cantor Live 3: markers on recordings (`/cantor/markers`,
// `/cantor/recordings/{name}/markers…`). Synthetic data only.

import { ownServiceRoute } from "../../../oriel/test/stub/routes/services.mjs";
import { PLUGINS, applyCommands, busSources, deskState, newDesk, pluginParams, siteSources } from "./cantorDesk.mjs";

/** The routes' state, changed by the shots between pages. */
export function cantorControl() {
  return {
    /** `admin`, `operator` or `viewer`. */
    role: "admin",
    /** `open`, `operatorPcs` or `users`. */
    access: "open",
    enabled: true,
    running: true,
    /** Why the desk doesn't run (with `running: false`). */
    problem: undefined,
    snapshots: ["Sunday morning", "Band rehearsal", "Spoken word"],
    activeSnapshot: "Sunday morning",
    /** The desk changed since the active snapshot. */
    changed: false,
    /** The synthetic desk's settings and state version. */
    desk: newDesk(),
    /** The channel presets' names. */
    presets: ["Lead vocal", "Pastor headset", "Kick in"],
    /** The stage box preamps: channels 1–16 come from a stage box that takes preamp control. */
    preamps: Array.from({ length: 32 }, (_, i) => (i < 16 ? { usb: i + 1, input: i + 1, headamp: i, gain_db: 30, phantom: i >= 12 || i === 5 || i === 6, invert: false } : null)),
    version: 12,
    /** Config's (Vesper's) settings. */
    layers: [
      { name: "Worship leader", strips: [13, 10, 11, 12, 14, 15, 23, 24, 25] },
      { name: "Speech", strips: [16, 17, 18, 31, 32, "dca:4"] },
    ],
    wedges: [1, 2],
    recallScope: { channels: true, buses: true, outputs: true },
    defaultFadeS: 0.2,
    block: 64,
    /** The block the desk runs (after Apply & restart audio). */
    runningBlock: undefined,
    /** Phones (`/cantor/voice`). */
    voice: newVoice(),
    /** Cantor Live: the recordings (`/cantor/recordings`), the one being made (the desk's
     *  `record`) and the soundcheck (the desk's `soundcheck`). */
    recordings: newRecordings(),
    record: null,
    soundcheck: null,
    /** New recordings go into the media library. */
    library: true,
    /** Cantor Live 2: a new desk's starters offered; the buses ringing or holding notches. */
    offerStarters: false,
    feedback: [],
    /** Cantor Live 3: markers dropped by the show (Vesper's setting). */
    autoMarkers: true,
    /** The output limiter (Vesper's setting): off until a person turns it on. */
    outputLimiter: { on: false, ceilingDb: -1 },
    /** The control surfaces as set (`/cantor/surfaces`): off. */
    surfaces: { mackie: null, osc: null },
    /** The desk falling behind real time (`CantorBehind`; null: it never did). */
    behind: null,
    /** A recording that stopped by itself (`CantorRecordingStopped`; null: none). */
    recordingStopped: null,
    /** The desk's program ended by itself and was started again (`CantorRestarted`; null: no). */
    restarted: null,
    /** What is wrong on the desk now (`CantorProblem[]`). */
    problems: [],
    /** Who is on the OSC port while it listens (`CantorOscClient`s, `CantorOscRefused`s). */
    oscClients: [],
    oscRefused: [],
  };
}

function bodyOf(req, fn) {
  let body = "";
  req.on("data", (d) => (body += d));
  req.on("end", () => fn(body));
}

// ---- Markers (`/cantor/markers`, `/cantor/recordings/{name}/markers…`), synthetic ----

function markersRoute(c, ctx, req, res, path) {
  if (path === "/cantor/markers" && req.method === "POST") {
    bodyOf(req, (body) => {
      if (!c.record) return ctx.apiError(res, 409, "conflict", "the desk isn't recording");
      const b = JSON.parse(body || "{}");
      c.record.markers ??= [];
      const m = { id: c.record.markers.length + 1, at: Math.max(0, c.record.seconds - (b.agoMs ?? 0) / 1000), name: b.name || `Marker ${c.record.markers.length + 1}`, ...(b.color ? { color: b.color } : {}), by: "Operator" };
      c.record.markers.push(m);
      ctx.json(res, 200, m);
    });
    return true;
  }
  const m = path.match(/^\/cantor\/recordings\/([^/]+)\/markers(?:\/(\d+))?$/);
  if (!m) return false;
  const r = c.recordings.find((x) => x.name === decodeURIComponent(m[1]));
  if (!r) return ctx.apiError(res, 404, "notFound", "no such recording"), true;
  r.markers ??= [];
  const id = m[2] ? Number(m[2]) : null;
  bodyOf(req, (body) => {
    const b = JSON.parse(body || "{}");
    if (req.method === "POST" && id === null) {
      r.markers.push({ id: Math.max(0, ...r.markers.map((x) => x.id)) + 1, at: b.at ?? 0, name: b.name || `Marker ${r.markers.length + 1}`, ...(b.color ? { color: b.color } : {}), by: "Operator" });
    } else if (req.method === "PATCH" && id !== null) {
      const k = r.markers.find((x) => x.id === id);
      if (!k) return ctx.apiError(res, 404, "notFound", "no such marker");
      if (b.at !== undefined) k.at = b.at;
      if (b.name !== undefined) k.name = b.name || k.name;
      if (b.color !== undefined) b.color ? (k.color = b.color) : delete k.color;
    } else if (req.method === "DELETE" && id !== null) {
      r.markers = r.markers.filter((x) => x.id !== id);
    } else return ctx.apiError(res, 405, "badRequest", "not here");
    r.markers.sort((a, z) => a.at - z.at);
    ctx.json(res, 200, recordingsList(c));
  });
  return true;
}

// ---- Recordings (`/cantor/recordings`, `/cantor/peaks`), synthetic ----

const track = (channel, name) => ({ channel, name });
const BAND = [track(1, "Kick"), track(2, "Snare"), track(5, "Bass DI"), track(7, "Keys L"), track(8, "Keys R"), track(13, "Lead vocal"), track(14, "BV 1"), track(15, "BV 2")];

/** Three recordings: a rehearsal (renamed), a service, one in the desk's folder. */
export function newRecordings() {
  return [
    { name: "2026-12-13 09.58", title: "Sunday 13 December", place: "library", started: "2026-12-13 09.58", seconds: 4512.4, bytes: 6_930_000_000, tracks: BAND, growing: false, peaks: true, libraryId: "a1", markers: serviceMarkers() },
    { name: "Band rehearsal", title: "Band rehearsal", place: "library", started: "2026-12-10 19.31", seconds: 2710.8, bytes: 4_160_000_000, tracks: BAND.slice(0, 6), growing: false, peaks: true, libraryId: "a2", inCloud: true },
    { name: "Spoken word test", title: "Spoken word test", place: "folder", started: "2026-12-02 14.05", seconds: 312.0, bytes: 59_900_000, tracks: [track(16, "Pastor headset")], growing: false, peaks: true },
  ];
}

/** The markers of the stub's Sunday recording: by the show (sections and songs) and by hand. */
function serviceMarkers() {
  const v = (id, at, name, kind) => ({ id, at, name, kind, by: "Vesper" });
  return [
    v(1, 302.4, "Section: Worship", "section"),
    v(2, 302.9, "Song: Morning Hymn", "song"),
    v(3, 571.2, "Song: Rise Up", "song"),
    { id: 4, at: 688.0, name: "Feedback on the lectern", color: "#e5484d", by: "Operator" },
    v(5, 1801.5, "Section: Word", "section"),
    v(6, 1802.0, "Scripture: John 1:1-14", "scripture"),
    { id: 7, at: 1846.3, name: "Mic 13 crackles", color: "#f5a524", by: "Operator" },
    v(8, 3920.0, "Section: Response", "section"),
  ];
}

/** A synthetic waveform: verses and choruses, `points` pairs (seeded by the name). */
function peaksOf(name, points, seconds) {
  let seed = [...name].reduce((a, ch) => (a * 31 + ch.charCodeAt(0)) >>> 0, 7);
  const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 2 ** 32);
  const min = [], max = [];
  for (let i = 0; i < points; i++) {
    const t = i / points;
    const song = 0.45 + 0.35 * Math.abs(Math.sin(t * Math.PI * 7)) * (t > 0.05 && t < 0.95 ? 1 : 0.2);
    const v = Math.round(127 * Math.min(1, song * (0.6 + 0.4 * rnd())));
    max.push(v);
    min.push(-Math.round(v * (0.85 + 0.15 * rnd())));
  }
  const level = Math.max(256, Math.ceil((seconds * 48000) / points / 256) * 256);
  return { rate: 48000, level, frames: Math.round(seconds * 48000), growing: false, min, max };
}

/** `CantorRecordings`, the one being made first. */
function recordingsList(c) {
  const now = c.record
    ? [{ name: c.record.folder, title: c.record.folder, place: c.library ? "library" : "folder", started: "2026-12-16 10.30", seconds: c.record.seconds, bytes: c.record.bytes,
        tracks: c.record.channels.map((n) => track(n, c.desk.channels[n - 1].name || `Ch ${n}`)), growing: true, peaks: true, markers: c.record.markers ?? [], inCloud: false }]
    : [];
  // Every recording carries its markers and transcripts (none: `[]`), as the server sends them.
  return { recordings: [...now, ...c.recordings.map((r) => ({ markers: [], transcripts: [], inCloud: false, ...r }))], library: c.library };
}

function recordingsRoute(c, ctx, req, res, path, query) {
  if (path === "/cantor/recordings" && req.method === "GET") return ctx.json(res, 200, recordingsList(c)), true;
  if (path === "/cantor/peaks" && req.method === "GET") {
    const name = query.get("recording");
    const r = recordingsList(c).recordings.find((x) => x.name === name);
    if (!r) return ctx.apiError(res, 404, "notFound", `the desk has no recording named "${name}"`), true;
    const points = Math.min(4096, Number(query.get("points") ?? 1000));
    const p = peaksOf(name, r.growing ? Math.max(4, Math.round(points * 0.6)) : points, r.seconds);
    return ctx.json(res, 200, { ...p, growing: r.growing }), true;
  }
  const m = path.match(/^\/cantor\/recordings\/(.+)$/);
  if (!m) return false;
  const name = decodeURIComponent(m[1]);
  const r = c.recordings.find((x) => x.name === name);
  if (!r) return ctx.apiError(res, 404, "notFound", `the desk has no recording named "${name}"`), true;
  if (r.place !== "library") return ctx.apiError(res, 409, "conflict", "only recordings in the media library can be renamed or deleted"), true;
  if (req.method === "DELETE") {
    if (c.soundcheck?.name === name) return ctx.apiError(res, 409, "conflict", "this recording plays in the soundcheck: end the soundcheck first"), true;
    c.recordings = c.recordings.filter((x) => x !== r);
    return ctx.json(res, 200, recordingsList(c)), true;
  }
  if (req.method === "PATCH") {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      const t = String(JSON.parse(body || "{}").title ?? "").trim();
      r.title = t || r.name;
      ctx.json(res, 200, recordingsList(c));
    });
    return true;
  }
  return false;
}

// ---- Phones (`/cantor/voice…`), synthetic ----

const DAY = 86_400_000;
const T0 = Date.UTC(2026, 11, 13, 15, 0, 0);

const device = (id, name, more = {}) => ({
  id,
  name,
  user: `phone:${id}`,
  state: "active",
  createdMs: T0,
  pairedMs: T0 + 60_000,
  onExpiry: "archive",
  muted: false,
  mixes: [],
  talking: false,
  ...more,
});

/** The phones as the shots start: four paired (one talking, one muted), two archived (one had
 *  paired: brought back as it was; one never did: a new code). */
export function newVoice() {
  return {
    available: true,
    channel: "Talkback",
    latency: "low",
    setUp: true,
    source: "BOOTH-A (Voice Talkback)",
    deskChannel: 27,
    deskInput: 27,
    sends: { aux: [1], main: false, stream: false },
    devices: [
      device("p1", "Drums", { mixes: ["drums"], talking: true }),
      device("p2", "Keys", { mixes: ["keys", "drums"] }),
      device("p3", "Bass", { mixes: ["drums", "keys"], muted: true, expiresMs: T0 + 30 * DAY }),
      device("p4", "Guest vocal", { mixes: ["keys"], expiresMs: T0 + 2 * DAY, onExpiry: "delete" }),
      device("p5", "Sub guitar", { state: "archived", mixes: ["keys"] }),
      device("p6", "Spare phone", { state: "archived", pairedMs: undefined }),
    ],
  };
}

/** Who listens to each mix (the desk's `iem.mixes[].who`): the paired phones' choices. */
export const LISTENING = { p1: "drums", p2: "keys", p3: "drums" };

/** `CantorVoice`: each phone with the mix it listens to now. */
export function voiceState(c) {
  return { ...c.voice, devices: c.voice.devices.map((d) => (d.state === "active" && LISTENING[d.id] ? { ...d, listening: LISTENING[d.id] } : d)) };
}

/** A QR-looking picture for the shots (not a readable code). */
function fakeQr(text) {
  const n = 29;
  let seed = [...text].reduce((a, ch) => (a * 31 + ch.charCodeAt(0)) >>> 0, 7);
  const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) >>> 16) & 1;
  const finder = (x, y) => [[0, 0], [n - 7, 0], [0, n - 7]].some(([fx, fy]) => x >= fx && x < fx + 7 && y >= fy && y < fy + 7);
  const on = (x, y) => {
    for (const [fx, fy] of [[0, 0], [n - 7, 0], [0, n - 7]]) {
      if (x >= fx && x < fx + 7 && y >= fy && y < fy + 7) {
        const dx = x - fx, dy = y - fy;
        return dx === 0 || dx === 6 || dy === 0 || dy === 6 || (dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4);
      }
    }
    return !finder(x, y) && rnd() === 1;
  };
  let d = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (on(x, y)) d += `M${x + 4},${y + 4}h1v1h-1z`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n + 8} ${n + 8}" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="${d}" fill="#000"/></svg>`;
}

let nextDevice = 10;
function pairingOf(d) {
  const code = "7KQ4M-X9PRT";
  return { device: d, code, link: `vesper-cantor://pair?server=booth-a.local:51000&code=${code.replace("-", "")}`, qrSvg: fakeQr(code), expiresMs: Date.now() + DAY };
}

const readBody = (req) =>
  new Promise((resolve) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => resolve(body ? JSON.parse(body) : {}));
  });

function voiceRoute(c, ctx, req, res, path) {
  const v = c.voice;
  const send = () => ctx.json(res, 200, voiceState(c));
  if (path === "/cantor/voice" && req.method === "GET") return send(), true;
  if (path === "/cantor/voice/setup" && req.method === "PUT") {
    void readBody(req).then((b) => {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "the talkback channel's setup is for the site's admins");
      if (b.channel) v.channel = b.channel;
      if (b.latency) v.latency = b.latency;
      if (b.deskChannel !== undefined) v.deskChannel = b.deskChannel ?? undefined;
      v.setUp = true;
      send();
    });
    return true;
  }
  if (path === "/cantor/voice/sends" && req.method === "PUT") {
    void readBody(req).then((b) => {
      if (((b.main && !v.sends.main) || (b.stream && !v.sends.stream)) && !b.confirm)
        return ctx.apiError(res, 409, "conflict", "the main mix or the stream: confirm first");
      v.sends = { aux: b.aux ?? [], main: !!b.main, stream: !!b.stream };
      send();
    });
    return true;
  }
  if (path === "/cantor/voice/devices" && req.method === "POST") {
    const d = device(`p${nextDevice++}`, `Phone ${v.devices.length + 1}`, { state: "pending", pairedMs: undefined, codeExpiresMs: Date.now() + DAY });
    v.devices.push(d);
    ctx.json(res, 200, pairingOf(d));
    return true;
  }
  if (path === "/cantor/voice/devices" && req.method === "DELETE") {
    v.devices = [];
    return send(), true;
  }
  const m = /^\/cantor\/voice\/devices\/([^/]+)(?:\/(archive|reactivate|code))?$/.exec(path);
  if (!m) return false;
  const d = v.devices.find((x) => x.id === decodeURIComponent(m[1]));
  if (!d) return ctx.apiError(res, 404, "notFound", "no such phone"), true;
  if (m[2] === "archive" && req.method === "POST") {
    d.state = "archived";
    return send(), true;
  }
  if (m[2] === "reactivate" && req.method === "POST") {
    if (d.state !== "archived" || !d.pairedMs) return ctx.apiError(res, 409, "conflict", "never paired: give it a new pairing code"), true;
    if (d.expiresMs && d.expiresMs < Date.now()) d.expiresMs = undefined;
    d.state = "active";
    return send(), true;
  }
  if (m[2] === "code" && req.method === "POST") {
    if (d.state === "active") return ctx.apiError(res, 409, "conflict", "paired: archive it first"), true;
    Object.assign(d, { state: "pending", pairedMs: undefined, codeExpiresMs: Date.now() + DAY, expiresMs: undefined });
    ctx.json(res, 200, pairingOf(d));
    return true;
  }
  if (!m[2] && req.method === "DELETE") {
    v.devices = v.devices.filter((x) => x !== d);
    return send(), true;
  }
  if (!m[2] && req.method === "PATCH") {
    void readBody(req).then((b) => {
      for (const k of ["name", "muted", "mixes", "onExpiry"]) if (b[k] !== undefined) d[k] = b[k];
      if (b.expiresMs !== undefined) d.expiresMs = b.expiresMs ?? undefined;
      send();
    });
    return true;
  }
  return false;
}

/** `CantorState` as the server sends it: Vesper's status and the desk's state (null while it doesn't run). */
export function cantorState(c) {
  const running = c.enabled && c.running;
  return {
    status: {
      enabled: c.enabled,
      running,
      ...(c.enabled && !c.running && c.problem ? { problem: c.problem } : {}),
      version: running ? c.version : 0,
      snapshotFades: Object.fromEntries(c.snapshots.map((n) => [n, 0.2])),
      vesperInput: 63,
      wedges: c.wedges ?? [],
      talkbackInput: 62,
      talker: false,
      layers: c.layers ?? [],
      block: c.block ?? 64,
      recallScope: c.recallScope ?? { channels: true, buses: true, outputs: true },
      defaultFadeS: c.defaultFadeS ?? 0.2,
      configVersion: c.configVersion ?? 0,
      offerStarters: !!c.offerStarters,
      feedback: c.feedback ?? [],
      autoMarkers: c.autoMarkers !== false,
      outputLimiter: c.outputLimiter ?? { on: false, ceilingDb: -1 },
      ...(running && c.surfaces?.osc
        ? { osc: { clients: (c.oscClients ?? []).length, subscribers: (c.oscClients ?? []).filter((x) => x.subscriber).length, refused: (c.oscRefused ?? []).length, refusedKey: refusedKey(c.oscRefused ?? []) } }
        : {}),
      ...(running && c.behind ? { behind: c.behind } : {}),
      ...(c.recordingStopped ? { recordingStopped: c.recordingStopped } : {}),
      ...(c.restarted ? { restarted: c.restarted } : {}),
      problems: running ? c.problems : [],
    },
    desk: running ? deskState(c) : null,
    busSources: busSources(),
  };
}

/** The status's `osc.refusedKey`: changes with the refused addresses (any order); 0: none. */
const refusedKey = (refused) =>
  refused.length ? [...refused.map((r) => r.address)].sort().join(",").split("").reduce((h, ch) => (Math.imul(h ^ ch.charCodeAt(0), 0x01000193) >>> 0), 0x811c9dc5) : 0;

/** `addRoutes` entry: `(ctx) => handler`. */
export const cantorRoutes = (c) => (ctx) => (req, res, { path, query }) => {
  if (path.startsWith("/cantor/voice") && voiceRoute(c, ctx, req, res, path)) return true;
  if ((path === "/cantor/markers" || /^\/cantor\/recordings\/[^/]+\/markers/.test(path)) && markersRoute(c, ctx, req, res, path)) return true;
  if (path === "/cantor/surfaces") {
    if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "for the site's admins"), true;
    const view = () => {
      const m = c.surfaces.mackie, o = c.surfaces.osc;
      return {
        rev: c.surfacesRev ?? 0,
        mackie: { ...(m ? { port: m } : {}), connected: m === "X-Touch", ...(m && m !== "X-Touch" ? { problem: `no MIDI port named like "${m}"` } : {}) },
        osc: {
          on: !!o, port: o?.port ?? 9000, allow: o?.allow ?? [], ...(o ? { listening: o.port } : {}),
          clients: o ? c.oscClients ?? [] : [], refused: o ? (c.oscRefused ?? []).filter((r) => !o.allow.includes(r.address)) : [],
        },
        midiInputs: ["X-Touch", "Midi Through Port-0"], midiOutputs: ["X-Touch", "Midi Through Port-0"], running: c.enabled && c.running,
      };
    };
    if (req.method === "PUT") {
      bodyOf(req, (body) => {
        const b = JSON.parse(body || "{}");
        if (b.osc && !(b.osc.allow ?? []).length) {
          ctx.apiError(res, 400, "badRequest", "osc.allow: OSC has no password: list at least one tablet's or computer's address it takes");
          return;
        }
        if (b.rev !== undefined && b.rev !== (c.surfacesRev ?? 0)) {
          ctx.apiError(res, 409, "conflict", "The control surfaces were changed elsewhere since they were read: read them again");
          return;
        }
        c.surfaces = { mackie: b.mackie ?? null, osc: b.osc ?? null };
        c.surfacesRev = (c.surfacesRev ?? 0) + 1;
        ctx.json(res, 200, view());
      });
      return true;
    }
    return ctx.json(res, 200, view()), true;
  }
  if ((path.startsWith("/cantor/recordings") || path === "/cantor/peaks") && recordingsRoute(c, ctx, req, res, path, query)) return true;
  if (path === "/server" && req.method === "GET") {
    const server = ctx.fx.get("server");
    ctx.json(res, 200, { ...server, name: "Booth A", capabilities: [...new Set([...server.capabilities, "cantor"])] });
    return true;
  }
  if (path === "/site/session" && req.method === "GET") {
    ctx.json(res, 200, { access: c.access, role: c.role, signedIn: false, unlocked: false });
    return true;
  }
  if (path === "/cantor/plugins" && req.method === "GET") {
    ctx.json(res, 200, PLUGINS);
    return true;
  }
  if (path === "/cantor/plugin-params" && req.method === "GET") {
    const ch = Number(query.get("channel")), fx = Number(query.get("fx")), index = Number(query.get("index"));
    const strip = ch ? c.desk.channels[ch - 1] : fx ? c.desk.fx[fx - 1] : null;
    const p = strip?.inserts?.[index];
    if (!p) return ctx.apiError(res, 400, "badRequest", "no plugin there"), true;
    ctx.json(res, 200, pluginParams(p.key));
    return true;
  }
  if (path === "/cantor/sources" && req.method === "GET") {
    ctx.json(res, 200, siteSources(c));
    return true;
  }
  if (path === "/cantor" && req.method === "PATCH") {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      try {
        applyCommands(c, JSON.parse(body || "{}").commands ?? []);
      } catch (e) {
        return ctx.apiError(res, e.status ?? 400, e.status === 403 ? "forbidden" : "badRequest", e.message);
      }
      const state = cantorState(c);
      ctx.push({ type: "cantorChanged", cantor: state.status });
      ctx.json(res, 200, state);
    });
    return true;
  }
  const service = () => ({ admin: c.role === "admin", enabled: c.enabled });
  const switched = (on) => ((c.enabled = on), ctx.push({ type: "cantorChanged", cantor: cantorState(c).status }));
  if (ownServiceRoute(ctx, req, res, path, "cantor", service, switched)) return true;
  if (path === "/cantor") {
    if (req.method === "PUT") {
      let body = "";
      req.on("data", (d) => (body += d));
      req.on("end", () => {
        if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "Cantor's setting is for the site's admins");
        const b = JSON.parse(body || "{}");
        c.enabled = !!b.enabled;
        if (b.block !== undefined) {
          if (![32, 64, 128, 256].includes(b.block)) return ctx.apiError(res, 400, "badRequest", "the block size is one of [32, 64, 128, 256] samples");
          c.block = c.runningBlock = b.block;
        }
        const state = cantorState(c);
        ctx.push({ type: "cantorChanged", cantor: state.status });
        ctx.json(res, 200, state);
      });
      return true;
    }
    ctx.json(res, 200, cantorState(c));
    return true;
  }
  return false;
};
