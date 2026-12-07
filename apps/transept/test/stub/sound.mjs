// The stream mix's routes for the Transept stub (`/api/v1/transept/sound…`, `GET
// /api/v1/audio-input-devices`) and its meters: a `transeptSoundLevels` event every 500 ms
// with the same static levels (the shots draw meters still). Synthetic data only.

/** The stream mix and its meters as the shots start them. */
export function soundControl() {
  const s = (id, kind, extra = {}) => ({ id, kind, firstChannel: 0, levelDb: 0, muted: false, solo: false, ...extra });
  return {
    streamMix: {
      sources: [
        s("vesper", "vesper"),
        s("camera:cam-2", "camera", { target: "cam-2", levelDb: -6 }),
        s("camera:cam-1", "camera", { target: "cam-1", levelDb: -18, muted: true }),
        s("input:in-lobby", "input", { target: "in-lobby", levelDb: -12, solo: true }),
        s("card", "card", { device: "hw:CARD=Desk,DEV=0", levelDb: 3 }),
      ],
      masterDb: -2,
      masterMuted: false,
    },
    /** Each source's meter (`master`, `monitor` too). */
    soundLevels: [
      { id: "vesper", peak: -8, rms: -14 },
      { id: "camera:cam-2", peak: -20, rms: -27 },
      { id: "camera:cam-1", peak: -30, rms: -38 },
      { id: "input:in-lobby", peak: -24, rms: -31 },
      { id: "card", peak: -2, rms: -7 },
      { id: "master", peak: -5, rms: -11 },
      { id: "monitor", peak: -24, rms: -31 },
    ],
    audioInputDevices: [
      { name: "default", description: "The system's default device", default: true },
      { name: "hw:CARD=Desk,DEV=0", description: "USB desk", channels: 16 },
      { name: "hw:CARD=PCH,DEV=0", description: "Built-in audio", channels: 2 },
    ],
  };
}

const MIN_DB = -60;
const MAX_DB = 12;

/** The stream mix as the status carries it (each source's problem, as the server says it). */
export function streamMixOf(c) {
  return {
    ...c.streamMix,
    sources: c.streamMix.sources.map((s) => {
      let problem;
      if (s.kind !== "vesper" && !c.enabled) problem = "Transept isn't running";
      else if (s.kind === "camera" && !c.cameras.some((x) => x.id === s.target)) problem = "the camera was removed";
      else if (s.kind === "input" && !c.inputs.some((x) => x.id === s.target)) problem = "the input was removed";
      return problem ? { ...s, problem } : s;
    }),
  };
}

const timers = new WeakMap();

/** Starts the meters' events for `ctx` (once per stub context). */
function meters(c, ctx) {
  if (timers.has(ctx)) return;
  const t = setInterval(() => {
    if (c.enabled) ctx.push({ type: "transeptSoundLevels", levels: c.soundLevels });
  }, 500);
  t.unref?.();
  timers.set(ctx, t);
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

const err = (res, ctx, status, code, message, field) => ctx.json(res, status, { error: { code, message, ...(field ? { field } : {}) } });

/** The stream mix's routes; true when handled. */
export function soundRoute(c, ctx, req, res, path, changed) {
  meters(c, ctx);
  if (path === "/audio-input-devices" && req.method === "GET") {
    ctx.json(res, 200, c.audioInputDevices);
    return true;
  }
  if (!path.startsWith("/transept/sound")) return false;
  if (path === "/transept/sound" && req.method === "GET") {
    ctx.json(res, 200, streamMixOf(c));
    return true;
  }
  void body(req).then((b) => {
    const mix = c.streamMix;
    if (path === "/transept/sound/sources" && req.method === "PUT") {
      if (c.role !== "admin") return err(res, ctx, 403, "forbidden", "Choosing the stream's sources is for the site's admins");
      const old = new Map(mix.sources.map((s) => [s.id, s]));
      const next = [];
      for (const [n, p] of (b.sources ?? []).entries()) {
        const id = p.kind === "vesper" || p.kind === "card" ? p.kind : `${p.kind}:${p.target}`;
        if (next.some((s) => s.id === id)) return err(res, ctx, 400, "badRequest", "a source is in the mix once", `sources[${n}]`);
        const k = old.get(id);
        next.push({
          id,
          kind: p.kind,
          ...(p.target ? { target: p.target } : {}),
          ...(p.device ? { device: p.device } : {}),
          firstChannel: p.firstChannel ?? 0,
          levelDb: k?.levelDb ?? 0,
          muted: k?.muted ?? false,
          solo: k?.solo ?? false,
        });
      }
      mix.sources = next;
      changed();
      return ctx.json(res, 200, streamMixOf(c));
    }
    const m = path.match(/^\/transept\/sound\/(master|sources\/(.+))$/);
    if (!m || req.method !== "PATCH") return err(res, ctx, 404, "notFound", `no route ${req.method} ${path} in the stub`);
    if (c.role === "viewer") return err(res, ctx, 403, "forbidden", "The stream mix is for operators and admins");
    const level = b.levelDb === undefined ? undefined : Math.min(MAX_DB, Math.max(MIN_DB, b.levelDb));
    if (m[1] === "master") {
      if (b.solo !== undefined) return err(res, ctx, 400, "badRequest", "the master has no solo", "solo");
      if (level !== undefined) mix.masterDb = level;
      if (b.muted !== undefined) mix.masterMuted = b.muted;
    } else {
      const s = mix.sources.find((x) => x.id === decodeURIComponent(m[2]));
      if (!s) return err(res, ctx, 404, "notFound", "no such source in the stream mix");
      if (level !== undefined) s.levelDb = level;
      if (b.muted !== undefined) s.muted = b.muted;
      if (b.solo !== undefined) s.solo = b.solo;
    }
    changed();
    ctx.json(res, 200, streamMixOf(c));
  });
  return true;
}
