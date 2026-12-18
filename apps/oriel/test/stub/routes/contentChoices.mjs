// Content choices between campuses and a delete's scope: `GET /codex/content/choices` (when on:
// "Evening Ember" changed at South Campus while changed here, the "Sunday Morning" playlist
// kept twice, "Wide Open Fields" held: a newer Vesper's), `POST /codex/documents/{kind}/{id}/choose`
// (the choice made: `codexChanged {parts: ["choices"]}`), `GET /codex/content/synced` (when
// synced: the active collection with "South Campus"; with `playlists`: its playlists, their own
// set, with "East Campus"). Off and not synced by default, so the other shots show neither.
// "Load their copy" answers `replaced` (the history version Undo restores). A playlist folder's
// delete (`DELETE /playlists/{folder}?contents=up|move&to=`) moves its playlists and answers
// `moved` and `trashEntry`; its Undo (`POST /codex/trash/{entry}/restore {putBack}`) brings the
// folder back with all but the last of them, which "was moved since" (`putBack` one fewer).
// Control: `POST /__stub/choices {on?, synced?, playlists?, reset?}` (reset: the tree as before).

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

const SOUTH = { campus: "5e7a00000000c002", name: "South Campus" };

function initialChoices() {
  return [
    {
      kind: "presentation",
      id: "5a6cab40-8854-44e7-940c-fa780a2a1fc0",
      why: "changedElsewhere",
      by: SOUTH,
      mine: { name: "Evening Ember", modifiedAt: "2026-12-16T19:20:00Z", count: 2 },
      theirs: { name: "Evening Ember", modifiedAt: "2026-12-17T08:05:00Z", count: 3, fileChangedAt: Date.parse("2026-12-17T08:06:00Z") },
    },
    {
      kind: "playlistNode",
      id: "1aaf3f97-b5d5-4367-a9fa-9c0378c6b4fd",
      why: "conflict",
      by: SOUTH,
      mine: { name: "Sunday Morning", count: 6 },
      theirs: { name: "Sunday Morning", count: 7 },
    },
  ];
}
const HELD = [{ kind: "presentation", id: "6ca7c45e-8b32-489d-9d7c-dee418ba83fc", name: "Wide Open Fields", reason: "schema version 9 is newer than this server's 7" }];

