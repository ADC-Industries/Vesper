// Preview copies (crates/protocol/README.md, "Preview copies"), for the Library's video and
// Settings ▸ Media: `GET`/`PUT /codex/previews` (the setting, the maker's state, the copies'
// space) and `HEAD`/`GET /codex/library/{id}/preview` (every library video of the stub has a copy
// but those named in `previewStub.without`; the bytes are a placeholder, never played in shots).
// `previewStub.missing` makes the maker wait for FFmpeg's ffmpeg. Named to sort before
// `library.mjs`, whose routes answer other `/codex/library/…` requests.

import { stubCodex } from "./library.mjs";

export const previewStub = { missing: false, without: new Set(["Ocean Shimmer"]) };

const body = (req) =>
  new Promise((resolve) => {
    let b = "";
    req.on("data", (d) => (b += d));
    req.on("end", () => {
      try {
        resolve(JSON.parse(b || "{}"));
      } catch {
        resolve({});
      }
    });
  });

/** The stub's library video with item id `id`, if any. */
function videoItem(id) {
  const c = stubCodex();
  if (!c) return null;
  for (const content of Object.values(c.content))
    for (const m of content.media ?? []) {
      const loc = m.asset.location;
      if (loc?.type === "library" && loc.id === id && m.asset.kind === "video") return m;
    }
  return null;
}

export default function codexPreviewRoutes({ json, apiError }) {
  let on = true;
  const status = () => ({
    on,
    height: 540,
    kbps: 1500,
    maker: !on ? "off" : previewStub.missing ? "waiting" : "working",
    ...(on && previewStub.missing ? { error: "no ffmpeg in IDN's programs folder (/usr/lib/vesper/idn/bin) or on the PATH" } : {}),
    copies: 41,
    bytes: 1_270_000_000,
  });

  return (req, res, { path, parts }) => {
    const m = req.method;
    if (path === "/codex/previews" && m === "GET") return json(res, 200, status()), true;
    if (path === "/codex/previews" && m === "PUT") {
      void body(req).then((b) => {
        on = !!b.on;
        json(res, 200, status());
      });
      return true;
    }
    if (parts[0] === "codex" && parts[1] === "library" && parts[3] === "preview" && parts.length === 4 && (m === "GET" || m === "HEAD")) {
      const item = videoItem(decodeURIComponent(parts[2] ?? ""));
      const name = (item?.asset.name ?? "").replace(/\.[^.]+$/, "");
      if (!item || previewStub.without.has(name) || item.availability === "missing") return apiError(res, 404, "notFound", "no preview copy (yet)"), true;
      const bytes = Buffer.alloc(64);
      res.writeHead(206, { "Content-Type": "video/mp4", "Content-Range": `bytes 0-63/64`, "Content-Length": 64 });
      res.end(m === "HEAD" ? undefined : bytes);
      return true;
    }
    return false;
  };
}
