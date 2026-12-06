import { describe, expect, it } from "vitest";
import { addTarget, freeName, freeOptions, iconDigit, movedKey, moveTarget, removeTarget, sameTint, targetKey, targetLabel, TARGET_OPTIONS } from "./clearGroups";

describe("the clear group editor", () => {
  it("adds, moves and removes targets in order, never one twice", () => {
    let t = addTarget([], "slide");
    t = addTarget(t, "slide:announcements");
    t = addTarget(t, "timelines");
    expect(t).toEqual([{ layer: "slide" }, { layer: "slide", destination: "announcements" }, { layer: "timelines" }]);
    expect(addTarget(t, "slide")).toBe(t);
    expect(addTarget(t, "nonsense")).toBe(t);
    expect(t.map(targetLabel)).toEqual(["Slide", "Announcements slide", "Timelines and auto-advance"]);
    t = moveTarget(t, 2, -1);
    expect(t.map(targetKey)).toEqual(["slide", "timelines", "slide:announcements"]);
    expect(moveTarget(t, 0, -1)).toBe(t);
    expect(moveTarget(t, 2, 1)).toBe(t);
    t = removeTarget(t, 0);
    expect(t.map(targetKey)).toEqual(["timelines", "slide:announcements"]);
    expect(freeOptions(t)).toHaveLength(TARGET_OPTIONS.length - 2);
    // A stored target without a layer clears everything; an unknown destination is the layer's.
    expect(targetKey({})).toBe("all");
    expect(targetLabel({ layer: "media", destination: "unknown" })).toBe("Media");
  });

  it("names, icons, tints and order", () => {
    expect(freeName([{ name: "Clear group 1" }, { name: "Clear All" }])).toBe("Clear group 2");
    expect(iconDigit("three")).toBe("3");
    expect(iconDigit("star")).toBeNull();
    expect(iconDigit(null)).toBeNull();
    expect(sameTint({ r: 0.5, g: 0.5, b: 0.5, a: 1 }, { r: 0.501, g: 0.5, b: 0.5 })).toBe(true);
    expect(sameTint(null, undefined)).toBe(true);
    expect(sameTint(null, { r: 0, g: 0, b: 0, a: 1 })).toBe(false);
    const groups = [
      { id: "a", sortKey: "F" },
      { id: "b", sortKey: "V" },
      { id: "c", sortKey: "k" },
    ];
    const up = movedKey(groups, "c", -1)![0]!.sortKey;
    expect(up > "F" && up < "V").toBe(true);
    const down = movedKey(groups, "a", 1)![0]!.sortKey;
    expect(down > "V" && down < "k").toBe(true);
    // Equal keys: no key between them, so every group gets a fresh one in the new order.
    const same = [
      { id: "a", sortKey: "" },
      { id: "b", sortKey: "" },
    ];
    const fresh = movedKey(same, "b", -1)!;
    const key = (id: string) => fresh.find((c) => c.id === id)!.sortKey;
    expect(key("b") < key("a")).toBe(true);
    expect(movedKey(groups, "a", -1)).toBeNull();
    expect(movedKey(groups, "c", 1)).toBeNull();
  });
});
