import { describe, expect, it } from "vitest";
import type { RundownState, TranseptRundown, TranseptScene } from "$protocol";
import { clock, draftErrors, draftOf, editorField, itemFromScene, itemRows, moveItem, parseLength, positionText, remainingText, rundownKey, timing, toPut, totalLength } from "./rundown";

const scenes: TranseptScene[] = [
  { id: "s1", name: "Wide", layers: [] },
  { id: "s2", name: "Pulpit", layers: [] },
];

const rundown: TranseptRundown = {
  id: "r",
  name: "Morning",
  date: "2026-12-06",
  items: [
    { id: "a", title: "Welcome", scene: "s1", notes: "", length: 120 },
    { id: "b", title: "Reading", scene: "s2", notes: "", length: 300 },
    { id: "c", title: "Talk", scene: "s2", notes: "Lights down" },
    { id: "d", title: "Close", scene: "gone", notes: "" },
  ],
};

const roles = (s: RundownState) => itemRows(rundown, s, scenes).map((r) => r.role);

describe("the rundown's times", () => {
  it("writes and reads lengths", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(75)).toBe("1:15");
    expect(clock(3725)).toBe("1:02:05");
    expect(parseLength("")).toBeNull();
    expect(parseLength(" 90 ")).toBe(90);
    expect(parseLength("3:30")).toBe(210);
    expect(parseLength("1:02:30")).toBe(3750);
    expect(parseLength("0")).toBeUndefined();
    expect(parseLength("1:75")).toBeUndefined();
    expect(parseLength("3m")).toBeUndefined();
    expect(parseLength("13:00:00")).toBeUndefined();
    expect(totalLength(rundown.items)).toEqual({ seconds: 420, open: 2 });
  });

  it("counts the on-air item's elapsed time and what's left, then over", () => {
    const since = 1_000_000;
    expect(timing({}, rundown.items[0], since)).toBeNull();
    const t = timing({ onAirSince: since }, rundown.items[0], since + 74_600)!;
    expect(t).toEqual({ elapsed: 74, remaining: 46, over: false });
    expect(remainingText(t)).toBe("0:46 left");
    const over = timing({ onAirSince: since }, rundown.items[0], since + 150_000)!;
    expect(over).toEqual({ elapsed: 150, remaining: -30, over: true });
    expect(remainingText(over)).toBe("0:30 over");
    // Open-ended: elapsed only; a clock behind the server's never counts below 0.
    expect(timing({ onAirSince: since }, rundown.items[2], since + 5000)).toEqual({ elapsed: 5, remaining: null, over: false });
    expect(timing({ onAirSince: since }, rundown.items[2], since - 5000)?.elapsed).toBe(0);
  });
});

describe("the Switcher's rundown list", () => {
  it("marks on air, next (cued on preview), done and where the next step goes", () => {
    expect(roles({ rundown: "r", next: "a" })).toEqual(["upNext", null, null, null]);
    expect(roles({ rundown: "r", cued: "a", next: "b" })).toEqual(["next", null, null, null]);
    expect(roles({ rundown: "r", cued: "a", onAir: "a", next: "b" })).toEqual(["onAir", "upNext", null, null]);
    expect(roles({ rundown: "r", cued: "c", onAir: "b", next: "d" })).toEqual(["done", "onAir", "next", null]);
    expect(roles({ rundown: "r", cued: "b", onAir: "b", held: true, next: "c" })).toEqual(["done", "held", "upNext", null]);
    expect(roles({ rundown: "r", cued: "d", onAir: "d" })).toEqual(["done", "done", "done", "onAir"]);
    expect(itemRows(rundown, {}, scenes)[3]!.sceneName).toBe("Scene gone");
    expect(positionText(rundown, { onAir: "b" })).toBe("Item 2 of 4");
    expect(positionText(rundown, {})).toBe("4 items");
  });

  it("steps on Page Down / Page Up anywhere and the arrows in the list, never while typing", () => {
    const k = (key: string, more: Partial<Parameters<typeof rundownKey>[0]> = {}) => rundownKey({ key, typing: false, inList: false, ...more });
    expect(k("PageDown")).toBe("next");
    expect(k("PageUp")).toBe("previous");
    expect(k("ArrowDown")).toBeNull();
    expect(k("ArrowDown", { inList: true })).toBe("next");
    expect(k("ArrowUp", { inList: true })).toBe("previous");
    expect(k("PageDown", { typing: true })).toBeNull();
    expect(k("PageDown", { inDialog: true })).toBeNull();
    expect(k("PageDown", { ctrl: true })).toBeNull();
    expect(k("PageDown", { shift: true })).toBeNull();
    for (const key of [" ", "Enter", "1"]) expect(k(key, { inList: true })).toBeNull();
  });
});

describe("the rundown editor", () => {
  it("moves items by drop index", () => {
    expect(moveItem(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "a", "c", "d"]);
    expect(moveItem(["a", "b", "c", "d"], 3, 0)).toEqual(["d", "a", "b", "c"]);
    expect(moveItem(["a", "b", "c", "d"], 1, 4)).toEqual(["a", "c", "d", "b"]);
    expect(moveItem(["a", "b"], 5, 0)).toEqual(["a", "b"]);
  });

  it("checks the draft as the server does and sends it with the IDs kept", () => {
    const d = draftOf(rundown);
    expect(d.items[0]!.length).toBe("2:00");
    d.items.push(itemFromScene(scenes[1]!));
    expect(Object.keys(draftErrors(d, scenes))).toEqual(["items[3].scene"]);
    d.items.splice(3, 1);
    d.items[1]!.length = "5:00:99";
    d.items[2]!.title = " ";
    d.name = "";
    d.date = "6 Dec";
    expect(draftErrors(d, scenes)).toEqual({
      name: expect.any(String),
      date: expect.any(String),
      "items[1].length": expect.any(String),
      "items[2].title": expect.any(String),
    });
    d.name = " Morning ";
    d.date = "";
    d.items[1]!.length = "";
    d.items[2]!.title = "Talk";
    expect(draftErrors(d, scenes)).toEqual({});
    const put = toPut(d);
    expect(put.name).toBe("Morning");
    expect(put.date).toBeUndefined();
    expect(put.items.map((i) => i.id)).toEqual(["a", "b", "c", undefined]);
    expect(put.items[0]!.length).toBe(120);
    expect(put.items[1]!.length).toBeUndefined();
    expect(put.items[3]!.title).toBe("Pulpit");
  });

  it("places the server's field errors", () => {
    expect(editorField("items[2].transition.durationMs")).toBe("items[2].transition");
    expect(editorField("items[0].title")).toBe("items[0].title");
    expect(editorField("name")).toBe("name");
    expect(editorField("items")).toBeNull();
    expect(editorField(null)).toBeNull();
  });
});
