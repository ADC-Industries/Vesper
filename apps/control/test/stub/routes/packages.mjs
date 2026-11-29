// Vesper packages and version history (see server.mjs's header for the interface), synthetic:
//
// - `POST /codex/packages` answers a made package (a playlist's or the collection's) with a
//   made-up manifest; `GET /codex/packages/{id}/file` a tiny zip-looking file.
// - `POST /codex/package-imports` (any body) answers a preview of a made-up playlist package
//   ("Sunday Morning", three songs, two media files); `GET …/{id}?collection=` compares it
//   (one song differs, one is there already); `POST …/{id}/apply` answers what was imported.
// - `GET /codex/history/{kind}/{id}` three earlier versions of any presentation; `POST …/restore`
//   answers a restore; `GET /codex/history/settings` the defaults.
// - `GET`, `PUT /codex/package-settings`: who may back up the Codex and import packages
//   (operators by default; a PUT changes them, `viewer` refused with 400).

const SOURCE = "7c1d2e3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f";
const SONGS = [
  ["0f1e2d3c-4b5a-4968-8776-655443322110", "Morning Has Come"],
  ["1f1e2d3c-4b5a-4968-8776-655443322111", "Rivers of Grace"],
  ["2f1e2d3c-4b5a-4968-8776-655443322112", "Lanterns"],
];

function manifest(kind) {
  const documents = [
    ...SONGS.map(([id, name]) => ({ kind: "presentation", id, name, path: `documents/presentation/${id}.json`, sha256: "a".repeat(64), size: 4200 })),
    { kind: "playlistNode", id: "3a3b3c3d-1111-4222-8333-944455566677", name: "Sunday Morning", path: "documents/playlistNode/x.json", sha256: "b".repeat(64), size: 900 },
    { kind: "library", id: "4a4b4c4d-1111-4222-8333-944455566677", name: "Songs", path: "documents/library/x.json", sha256: "c".repeat(64), size: 200 },
    { kind: "mediaAsset", id: "5a5b5c5d-1111-4222-8333-944455566677", name: "Sunrise loop", path: "documents/mediaAsset/x.json", sha256: "d".repeat(64), size: 600 },
    { kind: "mediaAsset", id: "6a6b6c6d-1111-4222-8333-944455566677", name: "Welcome slide", path: "documents/mediaAsset/y.json", sha256: "e".repeat(64), size: 600 },
  ];
  return {
    format: "vesper-package",
    version: 1,
    kind,
    createdAt: "2026-11-28T15:00:00Z",
    source: { id: SOURCE, name: "Main Campus", serverVersion: "0.9.0" },
    ...(kind === "playlist" ? { playlist: "3a3b3c3d-1111-4222-8333-944455566677", playlistName: "Sunday Morning" } : {}),
    documents,
    media: [
      { name: "Sunrise loop.mp4", path: `media/${"1".repeat(64)}/Sunrise loop.mp4`, sha256: "1".repeat(64), size: 48_200_000, assets: ["5a5b5c5d-1111-4222-8333-944455566677"] },
      { name: "Welcome.png", path: `media/${"2".repeat(64)}/Welcome.png`, sha256: "2".repeat(64), size: 1_900_000, assets: ["6a6b6c6d-1111-4222-8333-944455566677"] },
    ],
  };
}

function preview(id, collection) {
  const m = manifest("playlist");
  const items = m.documents.map((d, i) => ({
    kind: d.kind,
    id: d.id,
    name: d.name,
    comparison: !collection ? "new" : i === 0 ? "differs" : i === 1 ? "same" : "new",
  }));
  return { id, manifest: m, mediaBytes: 50_100_000, ...(collection ? { comparedWith: collection } : {}), items };
}

