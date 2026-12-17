import { describe, expect, it } from "vitest";
import type { LibraryItemState } from "$protocol";
import { originalLabel, originalPath, originalState } from "./originals";

describe("an imported presentation's original file", () => {
  it("names the file with its size", () => {
    expect(originalLabel({ name: "Notices.pptx", size: 4_200_000 })).toBe("Notices.pptx (4.2 MB)");
    expect(originalLabel({ name: "Tiny.pptx", size: 512 })).toBe("Tiny.pptx (512 B)");
    expect(originalLabel({ name: "", size: 0 })).toBe("Untitled (0 B)");
  });

  it("says where it stands only when it isn't here", () => {
    expect(originalState("local", false)).toBeNull();
    expect(originalState("missing", false)).toMatchObject({ text: "Not in the media library", gone: true, download: false });
    for (const s of ["notLocal", "fetching", "waiting", "failed", "needsChoice"] as LibraryItemState[]) {
      const b = originalState(s, false);
      expect(b?.gone, s).toBe(false);
      expect(b?.download, s).toBe(true);
      expect(b?.text, s).toBeTruthy();
    }
    expect(originalState("notLocal", false)?.text).toBe("Not on this box");
    expect(originalState("notLocal", false)?.long).toMatch(/Download fetches it from the site's server/);
  });

  it("on the box hosting the Codex, never promises a download of a file it doesn't have", () => {
    // (That box serves only a file on its own disk: anything else is refused, 409.)
    for (const s of ["notLocal", "fetching", "waiting", "failed"] as LibraryItemState[]) {
      const b = originalState(s, true);
      expect(b?.download, s).toBe(false);
      expect(b?.long, s).not.toMatch(/fetches it from the site's server/);
    }
    expect(originalState("notLocal", true)?.long).toMatch(/can't be downloaded from here/);
    expect(originalState("needsChoice", true)?.download).toBe(true);
    expect(originalState("local", true)).toBeNull();
  });

  it("routes to the Codex's file of the presentation", () => {
    expect(originalPath({ collection: "c 1", presentation: "p/2" })).toBe("/codex/collections/c%201/presentations/p%2F2/original");
  });
});