export default function contentChoicesRoutes({ fx, json, apiError, push }) {
  let on = false;
  let synced = false;
  let playlists = false;
  let choices = initialChoices();
  let held = HELD;

  /** The playlist tree before the first folder delete (put back by `reset`), and the folders
   *  deleted, by trash entry. */
  let treeBefore = null;
  const deleted = new Map();
  const nodeIn = (list, id) => {
    for (let i = 0; i < list.length; i++) {
      if (list[i].id === id) return { list, i, node: list[i] };
      const f = nodeIn(list[i].children ?? [], id);
      if (f) return f;
    }
    return null;
  };

  const active = () => {
    const c = stubCodex();
    const col = c?.collections.find((x) => x.id === c.active);
    return { id: c?.active ?? "", name: col?.name ?? "Main Hall" };
  };
  const all = () => {
    if (!on || (!choices.length && !held.length)) return { collections: [] };
    const a = active();
    return { collections: [{ collection: a.id, name: a.name, synced: true, campuses: ["South Campus"], choices, held }] };
  };

  return (req, res, { path, query }) => {
    const m = req.method;
    if (path === "/__stub/choices" && m === "POST") {
      void body(req).then((b) => {
        if (b.reset) {
          if (treeBefore) {
            fx.set("playlists", treeBefore);
            treeBefore = null;
            deleted.clear();
            push({ type: "documentChanged", kind: "playlistNode", id: "e92f4cca-bb10-4817-9cca-8c545d33226d", change: "changed" });
          }
          choices = initialChoices();
          held = HELD;
          playlists = false;
        }
        if (typeof b.on === "boolean") on = b.on;
        if (typeof b.synced === "boolean") synced = b.synced;
        if (typeof b.playlists === "boolean") playlists = b.playlists;
        push({ type: "codexChanged", parts: ["choices", "collections"] });
        json(res, 200, {});
      });
      return true;
    }
    if (path === "/codex/content/choices" && m === "GET") return json(res, 200, all()), true;
    if (path === "/codex/content/synced" && m === "GET") {
      const a = active();
      const pl = playlists ? { playlistsSynced: true, playlistsCampuses: ["East Campus"] } : {};
      return json(res, 200, [{ collection: a.id, name: a.name, synced, campuses: synced ? ["South Campus"] : [], ...pl }]), true;
    }
    const del = path.match(/^\/playlists\/([^/]+)$/);
    if (del && m === "DELETE") {
      const tree = fx.get("playlists") ?? [];
      const at = nodeIn(tree, decodeURIComponent(del[1]));
      const contents = query.get("contents") ?? "trash";
      if (!at || at.node.kind !== "folder" || !at.node.children?.length || (contents !== "up" && contents !== "move")) return false;
      treeBefore ??= structuredClone(tree);
      const folder = at.node;
      const to = contents === "move" ? query.get("to") : null;
      const target = to ? nodeIn(tree, to)?.node.children : null;
      if (contents === "move" && !target) return apiError(res, 400, "badRequest", "no such folder"), true;
      at.list.splice(at.i, 1);
      const kids = folder.children;
      if (target) target.push(...kids);
      else at.list.splice(at.i, 0, ...kids);
      const entry = `5eed0000-0000-4000-8000-0000000c${String(deleted.size + 1).padStart(4, "0")}`;
      const moved = { playlists: kids.map((k, i) => ({ id: k.id, from: folder.id, sortKey: `a${i}`, to })), bins: [], items: [] };
      deleted.set(entry, { folder: { ...folder, children: [] }, list: at.list, index: at.i, moved, target });
      push({ type: "documentChanged", kind: "playlistNode", id: folder.id, change: "removed" });
      return json(res, 200, { kind: "playlistNode", documents: [{ id: folder.id, name: folder.name, kind: "folder" }], trashEntry: entry, moved }), true;
    }
    const restore = path.match(/^\/codex\/trash\/([^/]+)\/restore$/);
    if (restore && m === "POST" && deleted.has(restore[1])) {
      const d = deleted.get(restore[1]);
      deleted.delete(restore[1]);
      void body(req).then((b) => {
        const tree = fx.get("playlists") ?? [];
        // (The folder's list is the same array in the tree: the delete changed it in place.)
        // All but the last moved playlist go back: that one "was moved since".
        const back = b.putBack ? d.moved.playlists.slice(0, -1) : [];
        const folder = d.folder;
        for (const p of back) {
          const now = nodeIn(tree, p.id);
          if (now) folder.children.push(now.list.splice(now.i, 1)[0]);
        }
        d.list.splice(Math.min(d.index, d.list.length), 0, folder);
        push({ type: "documentChanged", kind: "playlistNode", id: folder.id, change: "added" });
        json(res, 200, { collection: active().id, kind: "playlistNode", documents: [folder.id], ...(b.putBack ? { putBack: back.length } : {}) });
      });
      return true;
    }
    const choose = path.match(/^\/codex\/documents\/([A-Za-z]+)\/([^/]+)\/choose$/);
    if (choose && m === "POST") {
      const id = decodeURIComponent(choose[2]);
      if (held.some((h) => h.id === id)) return apiError(res, 409, "conflict", "it was saved by a newer Vesper"), true;
      if (!choices.some((c) => c.id === id)) return apiError(res, 404, "notFound", "it doesn't wait for a choice"), true;
      void body(req).then((b) => {
        const kind = decodeURIComponent(choose[1]);
        choices = choices.filter((c) => c.id !== id);
        push({ type: "codexChanged", parts: ["choices"] });
        // Theirs read in: this campus's version kept as a history version, for Undo.
        json(res, 200, { ...all(), ...(b.take === "theirs" ? { replaced: { kind, id, version: `v-choice-${id.slice(0, 8)}` } } : {}) });
      });
      return true;
    }
    return false;
  };
}
