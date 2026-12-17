import { describe, expect, it } from "vitest";
import type { CantorMarker } from "$protocol";
import { MARKER_SWATCHES, isTyping, markerAfter, markerBefore, markerByText, markerColor } from "./recordings";

const m = (id: number, at: number, extra: Partial<CantorMarker> = {}): CantorMarker => ({ id, at, name: `Marker ${id}`, color: null, kind: null, by: null, ...extra });

describe("markers", () => {
  it("are drawn in their own colour, else their kind's, else the default", () => {
    expect(markerColor(m(1, 0, { color: "#123456", kind: "song" }))).toBe("#123456");
    expect(markerColor(m(1, 0, { kind: "section" }))).toBe("#f5a524");
    expect(markerColor(m(1, 0, { kind: "something new" }))).toBe(MARKER_SWATCHES[0]);
    expect(markerColor(m(1, 0))).toBe(MARKER_SWATCHES[0]);
  });

  it("say who placed them", () => {
    expect(markerByText(m(1, 0, { by: "Vesper", kind: "song" }))).toBe("Placed by Vesper as the show ran");
    expect(markerByText(m(1, 0, { by: "Sound desk PC" }))).toBe("Placed by Sound desk PC");
    expect(markerByText(m(1, 0))).toBe("");
  });

  it("find the previous and next marker around the playhead", () => {
    const list = [m(1, 10), m(2, 30), m(3, 20)];
    expect(markerBefore(list, 25)?.id).toBe(3);
    // Just past a marker: the one before it (a second press goes further back).
    expect(markerBefore(list, 20.2)?.id).toBe(1);
    expect(markerBefore(list, 5)).toBeNull();
    expect(markerAfter(list, 20)?.id).toBe(2);
    expect(markerAfter(list, 31)).toBeNull();
  });

  it("leave keys alone while someone types", () => {
    expect(isTyping({ tagName: "INPUT" } as unknown as EventTarget)).toBe(true);
    expect(isTyping({ tagName: "DIV", isContentEditable: true } as unknown as EventTarget)).toBe(true);
    expect(isTyping({ tagName: "BUTTON" } as unknown as EventTarget)).toBe(false);
    expect(isTyping(null)).toBe(false);
  });
});
