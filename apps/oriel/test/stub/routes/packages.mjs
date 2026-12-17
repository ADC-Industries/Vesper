// Vesper packages and version history (see server.mjs's header for the interface), synthetic:
//
// - `POST /codex/packages` answers a made package (a playlist's or the collection's) with a
//   made-up manifest; `GET /codex/packages/{id}/file` a tiny zip-looking file.
// - `POST /codex/package-imports` (any body) answers a preview of a made-up playlist package
//   ("Sunday Morning", three songs, two media files); `GET …/{id}?collection=` classifies it
//   (a song and the playlist differ, one song is there already, one has a name used there);
//   `POST …/{id}/apply` answers what was imported by the decisions sent.
// - Send to: `POST /codex/media/have` (the first media file is there), `listOnly` packages;
//   `GET /server` asked at `localhost` (rather than 127.0.0.1) answers another server ("Hall
//   (stub)"), so Send to has a target that is online.
// - `GET /codex/history/{kind}/{id}` three earlier versions of any presentation; `POST …/restore`
//   answers a restore; `GET /codex/history/settings` the defaults.
// - `GET`, `PUT /codex/package-settings`: who may back up the Codex and import packages
//   (operators by default; a PUT changes them, `viewer` refused with 400).
// - Import ▸ ProPresenter Library… (the desktop shell's part stands in the shots): the upload
//   `PP_UPLOAD` previews as a re-import (changed in ProPresenter, edited here, changed on both
//   sides, deleted here, a name used here); `GET /codex/import-sources` says every collection
//   took a ProPresenter import before.
// - Several Codexes: `GET /codex/site` lists this server's Codex (the site's server), "Hall
//   (stub)" (a box showing its own, online at `localhost`) and "Chapel" (away, at a
//   documentation address); `GET /codex/collections/{id}/items` the three songs and the
//   playlist; `GET`, `PUT /codex/box-codex[/{fingerprint}]` the Chapel Box showing Hall's
//   Codex (any Codex of the site: `{codex}` a server ID).
// - Two-way sync: `POST /api/v1/__stub/sync {ownBox}` puts this server's Codex in the site as
//   a box's own (Hall then the site server's, so the Library offers sync); `GET`, `POST
//   /codex/sync-links`, `DELETE …/{id}`, `POST …/{id}/run` (a run that flags one conflict) and
//   `…/{id}/dismiss`.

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

const HALL = "a7b6c5d4-1111-4222-8333-944455566677";

/** The ProPresenter import's upload (scripts/shots/ppImport.mjs). */
const PP_UPLOAD = "5e5e5e5e-1111-4222-8333-944455566677";

function ppPreview(collection) {
  const p = (n, name, cls, extra = {}) => ({ kind: "presentation", id: `5e5e5e5e-1111-4222-8333-9444555666${String(n).padStart(2, "0")}`, name, ...(collection ? { class: cls, ...extra } : { class: "new" }) });
  const items = [
    p(1, "Paper Lanterns", "conflict", { defaultChoice: "keepExisting" }),
    p(2, "Quiet Harbour", "conflict", { defaultChoice: "keepExisting" }),
    p(3, "Morning Has Come", "updated"),
    p(4, "Rivers of Grace", "updated"),
    p(5, "Evening Hymn", "editedHere"),
    p(6, "Lanterns", "sameName", { existing: { id: "b1b2b3b4-1111-4222-8333-944455566677", name: "Lanterns" }, defaultChoice: "keepBoth" }),
    p(7, "Harvest Song", "deletedHere", { defaultChoice: "keepExisting" }),
    p(8, "Welcome Loop", "identical"),
    p(9, "Brand New Song", "new"),
  ];
  const m = manifest("collection");
  return {
    id: PP_UPLOAD,
    manifest: { ...m, source: { id: SOURCE, name: "Made-up Church" }, origin: { program: "proPresenter", library: "made-up", name: "Made-up Church" } },
    mediaBytes: 12_400_000,
    ...(collection ? { comparedWith: collection } : {}),
    items,
  };
}

