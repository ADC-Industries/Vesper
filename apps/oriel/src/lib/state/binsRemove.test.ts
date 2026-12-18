// Taking items out of a media bin: in a collection synced with other campuses it asks the
// delete dialog's scope question (only here by default, or at all synced locations) and sends
// `?everywhere=true` for the latter; not synced, no question and no query.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { binsPage } from "./bins.svelte";
import { contentChoices } from "./contentChoices.svelte";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";

const edits: { id: string; body: unknown; q: unknown }[] = [];

beforeEach(() => {
  edits.length = 0;
  const rest = {
    editMediaBin: async (id: string, body: unknown, q: unknown = {}) => (edits.push({ id, body, q }), { revision: 2 }),
  };
  session.conn = { rest, pushNotice: () => {} } as never;
  libraryPage.view = { kind: "bin", id: "bin-1" };
  vi.spyOn(binsPage, "refresh").mockResolvedValue(undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  session.conn = null;
  libraryPage.view = { kind: "songs", shelf: null };
});

const ops = (...ids: string[]) => ({ ops: ids.map((item) => ({ type: "removeItem", item })) });

describe("taking items out of a bin", () => {
  it("doesn't ask when the collection isn't synced", async () => {
    vi.spyOn(contentChoices, "syncedTo").mockReturnValue(null);
    const ask = vi.spyOn(shell, "askDelete");
    await binsPage.removeItems([{ id: "it-1", name: "Blue Waves.mp4" }]);
    expect(ask).not.toHaveBeenCalled();
    expect(edits).toEqual([{ id: "bin-1", body: ops("it-1"), q: {} }]);
  });

  it("asks in a synced collection, worded for a bin, and takes them out only here", async () => {
    vi.spyOn(contentChoices, "syncedTo").mockReturnValue(["South Campus"]);
    const ask = vi.spyOn(shell, "askDelete").mockResolvedValue({ everywhere: false });
    await binsPage.removeItems([{ id: "it-1", name: "Blue Waves.mp4" }]);
    expect(ask).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Remove “Blue Waves.mp4” from “the bin”", campuses: ["South Campus"], act: "take it out of the bin" }),
    );
    expect(edits).toEqual([{ id: "bin-1", body: ops("it-1"), q: {} }]);
  });

  it("takes every item of the edit out at all synced locations", async () => {
    vi.spyOn(contentChoices, "syncedTo").mockReturnValue(["South Campus", "East Campus"]);
    vi.spyOn(shell, "askDelete").mockResolvedValue({ everywhere: true });
    await binsPage.removeItems([
      { id: "it-1", name: "Blue Waves.mp4" },
      { id: "it-2", name: "Sunrise.jpg" },
    ]);
    expect(edits).toEqual([{ id: "bin-1", body: ops("it-1", "it-2"), q: { everywhere: "true" } }]);
  });

  it("does nothing when the question is cancelled", async () => {
    vi.spyOn(contentChoices, "syncedTo").mockReturnValue(["South Campus"]);
    vi.spyOn(shell, "askDelete").mockResolvedValue(null);
    await binsPage.removeItems([{ id: "it-1", name: "Blue Waves.mp4" }]);
    expect(edits).toEqual([]);
  });
});
