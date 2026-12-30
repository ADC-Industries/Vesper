// Transept's routes for Oriel's stub server (apps/oriel/test/stub/server.mjs, `addRoutes`): the
// server says it has Transept (and its video socket), who this window is (`GET /site/session`),
// Transept's status (`GET /api/v1/transept`; `PUT` turns it on or off) and the switcher's and
// cameras' operator routes (preview, program, cut, take, T-bar, fade to black, transition,
// moves and presets), the program format (`PUT /api/v1/transept/format`, refused with `409` while
// `formatLocked` is set), the cameras' setup (add, change, remove, with the server's field errors),
// the network sources (`GET /api/v1/sources`), the library (inputs of every kind, titles' live
// text, fonts, scenes made here with their layers, duplicate, order, layers shown and hidden,
// global layers, the multiview's layout and its choice, `PUT /api/v1/transept/multiview`; scene
// thumbnails, `GET …/scenes/{id}/thumbnail`, drawn here as SVG) and the streams and recording (destinations with
// write-only keys, going live, recording, the settings, the recordings list; the
// `transeptStreamsChanged` event), answered from `control`. The video socket itself is mocked by the shots
// (`scripts/shots.mjs`, Playwright's `routeWebSocket`). Synthetic data only.

import { soundControl, soundRoute, streamMixOf } from "./sound.mjs";

const presets = (names = {}) => Array.from({ length: 16 }, (_, i) => ({ number: i + 1, name: names[i + 1] ?? "" }));

