// The media of a playlist's items on their way to the server: all here by default, or, after
// `POST /__stub/arrivals {on: true}`, as in the first minutes after a restore (some here, one on
// its way, the rest waiting).
export default function arrivalsRoutes({ fx, json, push }) {
  let on = false;
  const media = (id) => {
    const items = (fx.get(`playlists__${id}`)?.items ?? []).filter((i) => i.kind.type === "media" || i.kind.type === "presentation");
    return {
      items: items.map((i, n) => {
        const files = 1 + (n % 3);
        const at = !on || n < 2 ? "here" : n === 2 || n === 4 ? "arriving" : n === 5 ? "missing" : "waiting";
        const here = at === "here" ? files : at === "arriving" ? files - 1 : 0;
        return { id: i.id, state: at, files, here, missing: at === "missing" ? files : 0, progress: at === "arriving" ? (here + 0.4) / files : here / files };
      }),
    };
  };
  return (req, res, { path }) => {
    const m = /^\/playlists\/([^/]+)\/media(\/first)?$/.exec(path);
    if (m) return json(res, 200, media(m[1])), true;
    if (path !== "/__stub/arrivals" || req.method !== "POST") return false;
    let b = "";
    req.on("data", (d) => (b += d));
    req.on("end", () => {
      on = !!JSON.parse(b || "{}").on;
      push({ type: "codexChanged", parts: ["media"] });
      json(res, 200, {});
    });
    return true;
  };
}
