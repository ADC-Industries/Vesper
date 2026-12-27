// Cantor's routes for Oriel's stub server (apps/oriel/test/stub/server.mjs, `addRoutes`): the
// server says it has Cantor, who this window is (`GET /site/session`) and Cantor's status
// (`GET /api/v1/cantor`: `CantorState`; `PUT` turns it on or off, with `cantorChanged`). `control` sets the role, the site's access,
// the setting and the desk's state between shots; `PATCH` applies the Console's commands to a
// synthetic desk (test/stub/cantorDesk.mjs); `GET /cantor/plugins` and `/cantor/plugin-params`
// answer synthetic plugins. Synthetic data only.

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
  };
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
    },
    desk: running ? deskState(c) : null,
    busSources: busSources(),
  };
}

/** `addRoutes` entry: `(ctx) => handler`. */
export const cantorRoutes = (c) => (ctx) => (req, res, { path, query }) => {
  if (path === "/server" && req.method === "GET") {
    const server = ctx.fx.get("server");
    ctx.json(res, 200, { ...server, name: "Booth A", capabilities: [...server.capabilities, "cantor"] });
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