function versions(kind, id) {
  const by = { client: "Front-of-house laptop" };
  const at = (h) => new Date(Date.now() - h * 3_600_000).toISOString();
  return {
    collection: SOURCE,
    kind,
    id,
    current: "rev-now",
    versions: [
      { id: "1795868400000", savedAt: at(2), revision: "rev-3", name: "Morning Has Come", size: 18_400, replacedBy: by },
      { id: "1795782000000", savedAt: at(26), revision: "rev-2", name: "Morning Has Come", size: 17_900, replacedBy: { client: "server machine" } },
      { id: "1795350000000", savedAt: at(150), revision: "rev-1", name: "Morning Has Come (draft)", size: 12_100, replacedBy: by },
    ],
    settings: { keep: 20, maxAgeDays: 90, minIntervalMinutes: 10 },
  };
}

export default function packagesRoutes(ctx) {
  const { json } = ctx;
  let seq = 0;
  let rules = { backup: "operator", import: "operator" };
  const body = (req, done) => {
    let b = "";
    req.on("data", (d) => (b += d));
    req.on("end", () => {
      try {
        done(b ? JSON.parse(b) : {});
      } catch {
        done({});
      }
    });
  };

  return function handle(req, res, { path, parts, query }) {
    const m = req.method;
    if (path === "/codex/package-settings" && m === "GET") return json(res, 200, rules), true;
    if (path === "/codex/package-settings" && m === "PUT") {
      body(req, (b) => {
        for (const f of ["backup", "import"]) {
          if (b[f] !== undefined && b[f] !== "operator" && b[f] !== "admin") return json(res, 400, { error: { code: "badRequest", message: `${f} is operator or admin`, field: f } });
        }
        rules = { ...rules, ...(b.backup ? { backup: b.backup } : {}), ...(b.import ? { import: b.import } : {}) };
        json(res, 200, rules);
      });
      return true;
    }
    if (path === "/codex/packages" && m === "POST") {
      body(req, (b) => {
        const kind = b.playlist ? "playlist" : "collection";
        seq += 1;
        json(res, 201, {
          id: `00000000-0000-4000-8000-00000000000${seq % 10}`,
          fileName: kind === "playlist" ? "Sunday Morning 2026-11-28.vesperplaylist" : "Main Campus 2026-11-28.vespercollection",
          size: 50_400_000,
          manifest: manifest(kind),
        });
      });
      return true;
    }
    if (parts[0] === "codex" && parts[1] === "packages" && parts[3] === "file" && m === "GET") {
      res.writeHead(200, { "Content-Type": "application/zip" });
      res.end("PK");
      return true;
    }
    if (path === "/codex/package-imports" && m === "POST") {
      req.on("data", () => {});
      req.on("end", () => json(res, 201, preview("9f9e9d9c-1111-4222-8333-944455566677", null)));
      return true;
    }
    if (parts[0] === "codex" && parts[1] === "package-imports" && parts[2]) {
      if (parts[3] === "apply" && m === "POST") {
        body(req, (b) =>
          json(res, 200, {
            collection: b.collection ?? "8e8d8c8b-1111-4222-8333-944455566677",
            created: !b.collection,
            added: 6,
            replaced: b.replace ? 1 : 0,
            same: b.collection ? 1 : 0,
            kept: b.collection && !b.replace ? 1 : 0,
            media: 2,
            skipped: [],
          }),
        );
        return true;
      }
      if (m === "GET") {
        json(res, 200, preview(parts[2], query.get?.("collection") ?? null));
        return true;
      }
      if (m === "DELETE") {
        res.writeHead(204);
        res.end();
        return true;
      }
    }
    if (parts[0] === "codex" && parts[1] === "history") {
      if (parts[2] === "settings") {
        json(res, 200, { keep: 20, maxAgeDays: 90, minIntervalMinutes: 10 });
        return true;
      }
      if (parts.length === 4 && m === "GET") {
        json(res, 200, versions(parts[2], parts[3]));
        return true;
      }
      if (parts[5] === "restore" && m === "POST") {
        json(res, 200, { collection: SOURCE, kind: parts[2], id: parts[3], revision: "rev-restored", kept: String(Date.now()) });
        return true;
      }
    }
    return false;
  };
}
