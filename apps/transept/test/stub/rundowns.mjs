// Transept's rundown routes for Oriel's stub server (`addRoutes`, before `transeptRoutes`): the
// rundowns (`GET`, `POST /api/v1/transept/rundowns`, `PUT`, `DELETE …/{id}`, `POST …/{id}/duplicate`,
// with the server's field errors) and the show's steps (`PUT /api/v1/transept/rundown`, `POST
// …/rundown/go`, `…/next`, `…/previous`: the item's scene on preview), answered from the same
// `control` as Transept's routes (`control.rundowns`, `control.rundown`). Synthetic data only.

import { transeptStatus } from "./transept.mjs";

/** A sample rundown on the stub's scenes (scene-1 Wide, scene-2 Pulpit, scene-3 Band). */
export function sampleRundowns() {
  const item = (id, title, scene, length, notes = "", transition) => ({ id, title, scene, notes, ...(length ? { length } : {}), ...(transition ? { transition } : {}) });
  return [
    {
      id: "run-1",
      name: "Sunday Service",
      date: "2026-12-06",
      items: [
        item("i-1", "Pre-service loop", "scene-1", 900),
        item("i-2", "Welcome & announcements", "scene-2", 360, "Mention the [EVENT] sign-up"),
        item("i-3", "Worship · 3 songs", "scene-3", 960, "Slow push in on the chorus", { kind: "fade", durationMs: 2000 }),
        item("i-4", "Scripture reading", "scene-2", 240),
        item("i-5", "Sermon", "scene-2", 2160, "Wide shot when the speaker walks"),
        item("i-6", "Response song", "scene-3", 360),
        item("i-7", "Closing & dismissal", "scene-1", 240),
        item("i-8", "Post-service", "scene-1"),
      ],
    },
    { id: "run-2", name: "Evening prayer", date: "2026-12-06", items: [item("j-1", "Opening", "scene-1", 120), item("j-2", "Readings", "scene-2", 600)] },
  ];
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

const invalid = (field, message) => ({ status: 400, code: "badRequest", field, message });
let seq = 100;

/** The server's checks of a `PutTranseptRundown`, as far as the shots need them. */
function check(c, b, old) {
  const name = String(b.name ?? "").trim();
  if (!name || name.length > 64) return { error: invalid("name", "a rundown's name is 1–64 characters") };
  const scenes = transeptStatus(c).scenes.map((s) => s.id);
  const items = [];
  for (const [n, it] of (b.items ?? []).entries()) {
    const title = String(it.title ?? "").trim();
    if (!title) return { error: invalid(`items[${n}].title`, "an item's title is 1–100 characters") };
    if (!scenes.includes(it.scene)) return { error: invalid(`items[${n}].scene`, "pick one of the scenes") };
    const kept = it.id && old.some((o) => o.id === it.id);
    items.push({ ...it, id: kept ? it.id : `i-${++seq}`, title, notes: it.notes ?? "" });
  }
  return { rundown: { name, ...(b.date ? { date: b.date } : {}), items } };
}

/** `addRoutes` entry: `(ctx) => handler`. */
export const rundownRoutes = (c) => (ctx) => (req, res, { path }) => {
  if (!path.startsWith("/transept/rundown")) return false;
  const changed = () => ctx.push({ type: "transeptChanged", transept: transeptStatus(c) });
  if (path === "/transept/rundowns" && req.method === "GET") {
    ctx.json(res, 200, c.rundowns);
    return true;
  }
  if (path === "/transept/rundown" && req.method === "GET") {
    ctx.json(res, 200, c.rundown);
    return true;
  }
  void body(req).then((b) => {
    const m = path.match(/^\/transept\/rundowns(?:\/([^/]+))?(\/duplicate)?$/);
    if (m) {
      if (c.role !== "admin") return ctx.apiError(res, 403, "forbidden", "Rundowns are written by the site's admins");
      const id = m[1] ? decodeURIComponent(m[1]) : null;
      const i = id ? c.rundowns.findIndex((r) => r.id === id) : -1;
      if (id && i < 0) return ctx.apiError(res, 404, "notFound", "no such rundown");
      if (m[2]) {
        const r = c.rundowns[i];
        const copy = { ...structuredClone(r), id: `run-${++seq}`, name: `${r.name} copy`, items: r.items.map((it) => ({ ...it, id: `i-${++seq}` })) };
        c.rundowns.push(copy);
        changed();
        return ctx.json(res, 201, copy);
      }
      if (req.method === "DELETE") {
        c.rundowns.splice(i, 1);
        if (c.rundown.rundown === id) c.rundown = {};
        changed();
        res.writeHead(204).end();
        return;
      }
      const r = check(c, b, id ? c.rundowns[i].items : []);
      if (r.error) return ctx.json(res, r.error.status, { error: { code: r.error.code, message: r.error.message, field: r.error.field } });
      if (id) c.rundowns[i] = { id, ...r.rundown };
      else c.rundowns.push({ id: `run-${++seq}`, ...r.rundown });
      changed();
      return ctx.json(res, id ? 200 : 201, id ? c.rundowns[i] : c.rundowns.at(-1));
    }
    if (c.role === "viewer") return ctx.apiError(res, 403, "forbidden", "The rundown is for operators and admins");
    if (path === "/transept/rundown" && req.method === "PUT") {
      if (b.rundown !== c.rundown.rundown) c.rundown = b.rundown ? { rundown: b.rundown, next: c.rundowns.find((r) => r.id === b.rundown)?.items[0]?.id } : {};
      changed();
      return ctx.json(res, 200, c.rundown);
    }
    const r = c.rundowns.find((x) => x.id === c.rundown.rundown);
    if (!r) return ctx.apiError(res, 409, "conflict", "no rundown is active: pick one first");
    const at = (id) => r.items.findIndex((x) => x.id === id);
    let target = -1;
    if (path === "/transept/rundown/go") target = at(b.item);
    else {
      const from = c.rundown.cued ? at(c.rundown.cued) : c.rundown.onAir ? at(c.rundown.onAir) : -1;
      target = path.endsWith("/next") ? from + 1 : from - 1;
    }
    if (target < 0 || target >= r.items.length) return ctx.apiError(res, 409, "conflict", path.endsWith("/previous") ? "this is the first item of the rundown" : "that was the last item of the rundown");
    const it = r.items[target];
    c.switcher.preview = it.scene;
    c.rundown = { ...c.rundown, cued: it.id, next: r.items[target + 1]?.id };
    if (!c.rundown.next) delete c.rundown.next;
    changed();
    ctx.json(res, 200, c.rundown);
  });
  return true;
};
