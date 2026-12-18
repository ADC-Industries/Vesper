import { describe, expect, it } from "vitest";
import type { DeletedDocuments } from "$protocol";
import type { RestClient } from "@vesper/client";
import { Editor } from "./editor";

/** A RestClient that records the calls an undo makes (synthetic answers). */
function fakeRest(deleted: DeletedDocuments, putBack?: number) {
  const calls: string[] = [];
  const rest = {
    clientId: "",
    deletePlaylist: async (id: string, q: Record<string, string>) => {
      calls.push(`DELETE /playlists/${id}?${new URLSearchParams(q)}`);
      return deleted;
    },
    createPlaylist: async (b: { document: { id: string } }) => {
      calls.push(`POST /playlists ${b.document.id}`);
      return { id: b.document.id };
    },
    updateMediaBin: async (id: string, body: { folder: string[] }) => {
      calls.push(`PUT /media-bins/${id} ${body.folder.join("/")}`);
      return { id };
    },
    request: async (method: string, path: string, body: unknown) => {
      calls.push(`${method} ${path} ${JSON.stringify(body)}`);
      return { collection: "c", kind: "playlistNode", documents: ["F"], ...(putBack === undefined ? {} : { putBack }) };
    },
  };
  return { rest: rest as unknown as RestClient, calls };
}

const moved = (n: number) => ({ playlists: Array.from({ length: n }, (_, i) => ({ id: `P${i}`, from: "F", sortKey: `a${i}`, to: null })), bins: [], items: [] });

describe("the undo of a delete that moved contents", () => {
  it("restores the trash entry with the contents put back, and says when fewer went back", async () => {
    const d: DeletedDocuments = { kind: "playlistNode", documents: [{ id: "F" }], trashEntry: "T", moved: moved(5) };
    const { rest, calls } = fakeRest(d, 3);
    const e = new Editor(rest);
    const said: string[] = [];
    e.notice = (t) => said.push(t);
    await e.deletePlaylist("F", true, { contents: "up" });
    expect(e.undo.state.undoLabel).toBe("Delete Folder");
    await e.undo.undo();
    expect(calls).toEqual(["DELETE /playlists/F?contents=up", 'POST /codex/trash/T/restore {"putBack":true}']);
    expect(said).toEqual(["3 of 5 playlists went back; the others were moved since."]);
    // Redo deletes the same way again.
    await e.undo.redo();
    expect(calls.at(-1)).toBe("DELETE /playlists/F?contents=up");
  });

  it("says nothing when all went back, and a plain delete still recreates its documents", async () => {
    const all = fakeRest({ kind: "playlistNode", documents: [{ id: "F" }], trashEntry: "T", moved: moved(2) }, 2);
    const e = new Editor(all.rest);
    const said: string[] = [];
    e.notice = (t) => said.push(t);
    await e.deletePlaylist("F", true, { contents: "up" });
    await e.undo.undo();
    expect(said).toEqual([]);

    const plain = fakeRest({ kind: "playlistNode", documents: [{ id: "P" }], trashEntry: "T" });
    const p = new Editor(plain.rest);
    await p.deletePlaylist("P", false);
    await p.undo.undo();
    expect(plain.calls).toEqual(["DELETE /playlists/P?", "POST /playlists P"]);
  });

  it("moves a bin folder's bins back when they went up a level (no trash entry)", async () => {
    const { rest, calls } = fakeRest({ kind: "mediaBin", documents: [] });
    const e = new Editor(rest);
    let after = 0;
    const d: DeletedDocuments = { kind: "mediaBin", documents: [], moved: { playlists: [], items: [], bins: [{ id: "B", from: ["Motion", "Seasons"], to: ["Seasons"] }] } };
    e.recordBinDelete("Delete Folder", d, async () => d, () => after++);
    await e.undo.undo();
    expect(calls).toEqual(["PUT /media-bins/B Motion/Seasons"]);
    expect(after).toBe(1);
    // An answer that allows no Undo records nothing.
    const none = new Editor(rest);
    none.recordBinDelete("Delete Bin", { kind: "mediaBin", documents: [] }, async () => d, () => {});
    expect(none.undo.canUndo()).toBe(false);
  });
});
