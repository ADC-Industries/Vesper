// The web admin panel's stub routes (see server.mjs's header for the interface): the site
// server's own machine as its Vesper Launcher reports it (`GET /server-machine`, the "Booth A"
// machine of routes/updates.mjs), its actions (`POST /server-machine/actions`: uninstalling the
// Vesper server only from the server machine itself, `{"local": true}` in routes/site.mjs), and
// this Vesper's details (`GET /server/details`). Names are made up.
//
// Stub control (not part of the API): `POST /api/v1/__stub/admin` with
//   {"reset": true}           everything as at start
//   {"reachable": false}      the machine's Launcher doesn't answer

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
        if (b.reachable !== undefined) st.reachable = b.reachable;
        json(res, 200, { ok: true });
      });
      return true;
    }
    if (path === "/server/details" && m === "GET") {
      return json(res, 200, { name: "Booth A", version: "0.1.0", os: "Ubuntu 24.04", cpu: "Example CPU 8-Core", cpus: 16, gpu: "Example GPU 4070", uptimeSeconds: 3 * 86400 + 4 * 3600, products: ["vesper", "vesper-idn-node"] }), true;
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