/** The routes' state, changed by the shots between pages. */
export function transeptControl() {
  return {
    /** `admin`, `operator` or `viewer`. */
    role: "admin",
    /** `open`, `operatorPcs` or `users`. */
    access: "open",
    starting: false,
    enabled: true,
    /** The server offers the video socket (`transeptVideo`). */
    video: true,
    /** The program format set, the one the engine runs at (null: as set) and the compositor. */
    format: { resolution: "1920x1080", fps: "30" },
    runningFormat: null,
    compositor: "gpu",
    /** `PUT /transept/format` answers `409` with this message (null: it takes the format). */
    formatLocked: null,
    /** The multiview's layout chosen (`all`, `scenes`, `cameras`, `buses`). */
    multiviewLayout: "all",
    /** The vertical version: the setting, its buses and transition; made while on and the program is landscape. */
    vertical: { enabled: false, mode: "follow", program: "scene-1", preview: "scene-2", transition: { kind: "mix", durationMs: 1000 } },
    /** Scenes' vertical framings placed by hand, by scene ID. */
    vframes: {},
    /** The rundowns and where the show is in the active one (test/stub/rundowns.mjs). */
    rundowns: [],
    /** Captions (test/stub/captions.mjs; null: not set up). */
    captions: null,
    rundown: {},
    /** The video socket's `streamError` for every stream (null: pictures). */
    videoError: null,
    cameras: [
      {
        id: "cam-1",
        name: "Wide",
        model: "generic",
        source: "BOOTH-PC (Wide)",
        keepConnected: true,
        control: { kind: "network" },
        presets: presets({ 1: "Stage", 2: "Room", 3: "Choir" }),
        status: { state: "online", lastPreset: 1 },
      },
      {
        id: "cam-2",
        name: "Pulpit",
        model: "ptzOptics",
        source: "PTZ-2 (Pulpit)",
        keepConnected: false,
        control: { kind: "visca", transport: "tcp", address: "192.0.2.12", port: 5678 },
        presets: presets({ 1: "Lectern", 2: "Close", 3: "Two shot", 5: "Piano" }),
        status: { state: "online", reply: "done" },
      },
      {
        id: "cam-3",
        name: "Band",
        model: "generic",
        source: "PTZ-3 (Band)",
        keepConnected: false,
        control: { kind: "visca", transport: "ip", address: "192.0.2.13" },
        presets: presets({ 1: "Full band", 2: "Keys" }),
        status: { state: "unreachable", lastError: "The camera didn't answer within 1000 ms" },
      },
    ],
    /** `GET /api/v1/sources`: the network sources a camera's picture can come from. */
    sources: [
      { name: "BOOTH-PC (Wide)", address: "192.0.2.21:5961", idn: true, listed: true, status: "live", width: 1920, height: 1080, frameRate: 30 },
      { name: "PTZ-2 (Pulpit)", address: "192.0.2.12:5961", idn: false, listed: true, status: "live", width: 1920, height: 1080, frameRate: 30 },
      { name: "PTZ-3 (Band)", address: "192.0.2.13:5961", idn: false, listed: true, status: "lost", message: "no answer" },
      { name: "PTZ-4 (Balcony)", address: "192.0.2.14:5961", idn: false, listed: true, status: "idle" },
      { name: "LOBBY (Camera)", address: "192.0.2.30:5961", idn: true, listed: true, status: "idle" },
      { name: "omt:STUDIO (Program)", omt: true, idn: false, listed: true, status: "idle" },
    ],
    /** Streams and recording (`transeptStreams`): the settings as `GET /transept/streams` gives them, but with the keys. */
    destinations: [
      { id: "dest-yt", name: "YouTube", service: "youTube", url: "rtmps://a.rtmps.youtube.com:443/live2", backupUrl: "rtmps://b.rtmps.youtube.com:443/live2?backup=1", key: "abcd-efgh-ijkl-k3x9", quality: "high", adaptive: true, selected: true },
      { id: "dest-web", name: "Website", service: "custom", url: "rtmps://live.example.org:443/app", key: "web-stream-0001", quality: "standard", adaptive: true, selected: true },
      { id: "dest-fb", name: "Facebook", service: "facebook", url: "rtmps://live-api-s.facebook.com:443/rtmp", quality: "standard", adaptive: true, selected: false },
    ],
    recordingSettings: { container: "mp4", quality: "high", name: "Transept", splitMinutes: 0, splitMb: 0, iso: false, autoRecord: true, minFreeGb: 5 },
    recordingsFolder: "/srv/vesper/data/recordings/transept",
    encoder: { codec: "h264", label: "VA-API" },
    /** The live destinations' status (`TranseptStreamStatus`), the recording (`TranseptRecordingStatus` or null), the alerts. */
    live: [],
    recording: null,
    alerts: [],
    freeBytes: 412e9,
    recordings: [
      { name: "Transept 2026-11-29 10-28-04.mp4", bytes: 8.6e9, modifiedMs: Date.UTC(2026, 10, 29, 16, 2), durationS: 5640, recording: false },
      { name: "Transept 2026-11-22 10-29-51.mp4", bytes: 8.1e9, modifiedMs: Date.UTC(2026, 10, 22, 15, 58), durationS: 5310, recording: false },
      { name: "Transept 2026-11-15 18-00-12.mp4", bytes: 2.4e9, modifiedMs: Date.UTC(2026, 10, 15, 23, 30), durationS: 1580, recording: false },
    ],
    /** The inputs besides the cameras, one of each kind. */
    inputs: [
      { id: "in-lobby", name: "Lobby", source: { kind: "network", source: "LOBBY (Camera)" } },
      { id: "in-logo", name: "Logo", source: { kind: "still", media: "39b7d1a4-11f4-45b5-9d59-e92a937e4d0d" } },
      { id: "in-black", name: "Navy", source: { kind: "colour", colour: "#16285a" } },
      { id: "in-lyrics", name: "Lyrics screen", source: { kind: "screen", screen: "3b86def4-cbe1-439e-87d7-c837c454913c" } },
      { id: "in-speaker", name: "Speaker title", source: { kind: "title", title: { style: "lowerThird", text: "A. Speaker", subtext: "Guest speaker", font: "" } } },
      { id: "in-close", name: "Pulpit close", source: { kind: "preset", camera: "cam-2", preset: 2 } },
      { id: "in-wipe", name: "Wipe pattern", source: { kind: "still", media: "491c6c0c-8467-4c95-96de-8d9c6a6e321f" }, problem: "the image couldn't be read: not a picture" },
    ],
    /** Scenes made here (after the cameras' own). */
    scenes: [
      {
        id: "scene-sermon",
        name: "Sermon",
        layers: [
          { id: 1, name: "", source: { kind: "camera", camera: "cam-2" }, rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
          { id: 2, name: "Speaker", source: { kind: "input", input: "in-speaker" }, rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
        ],
      },
      {
        id: "scene-pip",
        name: "Slides + speaker",
        layers: [
          { id: 1, name: "Slides", source: { kind: "input", input: "in-lyrics" }, rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
          { id: 2, name: "Speaker box", source: { kind: "camera", camera: "cam-2" }, rect: [0.64, 0.06, 0.3, 0.3], crop: [0.1, 0, 0.9, 1], opacity: 1, visible: true, fade: 0.5 },
          { id: 3, name: "Band inset", source: { kind: "camera", camera: "cam-3" }, rect: [0.64, 0.4, 0.3, 0.3], crop: [0, 0, 1, 1], opacity: 0.85, visible: false, fade: 1 },
        ],
      },
      {
        id: "scene-brb",
        name: "Be right back",
        layers: [
          { id: 1, name: "Background", source: { kind: "colour", colour: "#22252b" }, rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
          { id: 2, name: "", source: { kind: "input", input: "in-logo" }, rect: [0.3, 0.25, 0.4, 0.5], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
        ],
      },
      {
        // From the collection, made on another box: one layer names an input this box lacks.
        id: "scene-campus",
        name: "Campus welcome",
        layers: [
          { id: 1, name: "", source: { kind: "camera", camera: "cam-1" }, rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
          { id: 2, name: "Campus logo", source: { kind: "input", input: "in-campus-logo" }, rect: [0.05, 0.05, 0.2, 0.2], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5 },
        ],
        problem: 'input missing: "Campus logo" (input in-campus-logo)',
      },
    ],
    globalLayers: [
      { id: 1, name: "Logo bug", source: { kind: "input", input: "in-logo" }, rect: [0.86, 0.05, 0.1, 0.1], crop: [0, 0, 1, 1], opacity: 0.9, visible: true, fade: 0.5 },
      { id: 2, name: "Captions band", source: { kind: "colour", colour: "#000000" }, rect: [0.1, 0.8, 0.8, 0.12], crop: [0, 0, 1, 1], opacity: 0.6, visible: false, fade: 0.5 },
    ],
    fonts: ["DejaVu Sans", "DejaVu Serif", "Liberation Sans", "Noto Sans"],
    /** The next request to fail with a field error: `{path, method, status, field, message}` (once). */
    failNext: null,
    ...soundControl(),
    switcher: {
      program: "scene-2",
      preview: "scene-1",
      transition: { kind: "mix", durationMs: 1000 },
      inTransition: false,
      position: 0,
      ftb: false,
      ftbLevel: 0,
    },
  };
}

const full = (l) => ({ id: 1, name: "", rect: [0, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: true, fade: 0.5, ...l });
const cameraScenes = (c) => c.cameras.map((cam, i) => ({ id: `scene-${i + 1}`, name: cam.name, camera: cam.id, layers: [full({ source: { kind: "camera", camera: cam.id } })] }));
/** Every scene in order: `c.order` when set (scene-order), else the cameras' then the ones made here. */
const scenesOf = (c) => {
  const framed = (s) => (c.vframes?.[s.id]?.length ? { ...s, vertical: c.vframes[s.id] } : s);
  const all = [...cameraScenes(c), ...c.scenes].map(framed);
  if (!c.order) return all;
  return [...c.order.map((id) => all.find((s) => s.id === id)).filter(Boolean), ...all.filter((s) => !c.order.includes(s.id))];
};

/** The multiview as the engine lays it out: preview and program across the top, then a tile per camera and scene. */
export function multiviewOf(c) {
  const layout = c.multiviewLayout ?? "all";
  if (layout === "buses") {
    return [
      { kind: "preview", rect: [0, 0.25, 0.5, 0.5], label: true },
      { kind: "program", rect: [0.5, 0.25, 0.5, 0.5], label: true },
    ];
  }
  const tiles = [
    { kind: "preview", rect: [0, 0, 0.5, 0.5], label: true },
    { kind: "program", rect: [0.5, 0, 0.5, 0.5], label: true },
  ];
  const below =
    layout === "scenes"
      ? scenesOf(c).map((s) => ({ kind: "scene", id: s.id }))
      : layout === "cameras"
        ? c.cameras.map((x) => ({ kind: "camera", id: x.id }))
        : [...c.cameras.map((x) => ({ kind: "camera", id: x.id })), ...c.scenes.map((s) => ({ kind: "scene", id: s.id })), ...c.inputs.filter((i) => i.source.kind !== "title").slice(0, 3).map((i) => ({ kind: "input", id: i.id }))];
  below.slice(0, 8).forEach((t, i) => tiles.push({ ...t, rect: [(i % 4) * 0.25, 0.5 + Math.floor(i / 4) * 0.25, 0.25, 0.25], label: true }));
  return tiles;
}

/** A scene's synthetic thumbnail (the engine's drawing stands in): its layers as coloured boxes over a dark ground. */
function sceneSvg(scene, c) {
  const hues = { camera: 260, input: 205, scene: 150 };
  const boxes = [...scene.layers, ...(scene.camera ? [] : c.globalLayers ?? [])]
    .filter((l) => l.visible !== false)
    .map((l, i) => {
      const [x, y, w, h] = l.rect ?? [0, 0, 1, 1];
      const fill = l.source.kind === "colour" ? l.source.colour : `hsl(${hues[l.source.kind] ?? 0} 35% ${30 + i * 8}%)`;
      return `<rect x="${x * 320}" y="${y * 180}" width="${w * 320}" height="${h * 180}" fill="${fill}" opacity="${l.opacity ?? 1}"/>`;
    })
    .join("");
  return `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#1d2433"/><stop offset="1" stop-color="#0b0d12"/></linearGradient></defs><rect width="320" height="180" fill="url(#g)"/>${boxes}<circle cx="290" cy="24" r="6" fill="#e5484d"/></svg>`;
}

/** Tally as the engine says it: what a scene shows through its shown layers (nested scenes and,
 *  for scenes made here, the global layers too), on program and preview. */
export function tallyOf(c, sw = c.switcher) {
  const scenes = scenesOf(c);
  const shown = (id, out, depth = 0) => {
    const sc = scenes.find((s) => s.id === id);
    if (!sc || depth > 4 || out.has(id)) return out;
    out.add(id);
    const layers = [...sc.layers, ...(sc.camera ? [] : c.globalLayers ?? [])].filter((l) => l.visible !== false);
    for (const l of layers) {
      const src = l.source;
      if (src.kind === "camera") out.add(src.camera);
      else if (src.kind === "input") out.add(src.input);
      else if (src.kind === "scene") shown(src.scene, out, depth + 1);
    }
    return out;
  };
  const list = (id) => (id ? [...shown(id, new Set())].sort() : []);
  return { program: list(sw?.program), preview: list(sw?.preview) };
}

/** The status as the server sends it. */
export function transeptStatus(c) {
  return {
    enabled: c.enabled,
    // (`starting`: on, its scenes not on the engine yet.)
    running: c.enabled && !c.starting,
    ...(c.enabled && !c.starting ? { programName: "Transept", runningFormat: c.runningFormat ?? c.format, switcher: { ...c.switcher, tally: tallyOf(c) }, compositor: c.compositor } : {}),
    programPublished: c.enabled,
    cameras: c.enabled ? c.cameras : [],
    scenes: scenesOf(c),
    rundowns: c.rundowns ?? [],
    rundown: c.rundown ?? {},
    captions: c.captions ?? { settings: { mode: "off", source: "vesper", lines: 2, clearAfterS: 6 }, on: false, lines: [] },
    inputs: c.inputs,
    globalLayers: c.globalLayers,
    multiview: c.enabled ? multiviewOf(c) : [],
    multiviewLayout: c.multiviewLayout ?? "all",
    format: c.format,
    vertical: verticalOf(c),
    streamMix: streamMixOf(c),
  };
}

const landscape = (f) => f.resolution !== "1080x1920" && f.resolution !== "1080x1080";

/** The vertical version as the server sends it. */
export function verticalOf(c) {
  const v = c.vertical ?? { enabled: false, transition: { kind: "mix", durationMs: 1000 } };
  const running = !!(c.enabled && v.enabled && landscape(c.runningFormat ?? c.format));
  const follow = (v.mode ?? "follow") === "follow";
  const sw = c.switcher;
  return {
    enabled: !!v.enabled,
    mode: v.mode ?? "follow",
    running,
    ...(c.enabled && v.enabled && !running ? { problem: "the program is vertical or square: it has no vertical version" } : {}),
    width: 1080,
    height: 1920,
    transition: v.transition,
    ...(running
      ? follow
        ? { switcher: { ...sw, tally: { program: [], preview: [] } } }
        : { switcher: { program: v.program, preview: v.preview, transition: v.transition, inTransition: false, position: 0, ftb: false, ftbLevel: 0, tally: { program: [], preview: [] } } }
      : {}),
  };
}

/** The vertical version's routes (`/transept/vertical…`, `/transept/scenes/{id}/vertical`). */
function verticalRoute(c, ctx, req, res, path, changed) {
  const framing = path.match(/^\/transept\/scenes\/([^/]+)\/vertical$/);
  if (framing && req.method === "PUT") {
    void body(req).then((b) => {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "framing scenes is for the site's admins");
      const id = decodeURIComponent(framing[1]);
      const s = scenesOf(c).find((x) => x.id === id);
      if (!s) return ctx.apiError(res, 404, "notFound", "no such scene");
      c.vframes = { ...c.vframes, [id]: b.layers ?? [] };
      changed();
      ctx.json(res, 200, scenesOf(c).find((x) => x.id === id));
    });
    return true;
  }
  if (!path.startsWith("/transept/vertical")) return false;
  if (req.method === "GET") {
    ctx.json(res, 200, verticalOf(c));
    return true;
  }
  void body(req).then((b) => {
    const v = c.vertical;
    if (path === "/transept/vertical") {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "the vertical version is for the site's admins");
      if (c.formatLocked) return ctx.apiError(res, 409, "conflict", c.formatLocked);
      v.enabled = !!b.enabled;
      if (b.mode) v.mode = b.mode;
      changed();
      return ctx.json(res, 200, verticalOf(c));
    }
    if (c.role === "viewer") return ctx.apiError(res, 403, "forbidden", "Switching is for operators and admins");
    if (!verticalOf(c).running && path !== "/transept/vertical/transition") return ctx.apiError(res, 409, "conflict", "the vertical version isn't made");
    if ((v.mode ?? "follow") === "follow" && path !== "/transept/vertical/transition") return ctx.apiError(res, 409, "conflict", "the vertical version follows program: it is switched with program");
    if (path === "/transept/vertical/preview") v.preview = b.scene;
    else if (path === "/transept/vertical/program") v.program = b.scene;
    else if (path === "/transept/vertical/cut" || path === "/transept/vertical/take") [v.program, v.preview] = [v.preview, v.program];
    else if (path === "/transept/vertical/transition") {
      v.transition = { kind: b.kind, durationMs: b.durationMs };
      changed();
      return ctx.json(res, 200, v.transition);
    } else return ctx.apiError(res, 404, "notFound", "no such route");
    changed();
    ctx.json(res, 200, verticalOf(c));
  });
  return true;
}

const STREAM_MBPS = { low: 3, standard: 4.5, high: 6, best: 9 };
const RECORDING_MBPS = { low: 8, standard: 12, high: 20, best: 40 };

/** A destination as `GET` gives it: never its key. */
function publicDest(d) {
  const { key, ...rest } = d;
  return { ...rest, keySet: !!key, ...(key && key.length > 8 ? { keyHint: key.slice(-4) } : {}) };
}

export function streamsSettings(c) {
  return { destinations: c.destinations.map(publicDest), recording: c.recordingSettings, recordingsFolder: c.recordingSettings.folder ?? c.recordingsFolder, ...(c.encoder ? { encoder: c.encoder } : {}) };
}

/** The recordings disk as the server works it out: the time left at the recording's own rate
 *  once it has run 30 s (not paused), else at the settings'; low under ten minutes. */
function diskOf(c, perHour) {
  const r = c.recordingSettings;
  const neededBytes = Math.max(r.minFreeGb * 1e9, perHour / 4);
  const disk = { folder: r.folder ?? c.recordingsFolder, bytesPerHour: perHour, neededBytes, atCurrentRate: false, low: false };
  if (c.freeBytes === null) return disk;
  const rec = c.recording;
  const written = rec ? rec.bytes + rec.isos.reduce((n, i) => n + i.bytes, 0) + (rec.vertical?.bytes ?? 0) : 0;
  const current = !!rec && !rec.paused && rec.durationS >= 30 && written > 0;
  const perSecond = current ? written / rec.durationS : perHour / 3600;
  const secondsLeft = Math.floor(Math.max(0, c.freeBytes - (r.minFreeGb * 1e9) / 2) / perSecond);
  return { ...disk, freeBytes: c.freeBytes, secondsLeft, atCurrentRate: current, low: c.freeBytes < neededBytes || secondsLeft < 600 };
}

/** What is recorded on its own: the cameras not left out, the inputs chosen. */
function isosOf(c) {
  const r = c.recordingSettings;
  if (!r.iso) return [];
  const cameras = c.cameras.filter((cam) => !(r.isoWithout ?? []).includes(cam.id));
  const inputs = c.inputs.filter((i) => (r.isoInputs ?? []).includes(i.id));
  return [...cameras.map((x) => ({ camera: x.id, name: x.name })), ...inputs.map((x) => ({ camera: "", input: x.id, name: x.name }))];
}

export function streamsStatus(c) {
  const r = c.recordingSettings;
  const perHour = (RECORDING_MBPS[r.quality] * 1e6 * 3600) / 8 * (1 + isosOf(c).length);
  return {
    streams: c.live,
    ...(c.recording ? { recording: c.recording } : {}),
    disk: diskOf(c, perHour),
    alerts: c.alerts,
    busy: c.live.length > 0 || !!c.recording,
  };
}

/** A destination going live in the stub: connecting at first. */
export function liveStream(d, over = {}) {
  const kbps = STREAM_MBPS[d.quality] * 1000;
  return { destination: d.id, name: d.name, startedMs: Date.now(), durationS: 0, encoder: "VA-API", state: "connecting", health: "ok", sentKbps: 0, videoKbps: kbps, targetKbps: kbps, dropped: 0, skippedPictures: 0, reconnects: 0, bytes: 0, ...over };
}

export function recordingNow(c, over = {}) {
  const r = c.recordingSettings;
  const stamp = "2026-12-06 10-30-00";
  return {
    folder: r.folder ?? c.recordingsFolder,
    file: `${r.name} ${stamp}.${r.container}`,
    state: "live",
    health: "ok",
    paused: false,
    startedMs: Date.now(),
    durationS: 0,
    bytes: 0,
    videoKbps: RECORDING_MBPS[r.quality] * 1000,
    skippedPictures: 0,
    encoder: "VA-API",
    isos: isosOf(c).map((i) => ({ ...i, file: `${r.name} ${stamp} - ${i.name}.${r.container}`, state: "live", bytes: 0, skippedPictures: 0 })),
    isoPictures: "all",
    ...over,
  };
}

function body(req) {
  return new Promise((resolve) => {
    let b = "";
    req.on("data", (d) => (b += d));
    req.on("end", () => {
      try {
        resolve(b ? JSON.parse(b) : {});
      } catch {
        resolve({});
      }
    });
  });
}

const DEFAULT_PORT = { ip: 52381, tcp: 5678, udp: 1259 };
const invalid = (field, message) => ({ status: 400, code: "badRequest", field, message });

/** The server's checks of a `PutTranseptCamera` (crates/vesper-server/src/transept.rs), as far as the shots need them: the camera kept, or the error. */
function checkCamera(c, id, b) {
  const name = String(b.name ?? "").trim();
  if (!name || [...name].length > 64) return { error: invalid("name", "a camera's name is 1–64 characters") };
  if (c.cameras.some((x) => x.id !== id && x.name.toLowerCase() === name.toLowerCase()))
    return { error: { status: 409, code: "conflict", field: "name", message: `there is a camera named "${name}" already` } };
  const source = String(b.source ?? "").trim() || undefined;
  const model = b.model ?? "generic";
  let control = b.control ?? { kind: "none" };
  if (control.kind === "network" && !source) return { error: invalid("control", "network control moves the camera over its own network source: set the source") };
  if (control.kind === "visca") {
    const address = String(control.address ?? "").trim();
    const ip = /^\d{1,3}(\.\d{1,3}){3}$/.test(address) || address.includes(":");
    const host = address.split(".").every((l) => l && l.length <= 63 && !l.startsWith("-") && !l.endsWith("-") && /^[A-Za-z0-9-]+$/.test(l));
    if (!address) return { error: invalid("control.address", "a VISCA camera needs its address") };
    if (!ip && !host) return { error: invalid("control.address", "give an IP address or a host name, without a port (the port is its own field)") };
    if (control.replyTimeoutMs !== undefined && (control.replyTimeoutMs < 50 || control.replyTimeoutMs > 60000))
      return { error: invalid("control.replyTimeoutMs", "a camera's reply timeout is 50–60000 ms") };
    if (model === "ptzOptics" && control.transport === "ip")
      return { error: invalid("control.transport", "PTZOptics cameras take plain VISCA over TCP (port 5678) or UDP (port 1259), not Sony's VISCA over IP") };
    const port = model === "ptzOptics" ? (control.port ?? DEFAULT_PORT[control.transport]) : control.port;
    control = { kind: "visca", transport: control.transport, address, ...(port ? { port } : {}), ...(control.replyTimeoutMs ? { replyTimeoutMs: control.replyTimeoutMs } : {}) };
  }
  return { camera: { name, model, ...(source ? { source } : {}), keepConnected: b.keepConnected === true, control } };
}

/** `addRoutes` entry: `(ctx) => handler`. */
export const transeptRoutes = (c) => (ctx) => (req, res, { path }) => {
  const changed = () => ctx.push({ type: "transeptChanged", transept: transeptStatus(c) });
  const swAnswer = () => {
    changed();
    // (A SwitcherStatus, as the server answers: with the engine's tally.)
    ctx.json(res, 200, { ...c.switcher, tally: tallyOf(c) });
  };
  if (path === "/server" && req.method === "GET") {
    const server = ctx.fx.get("server");
    ctx.json(res, 200, { ...server, name: "Booth A", capabilities: [...server.capabilities, "transept", "transeptStreams", "transeptThumbs", ...(c.video ? ["transeptVideo"] : [])] });
    return true;
  }
  if (path === "/site/session" && req.method === "GET") {
    ctx.json(res, 200, { access: c.access, role: c.role, signedIn: false, unlocked: false });
    return true;
  }
  if (path === "/transept") {
    if (req.method === "PUT") {
      void body(req).then((b) => {
        if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "Transept's setting is for the site's admins");
        c.enabled = !!b.enabled;
        changed();
        ctx.json(res, 200, transeptStatus(c));
      });
      return true;
    }
    ctx.json(res, 200, transeptStatus(c));
    return true;
  }
  if (path === "/transept/format" && req.method === "PUT") {
    void body(req).then((b) => {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "the program format is for the site's admins");
      if (c.formatLocked) return ctx.apiError(res, 409, "conflict", c.formatLocked);
      if (streamsStatus(c).busy) return ctx.apiError(res, 409, "conflict", "the output can't change while Transept is streaming or recording");
      c.format = b.format ?? { resolution: "1920x1080", fps: "30" };
      c.runningFormat = null;
      changed();
      ctx.json(res, 200, transeptStatus(c));
    });
    return true;
  }
  if (path === "/transept/multiview" && req.method === "PUT") {
    void body(req).then((b) => {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "the multiview's layout is for the site's admins");
      if (!["all", "scenes", "cameras", "buses"].includes(b.layout)) return ctx.apiError(res, 400, "badRequest", "no such layout");
      c.multiviewLayout = b.layout;
      changed();
      ctx.json(res, 200, transeptStatus(c));
    });
    return true;
  }
  const thumb = path.match(/^\/transept\/scenes\/([^/]+)\/thumbnail$/);
  if (thumb && req.method === "GET") {
    const scene = scenesOf(c).find((s) => s.id === decodeURIComponent(thumb[1]));
    if (!scene) return ctx.apiError(res, 404, "notFound", "no such scene"), true;
    if (!c.enabled) return ctx.apiError(res, 409, "conflict", "Transept is off on this server: turn it on first"), true;
    res.writeHead(200, { "content-type": "image/svg+xml", "cache-control": "no-cache" });
    res.end(sceneSvg(scene, c));
    return true;
  }
  if (path === "/sources" && req.method === "GET") {
    ctx.json(res, 200, { sources: c.sources });
    return true;
  }
  if (verticalRoute(c, ctx, req, res, path, changed)) return true;
  // Streams and recording.
  if (path === "/transept/streams" && req.method === "GET") return ctx.json(res, 200, streamsSettings(c)), true;
  if (path === "/transept/streams/status" && req.method === "GET") return ctx.json(res, 200, streamsStatus(c)), true;
  if (path === "/transept/recordings" && req.method === "GET") return ctx.json(res, 200, c.recordings), true;
  if (path.startsWith("/transept/streams/") || path.startsWith("/transept/recording/")) {
    const streamsChanged = () => ctx.push({ type: "transeptStreamsChanged", streams: streamsStatus(c) });
    const answer = () => {
      streamsChanged();
      ctx.json(res, 200, streamsStatus(c));
    };
    void body(req).then((b) => {
      const admin = c.role === "admin";
      const dm = path.match(/^\/transept\/streams\/destinations(?:\/([^/]+))?$/);
      if (dm) {
        if (!admin) return ctx.apiError(res, 403, "forbidden", "stream destinations are for the site's admins");
        const id = dm[1] ? decodeURIComponent(dm[1]) : null;
        const i = id ? c.destinations.findIndex((d) => d.id === id) : -1;
        if (id && i < 0) return ctx.apiError(res, 404, "notFound", "no such destination");
        if (id && c.live.some((s) => s.destination === id)) return ctx.apiError(res, 409, "conflict", "the destination is live: stop it first");
        if (req.method === "DELETE") {
          c.destinations.splice(i, 1);
          return res.writeHead(204).end();
        }
        const name = String(b.name ?? "").trim();
        if (!name || name.length > 64) return ctx.json(res, 400, { error: { code: "badRequest", message: "name must be 1–64 characters", field: "name" } });
        const own = { youTube: "rtmps://a.rtmps.youtube.com:443/live2", facebook: "rtmps://live-api-s.facebook.com:443/rtmp" };
        const url = (b.url ?? "").trim() || own[b.service];
        if (!url) return ctx.json(res, 400, { error: { code: "badRequest", message: "url is needed", field: "url" } });
        if (!/^(rtmps?|srt):\/\/\S+$/.test(url)) return ctx.json(res, 400, { error: { code: "badRequest", message: "url must be an rtmp://, rtmps:// or srt:// URL", field: "url" } });
        const backupUrl = b.backup ? (b.backupUrl ?? "").trim() || (b.service === "youTube" ? "rtmps://b.rtmps.youtube.com:443/live2?backup=1" : null) : undefined;
        if (backupUrl === null) return ctx.json(res, 400, { error: { code: "badRequest", message: "backupUrl is needed for a backup ingest", field: "backupUrl" } });
        const old = id ? c.destinations[i] : null;
        const key = b.key === undefined ? old?.key : b.key.trim() || undefined;
        const d = { id: id ?? `dest-${Date.now() % 100000}`, name, service: b.service ?? "custom", url, ...(backupUrl ? { backupUrl } : {}), ...(key ? { key } : {}), quality: b.quality ?? "standard", adaptive: b.adaptive ?? true, selected: b.selected ?? true, ...(b.mix && b.mix !== "main" ? { mix: b.mix } : {}) };
        if (id) c.destinations[i] = d;
        else c.destinations.push(d);
        return ctx.json(res, id ? 200 : 201, publicDest(d));
      }
      if (path === "/transept/recording/settings" && req.method === "PUT") {
        if (!admin) return ctx.apiError(res, 403, "forbidden", "the recording settings are for the site's admins");
        if (b.folder && !b.folder.startsWith("/")) return ctx.json(res, 400, { error: { code: "badRequest", message: "folder must be an absolute path", field: "folder" } });
        c.recordingSettings = b;
        return ctx.json(res, 200, streamsSettings(c));
      }
      if (c.role === "viewer") return ctx.apiError(res, 403, "forbidden", "going live and recording are for operators and admins");
      if (path === "/transept/streams/live") {
        const ids = b.destinations ?? c.destinations.filter((d) => d.selected).map((d) => d.id);
        for (const id of ids) {
          const d = c.destinations.find((x) => x.id === id);
          if (!d) return ctx.apiError(res, 404, "notFound", `no destination ${id}`);
          if (d.service !== "custom" && !d.key) return ctx.apiError(res, 400, "badRequest", `${d.name} has no stream key`);
        }
        for (const id of ids) if (!c.live.some((s) => s.destination === id)) c.live.push(liveStream(c.destinations.find((x) => x.id === id)));
        if (c.recordingSettings.autoRecord && !c.recording) c.recording = recordingNow(c);
        // The ingests answer a moment later.
        setTimeout(() => {
          c.live = c.live.map((s) => (s.state === "connecting" ? { ...s, state: "live", sentKbps: s.videoKbps + 160, durationS: 1 } : s));
          streamsChanged();
        }, 600).unref?.();
        return answer();
      }
      if (path === "/transept/streams/stop") {
        const ids = b.destinations ?? c.live.map((s) => s.destination);
        c.live = c.live.filter((s) => !ids.includes(s.destination));
        c.alerts = c.alerts.filter((a) => !ids.includes(a.about));
        return answer();
      }
      if (path === "/transept/recording/start") {
        if (c.recording) return ctx.apiError(res, 409, "conflict", "already recording");
        c.recording = recordingNow(c);
        return answer();
      }
      if (path === "/transept/recording/stop") {
        if (!c.recording) return ctx.apiError(res, 409, "conflict", "not recording");
        c.recording = null;
        return answer();
      }
      if (path === "/transept/recording/pause") {
        if (!c.recording) return ctx.apiError(res, 409, "conflict", "not recording");
        c.recording = { ...c.recording, paused: !!b.paused };
        return answer();
      }
      ctx.apiError(res, 404, "notFound", "no such route");
    });
    return true;
  }
  if (libraryRoute(c, ctx, req, res, path, changed)) return true;
  if (soundRoute(c, ctx, req, res, path, changed)) return true;
  // The cameras' setup (admins).
  const setup = path.match(/^\/transept\/cameras(?:\/([^/]+))?$/);
  if (setup && req.method !== "GET") {
    void body(req).then((b) => {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "Setting up cameras is for the site's admins");
      const id = setup[1] ? decodeURIComponent(setup[1]) : null;
      const i = id ? c.cameras.findIndex((x) => x.id === id) : -1;
      if (id && i < 0) return ctx.apiError(res, 404, "notFound", "no such camera");
      if (req.method === "DELETE" && id) {
        c.cameras.splice(i, 1);
        changed();
        res.writeHead(204).end();
        return;
      }
      const r = checkCamera(c, id, b);
      if (r.error) return ctx.json(res, r.error.status, { error: { code: r.error.code, message: r.error.message, field: r.error.field } });
      if (id) {
        const old = c.cameras[i];
        c.cameras[i] = { ...old, ...r.camera, source: r.camera.source, status: { state: r.camera.control.kind === "none" ? "noControl" : "idle" } };
        changed();
        return ctx.json(res, 200, c.cameras[i]);
      }
      const cam = { id: `cam-${c.cameras.length + 1}-${Date.now() % 1000}`, ...r.camera, presets: presets(), status: { state: r.camera.control.kind === "none" ? "noControl" : "idle" } };
      c.cameras.push(cam);
      changed();
      ctx.json(res, 201, cam);
    });
    return true;
  }
  if (!path.startsWith("/transept/") || req.method === "GET") return false;
  const sw = c.switcher;
  void body(req).then((b) => {
    if (c.role === "viewer") return ctx.apiError(res, 403, "forbidden", "Switching is for operators and admins");
    if (path === "/transept/preview") {
      sw.preview = b.scene;
      return swAnswer();
    }
    if (path === "/transept/program") {
      if (sw.preview === b.scene) sw.preview = sw.program;
      sw.program = b.scene;
      return swAnswer();
    }
    if (path === "/transept/cut" || path === "/transept/take") {
      [sw.program, sw.preview] = [sw.preview, sw.program];
      sw.inTransition = false;
      sw.position = 0;
      return swAnswer();
    }
    if (path === "/transept/tbar") {
      const done = b.position >= 1 || (b.release && b.position >= 0.5);
      if (done) [sw.program, sw.preview] = [sw.preview, sw.program];
      sw.position = done || b.release ? 0 : b.position;
      sw.inTransition = sw.position > 0;
      return swAnswer();
    }
    if (path === "/transept/ftb") {
      sw.ftb = b.on ?? !sw.ftb;
      sw.ftbLevel = sw.ftb ? 1 : 0;
      return swAnswer();
    }
    if (path === "/transept/transition") {
      if (b.kind === "luma" && !c.inputs.some((i) => i.id === b.pattern)) return ctx.json(res, 400, { error: { code: "badRequest", field: "pattern", message: "a luma wipe's pattern is an input" } });
      sw.transition = { kind: b.kind, durationMs: b.durationMs, ...(b.soft !== undefined ? { soft: b.soft } : {}), ...(b.kind === "luma" ? { pattern: b.pattern, invert: !!b.invert } : {}) };
      changed();
      return ctx.json(res, 200, sw.transition);
    }
    const m = path.match(/^\/transept\/cameras\/([^/]+)\/(move|presets\/(\d+)(?:\/(recall|store))?)$/);
    const cam = m && c.cameras.find((x) => x.id === decodeURIComponent(m[1]));
    if (!cam) return ctx.apiError(res, 404, "notFound", "no such camera");
    if (cam.status.state === "unreachable") return ctx.apiError(res, 503, "unavailable", cam.status.lastError ?? "the camera didn't answer");
    const n = m[3] ? Number(m[3]) : 0;
    if (m[2] === "move") cam.status = { state: "online" };
    else if (m[4] === "recall") cam.status = { state: "online", movingTo: n };
    else if (m[4] === "store") cam.status = { state: "online", lastPreset: n };
    else cam.presets = cam.presets.map((p) => (p.number === n ? { ...p, name: b.name ?? "" } : p));
    changed();
    ctx.json(res, 200, cam);
  });
  return true;
};

// ---------------------------------------------------------------- the library

const err = (res, ctx, status, code, message, field) => ctx.json(res, status, { error: { code, message, ...(field ? { field } : {}) } });

/** The library's routes (inputs, fonts, scenes, global layers); true when handled. */
function libraryRoute(c, ctx, req, res, path, changed) {
  if (!/^\/transept\/(inputs|fonts|scenes|scene-order|global-layers)(\/|$)/.test(path)) return false;
  if (req.method === "GET") {
    if (path === "/transept/fonts") ctx.json(res, 200, c.fonts);
    else if (path === "/transept/inputs") ctx.json(res, 200, c.inputs);
    else if (path === "/transept/global-layers") ctx.json(res, 200, c.globalLayers);
    else if (path === "/transept/scenes") ctx.json(res, 200, scenesOf(c));
    else return false;
    return true;
  }
  void body(req).then((b) => {
    const admin = c.role === "admin";
    const operator = admin || c.role === "operator";
    const f = c.failNext;
    if (f && f.method === req.method && path.startsWith(f.path)) {
      c.failNext = null;
      return err(res, ctx, f.status ?? 400, f.status === 409 ? "conflict" : "badRequest", f.message, f.field);
    }
    let m;
    // Inputs.
    if (path === "/transept/inputs" && req.method === "POST") {
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up inputs is for the site's admins");
      const name = String(b.name ?? "").trim();
      if (!name) return err(res, ctx, 400, "badRequest", "an input's name is 1–64 characters", "name");
      if (c.inputs.some((i) => i.name.toLowerCase() === name.toLowerCase())) return err(res, ctx, 409, "conflict", `there is an input named "${name}" already`, "name");
      const i = { id: `in-${Date.now() % 100000}`, name, source: b.source };
      c.inputs.push(i);
      changed();
      return ctx.json(res, 201, i);
    }
    if ((m = path.match(/^\/transept\/inputs\/([^/]+)(\/text)?$/))) {
      const i = c.inputs.find((x) => x.id === decodeURIComponent(m[1]));
      if (!i) return err(res, ctx, 404, "notFound", "no such input");
      if (m[2]) {
        if (!operator) return err(res, ctx, 403, "forbidden", "Changing a title's text is for operators and admins");
        if (i.source.kind !== "title") return err(res, ctx, 409, "conflict", `${i.name} isn't a title`);
        i.source = { kind: "title", title: { ...i.source.title, text: b.text, ...(b.subtext !== undefined ? { subtext: b.subtext } : {}) } };
        changed();
        return ctx.json(res, 200, i);
      }
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up inputs is for the site's admins");
      if (req.method === "DELETE") {
        const uses = [...scenesOf(c).filter((s) => s.layers.some((l) => l.source.kind === "input" && l.source.input === i.id)).map((s) => `the scene "${s.name}"`), ...c.globalLayers.filter((l) => l.source.kind === "input" && l.source.input === i.id).map((l) => `the global layer "${l.name || i.name}"`)];
        if (uses.length) return err(res, ctx, 409, "conflict", `${i.name} is in use by ${uses.join(", ")}: take it out there first`);
        c.inputs = c.inputs.filter((x) => x !== i);
        changed();
        return res.writeHead(204).end();
      }
      Object.assign(i, { name: String(b.name ?? i.name).trim(), source: b.source ?? i.source });
      changed();
      return ctx.json(res, 200, i);
    }
    // Scenes.
    if (path === "/transept/scene-order" && req.method === "PUT") {
      if (!admin) return err(res, ctx, 403, "forbidden", "Ordering scenes is for the site's admins");
      c.order = b.scenes;
      changed();
      return ctx.json(res, 200, scenesOf(c));
    }
    const number = (layers) => {
      let next = Math.max(0, ...layers.map((l) => l.id ?? 0)) + 1;
      return layers.map((l) => full({ ...l, id: l.id || next++ }));
    };
    if (path === "/transept/scenes" && req.method === "POST") {
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up scenes is for the site's admins");
      const s = { id: `scene-new-${Date.now() % 100000}`, name: String(b.name ?? "").trim(), layers: number(b.layers ?? []) };
      c.scenes.push(s);
      changed();
      return ctx.json(res, 201, s);
    }
    if ((m = path.match(/^\/transept\/scenes\/([^/]+)(?:\/(duplicate|layers\/(\d+)\/visible))?$/))) {
      const id = decodeURIComponent(m[1]);
      const all = scenesOf(c);
      const sc = all.find((s) => s.id === id);
      if (!sc) return err(res, ctx, 404, "notFound", "no such scene");
      if (m[2] === "duplicate") {
        if (!admin) return err(res, ctx, 403, "forbidden", "Setting up scenes is for the site's admins");
        const copy = { id: `scene-copy-${Date.now() % 100000}`, name: `${sc.name} copy`, layers: structuredClone(sc.layers) };
        c.scenes.push(copy);
        changed();
        return ctx.json(res, 201, copy);
      }
      if (m[3]) {
        if (!operator) return err(res, ctx, 403, "forbidden", "Showing and hiding layers is for operators and admins");
        const l = sc.layers.find((x) => x.id === Number(m[3]));
        if (!l) return err(res, ctx, 404, "notFound", "no such layer");
        l.visible = !!b.on;
        changed();
        return ctx.json(res, 200, sc);
      }
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up scenes is for the site's admins");
      if (sc.camera) return err(res, ctx, 409, "conflict", `${sc.name} is a camera's own scene`);
      if (req.method === "DELETE") {
        const by = all.filter((s) => s.layers.some((l) => l.source.kind === "scene" && l.source.scene === id));
        if (by.length) return err(res, ctx, 409, "conflict", `${sc.name} is in use by ${by.map((s) => `the scene "${s.name}"`).join(", ")}: take it out there first`);
        c.scenes = c.scenes.filter((s) => s.id !== id);
        changed();
        return res.writeHead(204).end();
      }
      const bad = (b.layers ?? []).findIndex((l) => l.rect && (l.rect[2] <= 0 || l.rect[3] <= 0 || l.rect[0] >= 1 || l.rect[1] >= 1));
      if (bad >= 0) return err(res, ctx, 400, "badRequest", "a layer's rectangle must have a size and show some of it in the frame", `layers[${bad}].rect`);
      Object.assign(sc, { name: String(b.name ?? sc.name).trim(), layers: number(b.layers ?? []) });
      changed();
      return ctx.json(res, 200, sc);
    }
    // Global layers.
    if (path === "/transept/global-layers" && req.method === "POST") {
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up global layers is for the site's admins");
      if (c.globalLayers.length >= 8) return err(res, ctx, 409, "conflict", "there are 8 global layers already");
      const g = full({ ...b, id: Math.max(0, ...c.globalLayers.map((x) => x.id)) + 1 });
      c.globalLayers.push(g);
      changed();
      return ctx.json(res, 201, g);
    }
    if ((m = path.match(/^\/transept\/global-layers\/(\d+)(\/visible)?$/))) {
      const g = c.globalLayers.find((x) => x.id === Number(m[1]));
      if (!g) return err(res, ctx, 404, "notFound", "no such global layer");
      if (m[2]) {
        if (!operator) return err(res, ctx, 403, "forbidden", "Showing and hiding layers is for operators and admins");
        g.visible = !!b.on;
        changed();
        return ctx.json(res, 200, g);
      }
      if (!admin) return err(res, ctx, 403, "forbidden", "Setting up global layers is for the site's admins");
      if (req.method === "DELETE") {
        c.globalLayers = c.globalLayers.filter((x) => x !== g);
        changed();
        return res.writeHead(204).end();
      }
      Object.assign(g, full({ ...b, id: g.id }));
      changed();
      return ctx.json(res, 200, g);
    }
    err(res, ctx, 404, "notFound", `no route ${req.method} ${path} in the stub`);
  });
  return true;
}
