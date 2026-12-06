// The clear group editor's stub routes (the bottom bin's Clear Groups tab): while
// `clearGroupsStub.on`, made-up clear groups that can be created, changed and deleted in memory
// (`/clear-groups`, If-Match not checked). Off by default (the captured fixture has none), so
// nothing else changes; `scripts/shots/clearGroups.mjs` turns it on.

const instances = new Set();
export const clearGroupsStub = {
  on: false,
  start: () => instances.forEach((i) => i.start()),
  stop: () => instances.forEach((i) => i.stop()),
};

const seed = () => [
  { revision: "cg-1", schemaVersion: 2, id: "c1ea0000-0000-4000-8000-000000000001", name: "Clear All", sortKey: "V", targets: [{}, { destination: "announcements" }, { layer: "timelines" }] },
  { revision: "cg-2", schemaVersion: 2, id: "c1ea0000-0000-4000-8000-000000000002", name: "Lyrics Off", sortKey: "k", targets: [{ layer: "slide" }, { layer: "props" }], icon: "star", tint: { r: 0.26, g: 0.5, b: 0.92, a: 1 } },
  { revision: "cg-3", schemaVersion: 2, id: "c1ea0000-0000-4000-8000-000000000003", name: "Stop Audio", sortKey: "s", targets: [{ layer: "audio" }, { layer: "audioEffects" }], icon: "audio", tint: { r: 0.93, g: 0.52, b: 0.16, a: 1 } },
];

export default function clearGroupsRoutes({ fx, json, apiError, push }) {
  let docs = structuredClone(fx.get("clear-groups") ?? []);
  let rev = 10;
  // (Sort keys compare as plain byte strings, as the server's.)
  const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  const sorted = () => [...docs].sort((a, b) => cmp(a.sortKey ?? "", b.sortKey ?? "") || cmp(a.id, b.id));
  const changed = (id, change) => push({ type: "documentChanged", kind: "clearGroup", id, change });
  const inst = {};
  instances.add(inst);
  inst.start = () => {
    clearGroupsStub.on = true;
    docs = seed();
  };
  inst.stop = () => {
    clearGroupsStub.on = false;
    docs = structuredClone(fx.get("clear-groups") ?? []);
  };

  return (req, res, { parts }) => {
    if (!clearGroupsStub.on || parts[0] !== "clear-groups") return false;
    if (req.method === "GET" && parts.length === 1) {
      json(res, 200, sorted());
      return true;
    }
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      const doc = body ? JSON.parse(body) : {};
      if (req.method === "POST" && parts.length === 1) {
        const last = sorted().at(-1)?.sortKey ?? "";
        const e = { schemaVersion: 2, targets: [{}], ...doc, id: `c1ea0000-0000-4000-8000-${String(Date.now()).slice(-12)}`, sortKey: `${last}V`, revision: `cg-${(rev += 1)}` };
        docs.push(e);
        changed(e.id, "added");
        return json(res, 201, e);
      }
      const i = docs.findIndex((d) => d.id === parts[1]);
      if (i < 0) return apiError(res, 404, "notFound", "no such clear group");
      if (req.method === "GET") return json(res, 200, docs[i]);
      if (req.method === "PUT") {
        docs[i] = { ...doc, sortKey: doc.sortKey || docs[i].sortKey, revision: `cg-${(rev += 1)}` };
        changed(docs[i].id, "changed");
        return json(res, 200, docs[i]);
      }
      if (req.method === "DELETE") {
        docs.splice(i, 1);
        changed(parts[1], "removed");
        res.writeHead(204);
        return res.end();
      }
      return apiError(res, 405, "methodNotAllowed", "not here");
    });
    return true;
  };
}
