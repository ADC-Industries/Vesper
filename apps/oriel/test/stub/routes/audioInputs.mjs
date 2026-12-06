// Audio inputs: `/audio-inputs` CRUD in memory and `GET /audio-input-devices` (made-up devices),
// the inputs' state in `state.audio.inputs` (one running, one whose device is missing), the
// `audioInput` command and the inputs' fader (`setVolume` / `setMute` with `audioInputs`), and
// meters for the running ones (`state.inputLevels`, sent with server.mjs's `audioLevels`).

const DEVICES = [
  { name: "default", description: "System default" },
  { name: "hw:CARD=USB,DEV=0", description: "USB Audio Interface", channels: 2, default: true },
  { name: "hw:CARD=Desk,DEV=0", description: "Mixing desk (USB, 16 in)", channels: 16 },
  { name: "pipewire", description: "PipeWire Sound Server", channels: 2 },
];

const INPUTS = [
  {
    id: "a1d10000-0000-4000-8000-0000000000a1",
    name: "Pulpit mic",
    sortKey: "a",
    mode: "on",
    audio: { volumeDb: -3, channels: [{ source: 0, dest: 0 }, { source: 0, dest: 1 }] },
    source: { type: "device", name: "hw:CARD=USB,DEV=0" },
  },
  {
    id: "a1d10000-0000-4000-8000-0000000000a2",
    name: "Band feed",
    sortKey: "b",
    mode: "autoOn",
    audio: { channels: [{ source: 2, dest: 0 }, { source: 3, dest: 1 }] },
    source: { type: "device", name: "hw:CARD=Desk,DEV=0" },
  },
];

export default function audioInputsRoutes({ json, state, push, bump, apiError }) {
  let rev = 1;
  state.audioInputs = INPUTS.map((v) => ({ schemaVersion: 2, revision: `stub-ai-${rev++}`, ...structuredClone(v) }));
  const live = new Map([[INPUTS[0].id, { on: true }]]);
  const deviceOf = (v) => {
    const d = v.source?.name;
    if (!d) return { device: "unbound" };
    if (d === "hw:CARD=Desk,DEV=0") return { device: "missing", detail: "hw:CARD=Desk,DEV=0 (no such device: unplugged?)" };
    return { device: "running" };
  };
  const refresh = () => {
    const a = state.state.audio;
    if (!a) return;
    a.layers.audioInputs ??= { db: 0, muted: false };
    a.inputs = state.audioInputs.map((v) => ({ id: v.id, on: !!live.get(v.id)?.on, levelDb: live.get(v.id)?.levelDb ?? v.audio?.volumeDb ?? 0, ...deviceOf(v) }));
  };
  refresh();
  state.inputLevels = (t) =>
    state.audioInputs.filter((v) => deviceOf(v).device === "running").map((v, i) => ({ id: v.id, levels: [Math.round(-14 + 5 * Math.sin(t * (1.7 + i))), -60] }));
  (state.commandHooks ??= []).push((c) => {
    if (c.type === "audioInput") {
      const l = live.get(c.input) ?? {};
      if ("on" in c) l.on = !!c.on;
      if ("levelDb" in c) l.levelDb = c.levelDb;
      live.set(c.input, l);
      refresh();
      return true;
    }
    if ((c.type === "setVolume" || c.type === "setMute") && c.target === "audioInputs") {
      const f = (state.state.audio.layers.audioInputs ??= { db: 0, muted: false });
      if (c.type === "setVolume") f.db = c.db;
      else f.muted = !!c.muted;
      return true;
    }
    if (c.type === "clearAll" || (c.type === "clearLayer" && c.layer === "audio")) {
      live.clear();
      refresh();
    }
    return false;
  });
  const changed = (id, change) => push({ type: "documentChanged", kind: "audioInput", id, change });
  const readBody = (req, fn) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      let v = {};
      try {
        v = body ? JSON.parse(body) : {};
      } catch {
        /* empty */
      }
      fn(v);
    });
  };
  const after = (res, status, body) => {
    refresh();
    bump();
    json(res, status, body);
  };

  return (req, res, { path }) => {
    if (path === "/audio-input-devices" && req.method === "GET") {
      json(res, 200, DEVICES);
      return true;
    }
    if (!path.startsWith("/audio-inputs")) return false;
    const list = state.audioInputs;
    if (path === "/audio-inputs" && req.method === "GET") {
      json(res, 200, list);
      return true;
    }
    if (path === "/audio-inputs" && req.method === "POST") {
      readBody(req, (b) => {
        let n = 1;
        while (list.some((v) => v.name === `Microphone ${n}`)) n++;
        const v = { schemaVersion: 2, revision: `stub-ai-${rev++}`, id: crypto.randomUUID(), sortKey: `z${rev}`, ...b, name: (b.name ?? "").trim() || `Microphone ${n}` };
        if (!v.source) delete v.source;
        list.push(v);
        changed(v.id, "added");
        after(res, 201, v);
      });
      return true;
    }
    const m = /^\/audio-inputs\/([^/]+)$/.exec(path);
    if (!m) return false;
    const i = list.findIndex((v) => v.id === m[1]);
    if (i < 0) {
      apiError(res, 404, "notFound", `audio input ${m[1]} not found`);
      return true;
    }
    if (req.method === "GET") json(res, 200, list[i]);
    else if (req.method === "DELETE") {
      list.splice(i, 1);
      live.delete(m[1]);
      changed(m[1], "removed");
      refresh();
      bump();
      res.writeHead(204, { "Access-Control-Allow-Origin": "*" });
      res.end();
    } else if (req.method === "PUT") {
      readBody(req, (b) => {
        const v = { ...b, schemaVersion: 2, id: m[1], revision: `stub-ai-${rev++}` };
        if (!v.source) delete v.source;
        list[i] = v;
        changed(v.id, "changed");
        after(res, 200, v);
      });
    } else return false;
    return true;
  };
}
