// A playlist folder's delete with its contents, and its Undo: `DELETE /playlists/{folder}
// ?contents=up|move&to=` moves its playlists (up a level, or into folder `to`) and answers
// `moved` and `trashEntry`; its Undo (`POST /codex/trash/{entry}/restore {putBack}`) brings the
// folder back with all but the last of them, which "was moved since" (`putBack` one fewer).
// Every other delete is the stub's own. Control: `POST /__stub/deletes {reset}` (the tree as
// before the first such delete).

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

export default function deletesRoutes({ fx, json, apiError, push }) {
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

  return (req, res, { path, query }) => {
    const m = req.method;
    if (path === "/__stub/deletes" && m === "POST") {
      void body(req).then((b) => {
        if (b.reset && treeBefore) {
          fx.set("playlists", treeBefore);
          treeBefore = null;
          deleted.clear();
          push({ type: "documentChanged", kind: "playlistNode", id: "e92f4cca-bb10-4817-9cca-8c545d33226d", change: "changed" });
        }
        json(res, 200, {});
      });
      return true;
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
        json(res, 200, { collection: stubCodex()?.active ?? "", kind: "playlistNode", documents: [folder.id], ...(b.putBack ? { putBack: back.length } : {}) });
      });
      return true;
    }
    return false;
  };
}
