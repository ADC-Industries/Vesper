// The services of the site's Vesper servers (see server.mjs's header for the interface): this
// server's (`/server/services`, the same as its device "fp-booth") and Chapel Box's
// (`/site/devices/{fingerprint}/services`), with their switches and Restart (admins). One in use
// is refused with `409 liveShow` until it is sent with `confirm: true`. Synthetic data.
//
// Stub control (not part of the API): `POST /api/v1/__stub/services` with
//   {"reset": true}                          everything as at start
//   {"away": "fp-chapel"}                    that server is out of reach (null: none is)
//   {"set": {"fingerprint", "id", …}}        changes a service (also `servicesChanged`, this server's)
//   {"comes": {"fingerprint", "id", "text"}} somebody uses the service from the next change on,
//                                            before the list says so

import { stubSite } from "./site.mjs";

const OWN = "fp-booth";
/** What Cantor's end means while nothing records. */
const DESK_FREE = "The room has no sound from this desk, nor the in-ear mixes.";

/** A server's services at start; the Launcher's shots use them too (apps/launcher-tray). */
export function stubServices() {
  const on = { enabled: true, state: "running", uses: [], restarts: 0 };
  return [
    { ...on, id: "screens", name: "Screens", about: "Slides, videos and outputs", uses: [{ kind: "live", text: "A slide of “Morning Lantern” is on the screens" }, { kind: "app", text: "Oriel on Booth PC" }], offMeans: "The screens go dark and their sound stops." },
    { ...on, id: "cantor", name: "Cantor", about: "Sound desk and in-ear mixes", uses: [{ kind: "app", text: "Cantor | Live on Sound PC" }, { kind: "recording", text: "Recording “Sunday morning” for 42 minutes" }], offMeans: "The recording is finished and saved, and the room has no sound from this desk, nor the in-ear mixes." },
    { ...on, id: "transept", name: "Transept", about: "Livestream switcher", enabled: false, state: "off", offMeans: "The livestream has no picture from this switcher." },
    { ...on, id: "codex", name: "Codex", about: "This server's own library", locked: "This is the site's server: the site's library is here", uses: [{ kind: "machine", text: "Chapel Box shows this library" }], offMeans: "This server shows the site's library; its own is kept, and comes back when this is turned on again." },
    { ...on, id: "core", name: "Core", about: "The apps' connection, the site and the network", locked: "The core always runs: the apps and the site need it", offMeans: "The apps lose their connection to this server for a moment." },
  ];
}

function initial() {
  const booth = stubServices();
  const chapel = stubServices().map((s) => ({ ...s, uses: [], ...(s.id === "codex" ? { locked: undefined } : {}), ...(s.id === "cantor" ? { offMeans: DESK_FREE } : {}) }));
  Object.assign(chapel[1], { state: "down", restarts: 2, problem: "The sound card “Example Audio 32” isn't connected" });
  Object.assign(chapel[2], { enabled: true, state: "running" });
  return { away: null, comes: null, servers: { [OWN]: { name: "Booth A", services: booth }, "fp-chapel": { name: "Chapel Box", services: chapel } } };
}
let st = initial();

export default function servicesRoutes(ctx) {
  const { json, apiError } = ctx;
  const readBody = (req, fn) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => fn(body ? JSON.parse(body) : {}));
  };
  const isAdmin = (req) => {
    const s = stubSite();
    if (s.local || s.access === "open") return true;
    return s.access === "operatorPcs" && s.sessions.has(String(req.headers["x-vesper-session"] ?? ""));
  };
  const answer = (fp) => {
    const away = st.away === fp;
    return { server: st.servers[fp].name, reachable: !away, at: new Date(Date.now() - (away ? 95 * 60_000 : 0)).toISOString(), services: st.servers[fp].services };
  };
  const tell = (fp) => fp === OWN && ctx.push({ type: "servicesChanged", services: answer(OWN) });

  return function handle(req, res, { path, parts }) {
    const m = req.method;
    if (path === "/__stub/services" && m === "POST") {
      readBody(req, (b) => {
        if (b.reset) st = initial();
        if ("away" in b) st.away = b.away;
        if ("comes" in b) st.comes = b.comes;
        if (b.set) {
          const { fingerprint = OWN, id, ...change } = b.set;
          Object.assign(st.servers[fingerprint].services.find((s) => s.id === id), change);
          tell(fingerprint);
        }
        json(res, 200, { ok: true });
      });
      return true;
    }
    const own = parts[0] === "server" && parts[1] === "services";
    if (!own && !(parts[0] === "site" && parts[1] === "devices" && parts[3] === "services")) return false;
    const fp = own ? OWN : parts[2];
    const [id, restart] = parts.slice(own ? 2 : 4);
    if (!st.servers[fp]) return apiError(res, 404, "notFound", "Not a Vesper server"), true;
    if (!id && m === "GET") return json(res, 200, answer(fp)), true;
    const s = st.servers[fp].services.find((x) => x.id === id);
    if (!s || !(restart === "restart" ? m === "POST" : m === "PUT")) return apiError(res, 404, "notFound", "No such service"), true;
    readBody(req, (b) => {
      if (!isAdmin(req)) return apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first.");
      if (st.away === fp) return apiError(res, 503, "unavailable", `${st.servers[fp].name} can't be reached`);
      if (!restart && s.locked) return apiError(res, 409, "conflict", s.locked);
      if (st.comes?.fingerprint === fp && st.comes.id === id) {
        s.uses = [{ kind: "app", text: st.comes.text }, ...s.uses];
        st.comes = null;
      }
      if (s.uses.length && !b.confirm && (restart || !b.enabled)) return json(res, 409, { error: { code: "liveShow", message: `${s.name} is in use`, live: s.uses.map((u) => u.text) } });
      if (restart && s.id === "codex") return apiError(res, 409, "conflict", "The library is part of the core: restart Core instead");
      if (!restart && s.id === "cantor") s.offMeans = DESK_FREE;
      if (!restart) Object.assign(s, { enabled: b.enabled, state: b.enabled ? "running" : "off", uses: b.enabled ? s.uses : [], restarts: 0, problem: undefined });
      setTimeout(() => {
        json(res, 200, answer(fp));
        tell(fp);
      }, 300);
    });
    return true;
  };
}

/** One service's switch in an app's own stub (Cantor's, Transept's): `GET /server/services` and
 *  `PUT /server/services/{id}`; `has()`: `{admin, enabled, uses}` now, `set(enabled)`. */
export function ownServiceRoute(ctx, req, res, path, id, has, set) {
  if (path !== "/server/services" && path !== `/server/services/${id}`) return false;
  const answer = () => {
    const { enabled, uses } = has();
    const services = stubServices().map((s) => (s.id === id ? { ...s, enabled, state: enabled ? "running" : "off", uses: enabled ? (uses ?? s.uses) : [] } : s));
    return { server: "Booth A", reachable: true, at: new Date().toISOString(), services };
  };
  if (req.method === "GET") return ctx.json(res, 200, answer()), true;
  let body = "";
  req.on("data", (d) => (body += d));
  req.on("end", () => {
    const b = JSON.parse(body || "{}");
    const live = answer().services.find((s) => s.id === id).uses.map((u) => u.text);
    if (!has().admin) return ctx.apiError(res, 403, "forbidden", "The services are for the site's admins");
    if (!b.enabled && live.length && !b.confirm) return ctx.json(res, 409, { error: { code: "liveShow", message: `${id} is in use`, live } });
    set(!!b.enabled);
    ctx.json(res, 200, answer());
  });
  return true;
}
