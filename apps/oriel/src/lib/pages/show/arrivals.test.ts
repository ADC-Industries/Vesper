import { describe, expect, it } from "vitest";
import type { PlaylistItemMedia } from "$protocol";
import { arrivalLine, arrivalMarks, arriving } from "./arrivals";

const item = (id: string, over: Partial<PlaylistItemMedia> = {}): PlaylistItemMedia => ({ id, state: "here", files: 1, here: 1, missing: 0, progress: 1, ...over });

describe("a playlist's media on their way", () => {
  it("marks nothing once all that can come is here", () => {
    const m = { items: [item("a"), item("b", { state: "missing", here: 0, missing: 1, progress: 0 })] };
    expect(arriving(m)).toBe(false);
    expect(arrivalMarks(m).size).toBe(0);
    expect(arrivalLine(m)).toBeNull();
    expect(arriving(null)).toBe(false);
  });
  it("marks every item while some are on their way", () => {
    const m = { items: [item("a"), item("b", { state: "arriving", files: 4, here: 2, missing: 1, progress: 0.625 }), item("c", { state: "waiting", here: 0, progress: 0 })] };
    const marks = arrivalMarks(m);
    expect(marks.get("a")).toMatchObject({ state: "here", percent: null });
    expect(marks.get("b")).toEqual({ state: "arriving", text: "Copying to the server: 62% (2 of 4 files). 1 can't be found.", percent: 62 });
    expect(marks.get("c")?.percent).toBe(0);
    expect(arrivalLine(m)).toBe("Media: 1 of 3 ready");
  });
  it("never says 100 % before the item is here", () => {
    expect(arrivalMarks({ items: [item("a", { state: "arriving", progress: 0.999 })] }).get("a")).toMatchObject({ percent: 99, text: "Copying to the server: finishing" });
  });
});
