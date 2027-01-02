// What is wrong on the site's Vesper servers (see server.mjs's header for the interface): this
// server's list (`/server/faults`, the same as its device "fp-booth"), with nothing in it, and
// Chapel Box's (`/site/devices/{fingerprint}/faults`): an error, a warning, and a program that
// crashed and runs again. The devices list has their counts (`countsOf`, routes/site.mjs).
// Synthetic data.
//
// Stub control (not part of the API): `POST /api/v1/__stub/faults` with
//   {"reset": true}                                     everything as at start
//   {"refuse": {"fingerprint", "status"}}               that server's list is refused: 501 (its
//                                                       Vesper is too old) or 503 (null: none is)
//   {"set": {"fingerprint", "faults"?, "programs"?}}    what is wrong there now

const OWN = "fp-booth";

function initial() {
  const at = (min) => new Date(Date.now() - min * 60_000).toISOString();
  return {
    refuse: null,
    lists: {
      [OWN]: { faults: [], programs: [] },
      "fp-chapel": {
        faults: [
          { key: "Sound desk:error:card_gone", program: "Sound desk", level: "error", text: "The sound card “Example Audio 32” isn't connected", since: at(95) },
          { key: "IDN connection:warning:clock_unlocked", program: "IDN connection", level: "warning", text: "The clock isn't in step with the site", since: at(12) },
        ],
        programs: [{ name: "Livestream switcher", restarts: 4, crashes: 3, windowSecs: 3600, lastCrash: { at: at(8), why: "ended by signal 11 (crashed)" } }],
      },
    },
  };
}
let st = initial();

/** `SiteDevice.faults` of a device, without those acknowledged (`acked`: their keys; undefined:
 *  not a Vesper server, or it can't say). */
export function countsOf(fp, acked) {
  const l = st.lists[fp];
  if (!l || st.refuse?.fingerprint === fp) return undefined;
  const of = (level) => l.faults.filter((f) => f.level === level && !acked.has(`fault:${fp}:${f.key}`)).length;
  return { errors: of("error"), warnings: of("warning") };
}

export default function faultsRoutes(ctx) {
  const { json, apiError } = ctx;
  return function handle(req, res, { path, parts }) {
    if (path === "/__stub/faults" && req.method === "POST") {
      let body = "";
      req.on("data", (d) => (body += d));
      req.on("end", () => {
        const b = JSON.parse(body || "{}");
        if (b.reset) st = initial();
        if ("refuse" in b) st.refuse = b.refuse;
        if (b.set) {
          const { fingerprint = OWN, ...change } = b.set;
          Object.assign(st.lists[fingerprint], change);
        }
        ctx.push({ type: "siteChanged", parts: ["devices"] });
        json(res, 200, { ok: true });
      });
      return true;
    }
    const own = path === "/server/faults";
    if (req.method !== "GET" || !(own || (parts[0] === "site" && parts[1] === "devices" && parts[3] === "faults"))) return false;
    const fp = own ? OWN : parts[2];
    if (!st.lists[fp]) return apiError(res, 404, "notFound", "Not a Vesper server"), true;
    if (st.refuse?.fingerprint === fp) {
      const old = st.refuse.status === 501;
      return apiError(res, st.refuse.status, old ? "notImplemented" : "unavailable", old ? "that server's Vesper is too old for this: update it" : "that server can't be reached now"), true;
    }
    return json(res, 200, st.lists[fp]), true;
  };
}
