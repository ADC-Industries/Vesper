// Campuses (sharing media between campuses), for Settings ▸ Campuses and the playlist's "media
// ready" mark: `GET/PUT /codex/library/sharing` (the library stub's collections; "Main Hall"
// published and shared with "South Campus", one file on the way and one needing a choice; its
// playlists shared both ways, their own set "Main Hall · Playlists" up to date), `POST
// …/sharing/attach` (a collection another campus offers taken into a new collection or an
// existing one), `GET /codex/library/ready?playlist=` (the Codex box and two show boxes, the
// Lobby box behind), `POST /codex/library/fetch` (after it, every box has them; items given:
// those of the library stub's media start fetching) and `POST /codex/library/pin` (the library
// stub's media marked pinned or not). Control:
// `POST /__stub/campuses {reset, ready: "behind" | "ready"}`.

import { stubCodex } from "./library.mjs";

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

const OFFERED = [
  { set: "5e7a000000000001", name: "Easter Backgrounds", campuses: 1 },
  { set: "5e7a000000000002", name: "Kids Loops", campuses: 2 },
];

function initial() {
  const codex = stubCodex();
  const main = codex?.collections.find((c) => c.name === "Main Hall")?.id;
  return {
    settings: {
      enabled: true,
      place: { kind: "folder", path: "/mnt/campus-share" },
      campusName: "North Campus",
      keepFiles: "all",
      syncMaxMb: 1024,
      collections: main ? [{ collection: main, mode: "publish", keepReady: true, playlists: "both" }] : [],
      acceptDeletesEverywhere: true,
    },
    available: OFFERED.map((o) => ({ ...o })),
    sets: main ? { [main]: "5e7a0000000000a1" } : {},
    ready: "behind",
  };
}

