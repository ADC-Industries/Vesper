// "Undo" after an overwrite of a media library item (bug run 5): it gives back the version that
// overwrite kept (not just the newest), against the revision the overwrite left, so an Undo after
// someone else's later change meets the conflict prompt instead of restoring the wrong state.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiRequestError } from "@vesper/client";
import { libraryPage } from "./library.svelte";

const restores: [string, number | undefined][] = [];
let client: {
  restoreLibraryVersion: (v: string, rev?: number) => Promise<unknown>;
  libraryVersions: (id: string) => Promise<unknown>;
  libraryItem: (id: string) => Promise<unknown>;
};

const version = (id: string) => ({ id, of: "item-1", at: 0, by: "", was: {} });

beforeEach(() => {
  restores.length = 0;
  client = {
    restoreLibraryVersion: async (v, rev) => (restores.push([v, rev]), { rev: 6 }),
    libraryVersions: async () => ({ versions: [version("ver-made"), version("ver-old")] }),
    libraryItem: async () => ({ rev: 9 }),
  };
  const page = libraryPage as unknown as { onCodex: (f: (c: typeof client) => Promise<unknown>) => Promise<unknown> | null };
  vi.spyOn(page, "onCodex").mockImplementation((f) => f(client));
  vi.spyOn(libraryPage, "loadMedia").mockResolvedValue(undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  libraryPage.undo = null;
  libraryPage.conflict = null;
});

const conflict = () => ({ kind: "restore", version: "ver-old", name: "“Walk-in loop”", c: { item: "item-1", sentRev: 3, theirs: { rev: 5 }, theirsData: null, mine: null } }) as never;

describe("Undo after an overwrite", () => {
  it("remembers the version the overwrite kept and the revision it left", async () => {
    libraryPage.conflict = conflict();
    await libraryPage.overwrite();
    expect(restores).toEqual([["ver-old", undefined]]);
    expect(libraryPage.undo).toEqual({ item: "item-1", label: "“Walk-in loop”", kind: "restore", version: "ver-made", rev: 6 });

    await libraryPage.undoOverwrite();
    expect(restores.at(-1)).toEqual(["ver-made", 6]);
    expect(libraryPage.undo).toBeNull();
    expect(libraryPage.conflict).toBeNull();
  });

  it("reads the item's revision when the answer doesn't say it", async () => {
    client.restoreLibraryVersion = async (v, rev) => (restores.push([v, rev]), {});
    libraryPage.conflict = conflict();
    await libraryPage.overwrite();
    expect(libraryPage.undo).toMatchObject({ version: "ver-made", rev: 9 });
  });

  it("meets the conflict prompt after someone else's later change, restoring nothing", async () => {
    libraryPage.conflict = conflict();
    await libraryPage.overwrite();
    client.restoreLibraryVersion = async (v, rev) => {
      restores.push([v, rev]);
      throw new ApiRequestError("conflict", "changed elsewhere", 409, null, { item: "item-1", sentRev: 6, theirs: { rev: 8 }, theirsData: null, mine: null });
    };
    await libraryPage.undoOverwrite();
    expect(restores.at(-1)).toEqual(["ver-made", 6]);
    expect(libraryPage.conflict).toMatchObject({ kind: "restore", version: "ver-made", name: "“Walk-in loop”" });
    expect(libraryPage.undo).toBeNull();
  });

  it("offers no Undo when the kept version can't be read", async () => {
    client.libraryVersions = async () => ({ versions: [] });
    libraryPage.conflict = conflict();
    await libraryPage.overwrite();
    expect(libraryPage.undo).toBeNull();
  });
});
