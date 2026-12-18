// The macro panel's stub routes (the bottom bin's Macros tab): while `macrosStub.on`, made-up
// macros that can be created, changed and deleted in memory (`/macros`, If-Match not checked).
// Off by default (the captured fixture has none: the list is empty), so nothing else changes;
// `scripts/shots/macros.mjs` turns it on.

const instances = new Set();
export const macrosStub = {
  on: false,
  start: () => instances.forEach((i) => i.start()),
  stop: () => instances.forEach((i) => i.stop()),
};

const id = (n) => `3ac70000-0000-4000-8000-00000000000${n}`;
const blue = { r: 0.05, g: 0.2, b: 0.4, a: 1 };
const orange = { r: 0.9, g: 0.5, b: 0.15, a: 1 };
const red = { r: 0.8, g: 0.22, b: 0.22, a: 1 };
const green = { r: 0.22, g: 0.62, b: 0.32, a: 1 };
const COUNTDOWN = { id: "a58d3d0d-1156-47fb-ae58-4f2045faa7c8", name: "Service Countdown" };
const PARKING = { id: "b839ee0c-15dd-4cbd-8a45-ca3a8943abd0", name: "Parking" };
const LOWER_THIRD = { id: "55a5fa28-6180-40d0-af62-d4a768903dad", name: "Lower Third" };

const seed = () => [
  {
    revision: "m-1",
    schemaVersion: 1,
    id: id(1),
    name: "Walk-in",
    sortKey: "V",
    icon: "play",
    color: blue,
    collections: ["Sunday"],
    actions: [
      { id: id(11), kind: { type: "clearLayer", targets: [{ layer: "slide" }] } },
      { id: id(12), kind: { type: "timer", timer: COUNTDOWN, operation: { type: "restart" } } },
      { id: id(13), delay: 2, kind: { type: "message", message: PARKING } },
      { id: id(14), delay: 90, kind: { type: "communication", protocol: "udp", address: "192.0.2.20:7000", message: "lights walkin\\r" } },
    ],
  },
  {
    revision: "m-2",
    schemaVersion: 1,
    id: id(2),
    name: "Service Start",
    sortKey: "k",
    icon: "bell",
    color: green,
    collections: ["Sunday"],
    runOnStartup: false,
    actions: [
      { id: id(21), kind: { type: "message", message: PARKING, show: false } },
      { id: id(22), kind: { type: "capture" } },
      // routes/audioInputs.mjs's input.
      { id: id(23), kind: { type: "audioInput", input: { id: "a1d10000-0000-4000-8000-0000000000a1", name: "Pulpit mic" }, on: true, levelDb: -6 } },
    ],
  },
  { revision: "m-3", schemaVersion: 1, id: id(3), name: "Stage Only", sortKey: "s", icon: "slide", collections: ["Sunday", "Stage"], actions: [{ id: id(31), kind: { type: "slideDestination", target: "stageOnly" } }] },
  { revision: "m-4", schemaVersion: 1, id: id(4), name: "Countdown", sortKey: "t", icon: "timer", color: orange, actions: [{ id: id(41), kind: { type: "timer", timer: COUNTDOWN } }] },
  { revision: "m-5", schemaVersion: 1, id: id(5), name: "Name Tag", sortKey: "u", icon: "letterN", actions: [{ id: id(51), kind: { type: "prop", prop: LOWER_THIRD } }] },
  { revision: "m-6", schemaVersion: 1, id: id(6), name: "Stop Everything", sortKey: "w", icon: "xClear", color: red, runOnStartup: true, actions: [{ id: id(61), kind: { type: "clearLayer", targets: [{}] } }, { id: id(62), kind: { type: "capture", operation: { type: "stopAll" } } }] },
];

export default function macrosRoutes({ json, apiError, push }) {
  let docs = [];
  let rev = 10;
  // (Sort keys compare as plain byte strings, as the server's.)
  const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  const sorted = () => [...docs].sort((a, b) => cmp(a.sortKey ?? "", b.sortKey ?? "") || cmp(a.id, b.id));
  const changed = (id, change) => push({ type: "documentChanged", kind: "macro", id, change });
  const inst = {};
  instances.add(inst);
  inst.start = () => {
    macrosStub.on = true;
    docs = seed();
  };
  inst.stop = () => {
    macrosStub.on = false;
    docs = [];
  };

  return (req, res, { parts }) => {
    if (parts[0] !== "macros") return false;
    // Off: none, as a server with no macros answers (Oriel loads the list at every connect).
    if (!macrosStub.on) {
      if (req.method !== "GET" || parts.length !== 1) return false;
      json(res, 200, []);
      return true;
    }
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
        const e = { schemaVersion: 1, actions: [], ...doc, id: doc.id ?? `3ac70000-0000-4000-8000-${String(Date.now()).slice(-12)}`, sortKey: `${last}V`, revision: `m-${(rev += 1)}` };
        docs.push(e);
        changed(e.id, "added");
        return json(res, 201, e);
      }
      const i = docs.findIndex((d) => d.id === parts[1]);
      if (i < 0) return apiError(res, 404, "notFound", "no such macro");
      if (req.method === "GET") return json(res, 200, docs[i]);
      if (req.method === "PUT") {
        docs[i] = { ...doc, sortKey: doc.sortKey || docs[i].sortKey, revision: `m-${(rev += 1)}` };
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
