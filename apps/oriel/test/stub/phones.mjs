// The site's phones in the stub (used by routes/site.mjs: `/phones…`, protocol README "The
// site's phones"; Cantor | Live's own stub makes its pairings with it too). Seven phones and a
// tablet's browser with an in-ear pack: connected, paired but off, one with an end date, one
// without a mix, one waiting for its code, one whose code ran out, one archived. Synthetic names
// and models.
//
// `phonesPreset` (`POST /api/v1/__stub/site {"phones": …}`): "none", "start" (these), "deskOff" (the sound desk
// isn't running: no mixes known, nobody connected), {"paired": "<name>"} (that phone typed its
// code). At first, and after a reset: "none".

const DAY = 86_400_000;

/** A QR-looking picture for the shots (not a readable code). */
function fakeQr(text) {
  const n = 29;
  let seed = [...text].reduce((a, ch) => (a * 31 + ch.charCodeAt(0)) >>> 0, 7);
  const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) >>> 16) & 1;
  const finder = (x, y) => [[0, 0], [n - 7, 0], [0, n - 7]].some(([fx, fy]) => x >= fx && x < fx + 7 && y >= fy && y < fy + 7);
  const on = (x, y) => {
    for (const [fx, fy] of [[0, 0], [n - 7, 0], [0, n - 7]]) {
      if (x >= fx && x < fx + 7 && y >= fy && y < fy + 7) {
        const dx = x - fx, dy = y - fy;
        return dx === 0 || dx === 6 || dy === 0 || dy === 6 || (dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4);
      }
    }
    return !finder(x, y) && rnd() === 1;
  };
  let d = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (on(x, y)) d += `M${x + 4},${y + 4}h1v1h-1z`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n + 8} ${n + 8}" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="${d}" fill="#000"/></svg>`;
}

const CODE = "7KQ4M-X9PRT";
/** `PhonePairing` of `phone` (the code is always the same one). */
export function phonePairing(phone) {
  const code = CODE.replace("-", "");
  const link = phone.kind === "browser" ? `http://booth-a.local:51000/mix/#${code}` : `vesper-herald://pair?server=booth-a.local:51000&code=${code}`;
  return { phone, code: CODE, link, qrSvg: fakeQr(CODE), expiresMs: Date.now() + DAY };
}

const MIX = { drums: { mix: "drums", name: "Drums" }, keys: { mix: "keys", name: "Keys" } };
let phones = [];
let deskOff = false;
let next = 10;

const phone = (id, name, more = {}) => {
  const added = Date.now() - 12 * DAY;
  return { id, name, user: `phone:${id}`, kind: "phone", state: "active", createdMs: added, pairedMs: added + 60_000, onExpiry: "archive", connected: false, mixes: [], packs: [], ...more };
};

export function phonesPreset(p = "none") {
  if (p.paired) {
    const d = phones.find((x) => x.name === p.paired);
    if (d) Object.assign(d, { state: "active", pairedMs: Date.now(), lastSeenMs: Date.now(), codeExpiresMs: undefined, model: d.kind === "browser" ? "iPad · Safari" : "iOS 19 / iPhone 16", connected: true });
    return;
  }
  deskOff = p === "deskOff";
  const now = Date.now();
  phones =
    p === "none"
      ? []
      : [
          phone("p1", "Drums", { model: "Android 16 / Pixel 9", connected: true, lastSeenMs: now, mixes: [MIX.drums] }),
          phone("p2", "Keys", { model: "iOS 19 / iPhone 16", lastSeenMs: now - 3 * 3_600_000, mixes: [MIX.keys, MIX.drums] }),
          phone("p3", "Guest vocal", { model: "Android 15 / Galaxy S24", lastSeenMs: now - 2 * DAY, mixes: [MIX.keys], expiresMs: now + 9 * DAY, onExpiry: "delete" }),
          phone("p4", "Stage manager", { model: "Android 16 / Pixel 9", lastSeenMs: now - 40 * 60_000 }),
          phone("p5", "New singer", { state: "pending", pairedMs: undefined, codeExpiresMs: now + DAY }),
          phone("p6", "Spare phone", { state: "pending", pairedMs: undefined, codeExpiresMs: now - DAY }),
          phone("p8", "Bass tablet", { kind: "browser", model: "iPad · Safari", connected: true, lastSeenMs: now, packs: [{ bus: 3, name: "In-ear pack 3" }] }),
          phone("p7", "Sub guitar", { state: "archived", model: "iOS 18 / iPhone 13", lastSeenMs: now - 30 * DAY, mixes: [MIX.keys] }),
        ];
}
phonesPreset();

const view = (d) => (deskOff ? { ...d, connected: false, mixes: null, packs: null } : d);

/** `/phones…`: true when answered. `admin`: whoever asks is one. */
export function phonesRoute(req, res, path, { json, apiError, readBody, push, admin }) {
  const m = req.method;
  const changed = () => push({ type: "siteChanged", parts: ["phones"] });
  const refuse = () => (apiError(res, 403, "forbidden", "This PC isn't an admin: unlock admin with the admin password first."), true);
  if (path === "/phones" && m === "GET") return json(res, 200, phones.map(view).sort((a, b) => a.name.localeCompare(b.name))), true;
  if (path === "/phones" && m === "POST") {
    readBody(req, (b) => {
      const d = phone(`p${next++}`, b.name || `New ${b.kind ?? "phone"} ${phones.length + 1}`, { kind: b.kind ?? "phone", state: "pending", createdMs: Date.now(), pairedMs: undefined, codeExpiresMs: Date.now() + DAY });
      phones.push(d);
      changed();
      json(res, 200, phonePairing(view(d)));
    });
    return true;
  }
  const [, id, what] = /^\/phones\/([^/]+)(?:\/(archive|reactivate|code))?$/.exec(path) ?? [];
  const d = phones.find((x) => x.id === id);
  if (!d) return apiError(res, 404, "notFound", "no such phone"), true;
  if (what === "code" && m === "POST") {
    if (!admin && (d.state !== "pending" || d.pairedMs)) return refuse();
    Object.assign(d, { state: "pending", codeExpiresMs: Date.now() + DAY, connected: false });
    changed();
    return json(res, 200, phonePairing(view(d))), true;
  }
  if (!admin) return refuse();
  if (what === "archive" && m === "POST") Object.assign(d, { state: "archived", connected: false, codeExpiresMs: undefined });
  else if (what === "reactivate" && m === "POST") {
    if (!d.pairedMs) return apiError(res, 409, "conflict", `${d.name} isn't paired with a phone: give it a new pairing code`), true;
    d.state = "active";
  } else if (!what && m === "DELETE") {
    phones = phones.filter((x) => x !== d);
    changed();
    res.writeHead(204).end();
    return true;
  } else if (!what && m === "PATCH") {
    readBody(req, (b) => {
      if (b.name !== undefined) d.name = String(b.name).trim();
      if (b.expiresMs !== undefined) d.expiresMs = b.expiresMs ?? undefined;
      if (b.onExpiry) d.onExpiry = b.onExpiry;
      changed();
      json(res, 200, view(d));
    });
    return true;
  } else return false;
  changed();
  return json(res, 200, view(d)), true;
}
