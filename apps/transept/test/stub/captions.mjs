// Transept's captions routes for Oriel's stub server (`addRoutes`, before `transeptRoutes`): the
// setup (`PUT /api/v1/transept/captions`, admins, with the server's field errors), on and off
// (`PUT …/captions/on`, refused while not set up) and a typed line (`POST …/captions/line`,
// rolled up to the lines set), answered from the same `control` as Transept's routes
// (`control.captions`). Synthetic data only.

import { transeptStatus } from "./transept.mjs";

/** Captions as the server starts: not set up. */
export function defaultCaptions() {
  return { settings: { mode: "off", source: "vesper", lines: 2, clearAfterS: 6 }, on: false, lines: [] };
}

/** Captions on, closed captions and the picture, mid-sentence. */
export function liveCaptions(mode = "both") {
  return {
    settings: { mode, source: "vesper", lines: 2, clearAfterS: 6 },
    on: true,
    lines: ["and the grace of the Lord be with you", "as we go out into this week together"],
    lastLine: "as we go out into this week together",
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

/** `addRoutes` entry: `(ctx) => handler`. */
export const captionRoutes = (c) => (ctx) => (req, res, { path }) => {
  if (!path.startsWith("/transept/captions")) return false;
  c.captions ??= defaultCaptions();
  const answer = () => {
    ctx.push({ type: "transeptChanged", transept: transeptStatus(c) });
    ctx.json(res, 200, c.captions);
  };
  if (req.method === "GET") {
    ctx.json(res, 200, c.captions);
    return true;
  }
  void body(req).then((b) => {
    const cap = c.captions;
    if (path === "/transept/captions" && req.method === "PUT") {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "Captions are set up by the site's admins");
      if (!(b.lines >= 1 && b.lines <= 3)) return ctx.json(res, 400, { error: { code: "badRequest", field: "lines", message: "1–3 lines" } });
      if (!(b.clearAfterS >= 0 && b.clearAfterS <= 60)) return ctx.json(res, 400, { error: { code: "badRequest", field: "clearAfterS", message: "0–60 seconds (0: never)" } });
      cap.settings = { mode: b.mode, source: b.source, lines: b.lines, clearAfterS: b.clearAfterS };
      cap.lines = cap.lines.slice(-b.lines);
      return answer();
    }
    if (path === "/transept/captions/on" && req.method === "PUT") {
      if (b.on && cap.settings.mode === "off") return ctx.apiError(res, 409, "conflict", "captions aren't set up: an admin chooses where they go in Config ▸ Captions");
      cap.on = !!b.on;
      if (!cap.on) cap.lines = [];
      return answer();
    }
    if (path === "/transept/captions/line" && req.method === "POST") {
      const text = String(b.text ?? "").split(/\s+/).filter(Boolean).join(" ");
      if (!text) return ctx.json(res, 400, { error: { code: "badRequest", field: "text", message: "a caption is 1–200 characters, without control characters" } });
      if (!cap.on) return ctx.apiError(res, 409, "conflict", "captions are off: turn them on first");
      cap.lastLine = text;
      cap.lines = [...cap.lines, text].slice(-cap.settings.lines);
      return answer();
    }
    ctx.apiError(res, 404, "notFound", "no such route");
  });
  return true;
};
