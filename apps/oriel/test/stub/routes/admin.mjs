// The server machine's stub routes, for Vesper Site Manager (see server.mjs's header for the interface): the site
// server's own machine as its Vesper Launcher reports it (`GET /server-machine`, the "Booth A"
// machine of routes/updates.mjs), its actions (`POST /server-machine/actions`: uninstalling the
// Vesper server only from the server machine itself, `{"local": true}` in routes/site.mjs), and
// this Vesper's details (`GET /server/details`), its outputs (`GET /outputs/status`), its
// machine (`GET /server/machine`) and the logs (`GET /server/log`, `GET /server-machine/log`).
// Names and addresses are made up (documentation ranges).
//
// Stub control (not part of the API): `POST /api/v1/__stub/admin` with
//   {"reset": true}           everything as at start
//   {"reachable": false}      the machine's Launcher doesn't answer
//   {"crashed": true}         the sound desk's program crashed

import { stubSite } from "./site.mjs";

const GiB = 2 ** 30;

function initial() {
  return {
    reachable: true,
    products: [
      { product: "vesper", name: "Vesper", version: "0.1.0", state: "running", restarts: 0 },
      { product: "vesper-idn-node", name: "IDN Node", version: "0.1.0", state: "running", restarts: 1 },
      { product: "vesper-oriel", name: "Vesper Oriel", version: "0.1.0", state: "installed", restarts: 0 },
      { product: "vesper-launcher", name: "Vesper Launcher", version: "0.1.0", state: "running", restarts: 0 },
    ],
  };
}
let st = initial();

