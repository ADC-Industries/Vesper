import { describe, expect, it } from "vitest";
import type { PackagePreviewItem } from "$protocol";
import {
  answeredText,
  applyChoices,
  back,
  choose,
  chooseRest,
  collisionState,
  currentConflict,
  restart,
  sameNameChoice,
  sameNameLabel,
  sameNameOptions,
  setSameName,
  settled,
  suggested,
} from "../collisions";

const items: PackagePreviewItem[] = [
  { kind: "presentation", id: "s2", name: "River", class: "conflict", defaultChoice: "keepExisting" },
  { kind: "presentation", id: "s1", name: "Amber", class: "conflict", defaultChoice: "keepExisting" },
  { kind: "playlistNode", id: "p1", name: "Sunday", class: "conflict", defaultChoice: "keepExisting" },
  { kind: "presentation", id: "s3", name: "Lanterns", class: "new" },
  { kind: "theme", id: "t1", name: "Plain", class: "identical" },
  { kind: "presentation", id: "s4", name: "Morning", class: "sameName", existing: { id: "x4", name: "morning" }, defaultChoice: "keepBoth" },
  { kind: "library", id: "l1", name: "Songs", class: "sameName", existing: { id: "x1", name: "Songs" }, defaultChoice: "keepExisting" },
];

describe("collision dialog", () => {
  it("asks each conflict in turn (playlists first, then by name), with Back", () => {
    let s = collisionState(items);
    expect(s.conflicts.map((i) => i.id)).toEqual(["p1", "s1", "s2"]);
    expect(s.sameName.map((i) => i.id)).toEqual(["s4", "l1"]);
    expect(currentConflict(s)?.id).toBe("p1");
    expect(settled(s)).toBe(false);
    s = choose(s, "keepBoth");
    expect(currentConflict(s)?.id).toBe("s1");
    s = choose(s, "replace");
    s = back(s);
    expect(currentConflict(s)?.id).toBe("s1");
    expect(s.choices["presentation:s1"]).toBeUndefined();
    s = choose(s, "keepExisting");
    s = choose(s, "replace");
    expect(settled(s)).toBe(true);
    expect(currentConflict(s)).toBeNull();
    expect(answeredText(s)).toBe("1 to replace, 1 kept as they are, 1 kept both");
    // Ask again: the conflicts' answers go, the same-name ones stay.
    s = setSameName(s, items[5]!, "replace");
    s = restart(s);
    expect(currentConflict(s)?.id).toBe("p1");
    expect(s.choices["playlistNode:p1"]).toBeUndefined();
    expect(sameNameChoice(s, items[5]!)).toBe("replace");
  });

  it("Replace all / Skip all answer the ones left", () => {
    let s = choose(collisionState(items), "keepBoth");
    s = chooseRest(s, "replace");
    expect(settled(s)).toBe(true);
    expect(s.choices).toEqual({ "playlistNode:p1": "keepBoth", "presentation:s1": "replace", "presentation:s2": "replace" });
    s = chooseRest(choose(collisionState(items), "replace"), "keepExisting");
    expect(s.choices["presentation:s2"]).toBe("keepExisting");
  });

  it("highlights Replace when sending, Keep existing when importing", () => {
    expect(suggested("send")).toBe("replace");
    expect(suggested("import")).toBe("keepExisting");
  });

  it("lists same-name items with their default first, changeable", () => {
    const s = collisionState(items);
    const morning = s.sameName[0]!;
    const songs = s.sameName[1]!;
    expect(sameNameChoice(s, morning)).toBe("keepBoth");
    expect(sameNameOptions(morning)).toEqual(["keepBoth", "replace", "keepExisting"]);
    expect(sameNameOptions(songs)).toEqual(["keepExisting", "keepBoth", "replace"]);
    expect(sameNameLabel(morning, "keepExisting")).toBe("Skip");
    expect(sameNameLabel(songs, "keepExisting")).toBe("Use the one here");
    expect(sameNameChoice(setSameName(s, morning, "keepExisting"), morning)).toBe("keepExisting");
  });

  it("sends a decision for every conflict answered and every same-name item", () => {
    let s = collisionState(items);
    expect(applyChoices(s)).toEqual({
      decisions: [
        { kind: "presentation", id: "s4", choice: "keepBoth" },
        { kind: "library", id: "l1", choice: "keepExisting" },
      ],
    });
    s = chooseRest(s, "replace");
    s = setSameName(s, s.sameName[0]!, "replace");
    const d = applyChoices(s).decisions!;
    expect(d).toHaveLength(5);
    expect(d).toContainEqual({ kind: "playlistNode", id: "p1", choice: "replace" });
    expect(d).toContainEqual({ kind: "presentation", id: "s4", choice: "replace" });
    // Nothing to decide: no decisions.
    expect(applyChoices(collisionState([items[3]!, items[4]!]))).toEqual({});
  });
});
