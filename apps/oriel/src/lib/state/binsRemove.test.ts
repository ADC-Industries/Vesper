// Taking items out of a media bin: no question (their files stay in the collection), one edit
// that removes every item.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { binsPage } from "./bins.svelte";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";

const edits: { id: string; body: unknown }[] = [];

beforeEach(() => {
  edits.length = 0;
  const rest = {
    editMediaBin: async (id: string, body: unknown) => (edits.push({ id, body }), { revision: 2 }),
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
  it("doesn't ask, and takes them all out in one edit", async () => {
    const ask = vi.spyOn(shell, "askDelete");
    const confirm = vi.spyOn(shell, "confirm");
    await binsPage.removeItems([
      { id: "it-1", name: "Blue Waves.mp4" },
      { id: "it-2", name: "Sunrise.jpg" },
    ]);
    expect(ask).not.toHaveBeenCalled();
    expect(confirm).not.toHaveBeenCalled();
    expect(edits).toEqual([{ id: "bin-1", body: ops("it-1", "it-2") }]);
  });

  it("does nothing without items", async () => {
    await binsPage.removeItems([]);
    expect(edits).toEqual([]);
  });
});