const report = () => ({
  machineId: "m-booth",
  machineName: "Booth A",
  launcherVersion: "0.1.0",
  platform: "linux-x86_64",
  roles: ["presentation", "siteManager"],
  products: st.products,
  health: { cpus: 16, cpuPercent: 14, memoryTotal: 32 * GiB, memoryAvailable: 19.5 * GiB, diskTotal: 476 * GiB, diskFree: 312 * GiB, gpus: ["Example GPU 4070"] },
});
const outputs = () => [
  {
    binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a01",
    name: "Main Projector",
    screen: "3d4a5b6c-0000-4000-8000-000000000001",
    screenName: "Audience",
    screenEnabled: true,
    transport: "display",
    enabled: true,
    live: { name: "Main Projector", kind: "display", origin: "binding", binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a01", width: 1920, height: 1080, frameRate: { num: 60000, den: 1001 }, delayFrames: 0, status: "ok", detail: null, framesSent: 1843021, framesDropped: 12, errors: 0, embedAudio: false, audioDb: 0, audioMuted: false },
  },
  {
    binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a02",
    name: "Stream Feed",
    screen: "3d4a5b6c-0000-4000-8000-000000000001",
    screenName: "Audience",
    screenEnabled: true,
    transport: "idn",
    enabled: true,
    live: { name: "Stream Feed", kind: "idn", origin: "binding", binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a02", width: 1920, height: 1080, frameRate: { num: 30, den: 1 }, delayFrames: 2, status: "ok", detail: null, framesSent: 921500, framesDropped: 0, errors: 0, embedAudio: true, audioDb: 0, audioMuted: false },
  },
  {
    binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a03",
    name: "Stage Monitor",
    screen: "3d4a5b6c-0000-4000-8000-000000000002",
    screenName: "Stage",
    screenEnabled: true,
    transport: "window",
    enabled: true,
    live: { name: "Stage Monitor", kind: "display", origin: "binding", binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a03", width: 1280, height: 720, frameRate: { num: 30, den: 1 }, delayFrames: 0, status: "unavailable", detail: "The display \"HDMI-2\" isn't connected", framesSent: 0, framesDropped: 0, errors: 0, embedAudio: false, audioDb: 0, audioMuted: false },
  },
  { binding: "7a1e0c52-3d0b-4c39-9f11-2f6a1b9e0a04", name: "Lobby TV", screen: "3d4a5b6c-0000-4000-8000-000000000001", screenName: "Audience", screenEnabled: true, transport: "idn", enabled: false, live: null },
];

const machine = () => ({
  gpu: { name: "Example GPU 4070", backend: "Vulkan", deviceType: "DiscreteGpu", driver: "Example driver 565.57", software: false, vramTotal: 12 * GiB, vramUsed: 1.6 * GiB, videoDecoder: "VA-API", softwareDecode: false },
  network: {
    mdns: true,
    interfaces: [
      { name: "enp5s0", up: true, loopback: false, ipv4: ["192.0.2.10"], ipv6: ["2001:db8::10", "fe80::1a2b:3c4d:5e6f:7a8b"], mdns: true },
      { name: "wlp4s0", up: false, loopback: false, ipv4: [], ipv6: ["fe80::9c8b:7a6f:5e4d:3c2b"], mdns: false },
      { name: "lo", up: true, loopback: true, ipv4: ["127.0.0.1"], ipv6: ["::1"], mdns: false },
    ],
    ports: [
      { port: 5555, what: "api", address: "0.0.0.0" },
      { port: 5959, what: "siteDiscovery", address: "0.0.0.0" },
      { port: 5960, what: "siteManager", address: "0.0.0.0" },
      { port: 5556, what: "launcher", address: "127.0.0.1" },
    ],
  },
  volumes: [
    { mount: "/", filesystem: "ext4", total: 476 * GiB, available: 312 * GiB, folders: [{ what: "data", path: "/var/lib/vesper" }, { what: "codex", path: "/var/lib/vesper/codex" }] },
    { mount: "/srv/media", filesystem: "xfs", total: 1863 * GiB, available: 151 * GiB, folders: [{ what: "mediaLibrary", path: "/srv/media/codex-library" }] },
  ],
});

const LOG_LINES = [
  "INFO vesper: Vesper 0.1.0 starting (data /var/lib/vesper)",
  "INFO media: GPU decoding (VA-API) of h264, hevc, av1",
  "INFO render: using adapter Example GPU 4070 (Vulkan, DiscreteGpu)",
  "INFO vesper_server: renderer ready",
  "INFO vesper_server: control API listening on http://0.0.0.0:5555/api/v1/",
  "INFO vesper_server: advertising Booth A._vesper._tcp.local. over mDNS",
  "INFO vesper_site: site \"Example Site\" running (discovery 5959, Site Manager 5960)",
  "WARN vesper_server::outputs: output \"Stage Monitor\": the display \"HDMI-2\" isn't connected",
  "INFO vesper_server::codex: collection \"Main\" loaded: 412 presentations, 38 playlists",
  "INFO vesper_server::ws: Oriel – Booth PC connected",
];
const LAUNCHER_LINES = [
  "INFO vesper_launcher: Vesper Launcher 0.1.0 (state /var/lib/vesper-launcher)",
  "INFO vesper_launcher::api: local API on http://127.0.0.1:5556",
  "INFO vesper_launcher::launcher: vesper: running (vesper.service)",
  "INFO vesper_launcher::launcher: vesper-idn-node: running",
  "INFO vesper_launcher::channel: the site's channel has nothing newer",
  "WARN vesper_launcher::health: disk /srv/media: 8 % free",
  "INFO vesper_launcher::channel: report sent to the site's server",
];
const logText = (kind) =>
  (kind === "launcher" ? LAUNCHER_LINES : LOG_LINES).map((l, i) => `2026-12-02T09:${String(10 + i).padStart(2, "0")}:0${i % 10}.${String(100 + i * 37).slice(0, 3)}Z ${l}`).join("\n") + "\n";

const status = () => (st.reachable ? { reachable: true, launcher: report() } : { reachable: false, problem: "Couldn't reach the Vesper Launcher at 127.0.0.1:5556 (connection refused)" });

export default function adminRoutes(ctx) {
  const { json, apiError } = ctx;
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
  const isAdmin = (req) => {
    const s = stubSite();
    if (s.local || s.access === "open") return true;
    return s.access === "operatorPcs" && s.sessions.has(String(req.headers["x-vesper-session"] ?? ""));
  };

  return function handle(req, res, { path }) {
    const m = req.method;
    if (path === "/__stub/admin" && m === "POST") {
      readBody(req, (b) => {
        if (b.reset) st = initial();
        if (b.crashed !== undefined) st.crashed = b.crashed;
        if (b.reachable !== undefined) st.reachable = b.reachable;
        json(res, 200, { ok: true });
      });
      return true;
    }
    if (path === "/server/details" && m === "GET") {
      return json(res, 200, { name: "Booth A", version: "0.1.0", os: "Ubuntu 24.04", cpu: "Example CPU 8-Core", cpus: 16, gpu: "Example GPU 4070", uptimeSeconds: 3 * 86400 + 4 * 3600, products: ["vesper", "vesper-idn-node"] }), true;
    }
    // The server's programs, Cantor on and Transept off; `{"crashed": true}`: the desk is down.
    if (path === "/server/programs" && m === "GET") {
      const since = new Date(Date.now() - 3 * 86400e3).toISOString();
      const one = (role) => ({ role, state: "running", since, pid: 4000, restarts: 0 });
      const desk = st.crashed ? { role: "desk", state: "down", since: new Date().toISOString(), restarts: 1, ended: { at: new Date().toISOString(), why: "ended by signal 11 (crashed)" } } : one("desk");
      return json(res, 200, [one("node"), desk, one("display"), one("switcher"), one("control")]), true;
    }
    if (path === "/cantor" && m === "GET")
      return json(res, 200, { status: { enabled: true, running: !st.crashed, problem: st.crashed ? "the sound desk's program stopped" : undefined }, desk: null }), true;
    if (path === "/transept" && m === "GET") return json(res, 200, { enabled: false, running: false }), true;
    if (path === "/outputs/status" && m === "GET") return json(res, 200, outputs()), true;
    if (path === "/server/machine" && m === "GET") {
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first."), true;
      return json(res, 200, machine()), true;
    }
    if (path === "/server/log" && m === "GET") {
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first."), true;
      const text = logText("server");
      return json(res, 200, { text, truncated: false, size: text.length, source: "memory" }), true;
    }
    if (path === "/server-machine/log" && m === "GET") {
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first."), true;
      if (!st.reachable) return apiError(res, 503, "unavailable", "the Vesper Launcher on the server machine doesn't answer"), true;
      const text = logText("launcher");
      return json(res, 200, { text, truncated: true, size: 2 * 1024 * 1024, source: "file", path: "/var/lib/vesper-launcher/logs/launcher.log" }), true;
    }
    if (path === "/server-machine" && m === "GET") {
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first."), true;
      return json(res, 200, status()), true;
    }
    if (path === "/server-machine/actions" && m === "POST") {
      readBody(req, (a) => {
        if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first.");
        if (!st.reachable) return apiError(res, 503, "unavailable", "The server machine's Launcher doesn't answer");
        const p = st.products.find((x) => x.product === a.product);
        if (a.type === "uninstall" && a.product === "vesper" && !stubSite().local) return apiError(res, 403, "forbidden", "Uninstalling the Vesper server is only possible on the server machine");
        if (!p && a.type !== "install") return apiError(res, 404, "notFound", `No product ${a.product}`);
        if (a.type === "restart") {
          if (p.state === "installed") return apiError(res, 409, "conflict", `${p.name} isn't a service`);
          p.restarts += 1;
        }
        if (a.type === "update") p.state = "updating";
        if (a.type === "uninstall") st.products = st.products.filter((x) => x !== p);
        json(res, 202, status());
      });
      return true;
    }
    return false;
  };
}