function classOf(i, kind) {
  if (i === 0 || kind === "playlistNode") return { class: "conflict", defaultChoice: "keepExisting" };
  if (i === 1) return { class: "identical" };
  if (i === 2) return { class: "sameName", existing: { id: "b1b2b3b4-1111-4222-8333-944455566677", name: "Lanterns" }, defaultChoice: "keepBoth" };
  return { class: "new" };
}

function preview(id, collection) {
  const m = manifest("playlist");
  const items = m.documents.map((d, i) => ({
    kind: d.kind,
    id: d.id,
    name: d.name,
    ...(!collection ? { class: "new" } : classOf(i, d.kind)),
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
  let boxShows = HALL;
  let ownBox = false;
  let links = [];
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

  let linkLibrary = null;

  return function handle(req, res, { path, parts, query }) {
    const m = req.method;
    if (path === "/server" && m === "GET" && (req.headers.host ?? "").startsWith("localhost")) {
      return json(res, 200, { ...ctx.fx.get("server"), id: HALL, name: "Hall (stub)", siteId: undefined }), true;
    }
    if (path === "/codex/site" && m === "GET") {
      const self = ctx.fx.get("server");
      const local = `http://${(req.headers.host ?? "").replace(/^127\.0\.0\.1/, "localhost")}`;
      return (
        json(res, 200, {
          codexes: [
            { serverId: self.id, name: self.name, codexId: "9a8b7c6d-1111-4222-8333-944455566677", addresses: [], siteServer: !ownBox, thisServer: true, online: true },
            { serverId: HALL, name: "Hall (stub)", codexId: "9a8b7c6d-2222-4222-8333-944455566677", addresses: [local], siteServer: ownBox, thisServer: false, online: true, lastSeen: "2026-12-05T11:58:00Z" },
            { serverId: "c0c1c2c3-1111-4222-8333-944455566677", name: "Chapel", addresses: ["http://192.0.2.10:5555"], siteServer: false, thisServer: false, online: false, lastSeen: "2026-12-03T18:20:00Z" },
          ],
          shown: self.id,
        }),
        true
      );
    }
    if (parts[0] === "codex" && parts[1] === "collections" && parts[3] === "items" && m === "GET") {
      return (
        json(res, 200, {
          collection: { id: parts[2], name: "Hall Songs" },
          presentations: SONGS.map(([id, name], i) => ({ id, name, place: i === 2 ? "Christmas" : "" })),
          playlists: [{ id: "3a3b3c3d-1111-4222-8333-944455566677", name: "Sunday Morning" }],
        }),
        true
      );
    }
    if (path === "/__stub/sync" && m === "POST") {
      body(req, (b) => {
        if (typeof b.ownBox === "boolean") ownBox = b.ownBox;
        if (b.reset) links = [];
        json(res, 200, { ownBox, links: links.length });
      });
      return true;
    }
    if (path === "/codex/sync-links" && m === "GET") return json(res, 200, links), true;
    if (path === "/codex/sync-links" && m === "POST") {
      body(req, (b) => {
        const l = {
          id: "5e5e5e5e-1111-4222-8333-944455566677",
          collection: b.collection,
          collectionName: "Songs",
          serverId: HALL,
          serverName: "Hall (stub)",
          remoteCollection: b.remoteCollection,
          remoteName: "Hall Songs",
          conflicts: [],
        };
        links = [l];
        json(res, 201, l);
      });
      return true;
    }
    if (parts[0] === "codex" && parts[1] === "sync-links" && parts[2]) {
      const l = links.find((x) => x.id === parts[2]);
      if (!l) return json(res, 404, { error: { code: "notFound", message: "no such sync link" } }), true;
      if (m === "DELETE" && !parts[3]) return (links = []), res.writeHead(204).end(), true;
      if (m === "POST" && parts[3] === "run") {
        l.lastRun = new Date(Date.now() - 60_000).toISOString();
        l.conflicts = [{ doc: SONGS[1][0], name: SONGS[1][1], wonHere: false, copy: "Rivers of Grace (conflict)", at: l.lastRun }];
        return json(res, 200, { link: l, toHere: 3, toThere: 2, trashedHere: 0, trashedThere: 1, failed: [] }), true;
      }
      if (m === "POST" && parts[3] === "dismiss") return (l.conflicts = []), json(res, 200, l), true;
    }
    // The site's media library over the link (Site ▸ Codex ▸ Media off site): this server's by
    // default; the Chapel Box showing its own Codex is the other choice.
    if (path === "/codex/link-library" && (m === "GET" || m === "PUT")) {
      const self = ctx.fx.get("server");
      const answer = () => ({
        ...(linkLibrary ? { serverId: linkLibrary } : {}),
        served: linkLibrary ?? self.id,
        choices: [
          { serverId: self.id, name: self.name, thisServer: true, online: true },
          { serverId: "c0c1c2c3-2222-4222-8333-944455566677", name: "Chapel Box", thisServer: false, online: true },
        ],
      });
      if (m === "GET") return json(res, 200, answer()), true;
      body(req, (b) => {
        linkLibrary = b.serverId ?? null;
        json(res, 200, answer());
      });
      return true;
    }
    if (path === "/codex/box-codex" && m === "GET") {
      return json(res, 200, [{ fingerprint: "fp-chapel", name: "Chapel Box", serverId: "c0c1c2c3-2222-4222-8333-944455566677", codex: boxShows, shows: boxShows, online: true, lastSeen: "2026-12-05T11:59:00Z" }]), true;
    }
    if (parts[0] === "codex" && parts[1] === "box-codex" && parts[2] && m === "PUT") {
      body(req, (b) => {
        if (typeof b.codex === "string") boxShows = b.codex;
        return json(res, 200, [{ fingerprint: "fp-chapel", name: "Chapel Box", serverId: "c0c1c2c3-2222-4222-8333-944455566677", codex: boxShows, shows: boxShows, online: true, lastSeen: "2026-12-05T11:59:00Z" }]);
      });
      return true;
    }
    if (path === "/codex/media/have" && m === "POST") {
      body(req, (b) => json(res, 200, { have: (b.sha256s ?? []).slice(0, 1) }));
      return true;
    }
    if (path === "/codex/package-settings" && m === "GET") return json(res, 200, rules), true;
    if (path === "/codex/import-sources" && m === "GET") {
      const collection = query.get?.("collection") ?? SOURCE;
      return json(res, 200, { collection, sources: [{ program: "proPresenter", library: "made-up", name: "Made-up Church", documents: 42, lastImport: "2026-11-22T18:00:00Z" }] }), true;
    }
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
          id: b.listOnly ? "" : `00000000-0000-4000-8000-00000000000${seq % 10}`,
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
        body(req, (b) => {
          const n = (c) => (b.decisions ?? []).filter((d) => d.choice === c).length;
          const pp = parts[2] === PP_UPLOAD;
          json(res, 200, {
            collection: b.collection ?? "8e8d8c8b-1111-4222-8333-944455566677",
            created: !b.collection,
            added: b.collection ? (pp ? 1 : 3) : 7,
            replaced: n("replace"),
            same: b.collection ? 1 : 0,
            kept: n("keepExisting"),
            keptBoth: n("keepBoth"),
            media: 2,
            ...(pp ? { updated: 2, keptHere: 1, notRestored: 1 } : {}),
            skipped: [],
            // A made-up action the server refused on the way in (review 5: tidied, not skipped).
            tidied: [
              {
                kind: "presentation",
                id: "7a7b7c7d-1111-4222-8333-944455566677",
                name: "Walk-in Loop",
                reason: "an action was left out: 127.0.0.1:5556 is this machine: a communication action sends to another device",
              },
            ],
          });
        });
        return true;
      }
      if (m === "GET") {
        const c = query.get?.("collection") ?? null;
        json(res, 200, parts[2] === PP_UPLOAD ? ppPreview(c) : preview(parts[2], c));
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