export default function campusesRoutes({ json, apiError }) {
  let st = null;
  const state = () => (st ??= initial());

  const sharing = () => {
    const s = state();
    const codex = stubCodex();
    // A collection's playlists are a set of their own (`playlists: true`), on its row.
    const playlists = s.settings.collections
      .filter((c) => (c.playlists ?? "notShared") !== "notShared")
      .map((c) => ({
        collection: c.collection,
        set: `5e7a00000000${String(c.collection).slice(0, 4)}`.replace(/.$/, "p"),
        playlists: true,
        mode: c.playlists,
        campuses: ["South Campus"],
        waiting: 0,
        needsChoice: 0,
        failed: 0,
        errors: [],
      }));
    const shared = s.settings.collections
      .filter((c) => c.mode !== "notShared")
      .map((c) => {
        const main = codex?.collections.find((x) => x.id === c.collection)?.name === "Main Hall";
        return {
          collection: c.collection,
          set: s.sets[c.collection] ?? `5e7a00000000${String(c.collection).slice(0, 4)}`,
          mode: c.mode,
          campuses: ["South Campus"],
          waiting: main ? 1 : 0,
          needsChoice: main ? 1 : 0,
          failed: 0,
          errors: [],
        };
      });
    const connected = s.settings.place.kind === "folder";
    return { settings: s.settings, connected, shared: [...shared, ...playlists], available: connected ? s.available : [] };
  };

  const box = (name, fingerprint, codex, local, more = {}) => ({
    name,
    fingerprint,
    codex,
    asOf: "2026-12-15T10:00:00Z",
    local,
    fetching: 0,
    fetchingDone: 0,
    fetchingTotal: 0,
    notLocal: 0,
    tooBig: 0,
    failed: [],
    needsChoice: 0,
    notReady: [],
    pinned: 40,
    bytesUsed: 0,
    capBytes: 0,
    freeBytes: 0,
    ...more,
  });

  return (req, res, { path, query }) => {
    const m = req.method;
    if (path === "/__stub/campuses" && m === "POST") {
      void body(req).then((b) => {
        if (b.reset) st = null;
        if (b.ready) state().ready = b.ready;
        json(res, 200, {});
      });
      return true;
    }
    if (path === "/codex/library/sharing" && m === "GET") return json(res, 200, sharing()), true;
    if (path === "/codex/library/sharing" && m === "PUT") {
      void body(req).then((b) => {
        const s = state();
        if (b.place?.kind === "folder" && !String(b.place.path ?? "").startsWith("/")) {
          apiError(res, 400, "badRequest", "the shared folder is a full path on the Codex box");
          return;
        }
        s.settings = {
          enabled: b.enabled ?? false,
          acceptDeletesEverywhere: b.acceptDeletesEverywhere ?? true,
          place: b.place ?? { kind: "none" },
          campusName: String(b.campusName ?? "").trim(),
          keepFiles: b.keepFiles ?? "all",
          syncMaxMb: Number.isInteger(b.syncMaxMb) ? b.syncMaxMb : 1024,
          collections: (b.collections ?? []).filter((c) => c.mode !== "notShared" || c.keepReady === false || (c.playlists ?? "notShared") !== "notShared"),
        };
        json(res, 200, sharing());
      });
      return true;
    }
    if (path === "/codex/library/sharing/attach" && m === "POST") {
      void body(req).then((b) => {
        const s = state();
        const offer = s.available.find((a) => a.set === b.set);
        if (!offer) return apiError(res, 404, "notFound", "no campus shares that through the shared place now");
        const codex = stubCodex();
        let id = b.collection;
        if (!id && codex) {
          id = `0c0ffee0-0000-4000-8000-${String(codex.collections.length).padStart(12, "0")}`;
          codex.collections.push({ schemaVersion: 1, id, name: offer.name, sortKey: "Z", purpose: "content", createdAt: "2026-12-15T10:00:00Z" });
          codex.content[id] = { libraries: [], songs: [], media: [], themes: [], props: [] };
        }
        s.available = s.available.filter((a) => a !== offer);
        s.sets[id] = offer.set;
        s.settings.collections = [...s.settings.collections.filter((c) => c.collection !== id), { collection: id, mode: b.mode ?? "take", keepReady: true }];
        json(res, 200, sharing());
      });
      return true;
    }
    if (path === "/codex/library/ready" && m === "GET") {
      const s = state();
      if (!query.get("playlist") && !query.get("collection")) return apiError(res, 400, "badRequest", "say a playlist"), true;
      const behind = s.ready === "behind";
      return (
        json(res, 200, {
          items: 40,
          boxes: [
            box("Codex box", "", true, 40, { pinned: 0, freeBytes: 412 * 1024 ** 3, bytesUsed: 88 * 1024 ** 3 }),
            box("Lobby box", "fp-lobby", false, behind ? 37 : 40, behind ? { fetching: 1, fetchingDone: 45, fetchingTotal: 100, notLocal: 1, failed: [{ id: "i9", why: "the box's disk is full" }], notReady: ["i7", "i8", "i9"], bytesUsed: 3.2 * 1024 ** 3, capBytes: 32 * 1024 ** 3 } : { bytesUsed: 3.4 * 1024 ** 3, capBytes: 32 * 1024 ** 3 }),
            box("Stage box", "fp-stage", false, 40, { bytesUsed: 3.4 * 1024 ** 3, capBytes: 32 * 1024 ** 3 }),
          ],
        }),
        true
      );
    }
    if (path === "/codex/library/pin" && m === "POST") {
      void body(req).then((b) => {
        const ids = new Set(b.items ?? []);
        let n = 0;
        for (const c of Object.values(stubCodex()?.content ?? {}))
          for (const md of c.media ?? []) {
            if (md.library && ids.has(md.library.id)) md.library = { ...md.library, pinned: !!b.pin };
            if (md.library?.pinned) n++;
          }
        json(res, 200, { pinned: n });
      });
      return true;
    }
    if (path === "/codex/library/fetch" && m === "POST") {
      void body(req).then((b) => {
        if (b.items?.length) {
          const ids = new Set(b.items);
          let n = 0;
          for (const c of Object.values(stubCodex()?.content ?? {}))
            for (const md of c.media ?? [])
              if (md.library && ids.has(md.library.id) && md.library.state === "notLocal") {
                md.library = { ...md.library, state: "fetching", tooBig: false };
                md.availability = "copying";
                n++;
              }
          json(res, 200, { fetching: n, boxes: 0 });
          return;
        }
        const s = state();
        const was = s.ready;
        s.ready = "ready";
        json(res, 200, { fetching: 0, boxes: was === "behind" ? 1 : 0 });
      });
      return true;
    }
    return false;
  };
}
