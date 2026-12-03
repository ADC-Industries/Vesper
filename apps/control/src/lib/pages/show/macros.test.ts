import { describe, expect, it } from "vitest";
import type { Macro, MacroEntry } from "$protocol";
import type { MenuItem } from "../../shell/menu";
import { addedTo, ALL, collectionsOf, copyName, copyOf, freeName, iconText, inView, macroKey, macroMenu, MACRO_COLORS, mediaActionKind, movedKey, movedTo, removedFrom, renamedIn, type MacroMenuActions } from "./macros";

const m = (id: string, collections: string[] = [], extra: Partial<Macro> = {}): MacroEntry => ({ schemaVersion: 1, id, name: `Macro ${id}`, revision: "r", collections, ...extra });
const list = [m("1", ["Sunday", "Lights"]), m("2", ["sunday"]), m("3")];

describe("macro collections", () => {
  it("are the names on the macros, counted case-insensitively", () => {
    expect(collectionsOf(list)).toEqual([
      { name: "Lights", count: 1 },
      { name: "Sunday", count: 2 },
    ]);
    expect(inView(list, ALL).map((x) => x.id)).toEqual(["1", "2", "3"]);
    expect(inView(list, "SUNDAY").map((x) => x.id)).toEqual(["1", "2"]);
  });
  it("adds, moves, removes and renames", () => {
    expect(addedTo(list[0]!, "sunday")).toEqual(["Sunday", "Lights"]);
    expect(addedTo(list[2]!, " Youth ")).toEqual(["Youth"]);
    expect(movedTo(list[0]!, "Youth", ALL)).toEqual(["Youth"]);
    expect(movedTo(list[0]!, "Youth", "Sunday")).toEqual(["Lights", "Youth"]);
    expect(movedTo(list[0]!, "Lights", "Sunday")).toEqual(["Lights"]);
    expect(removedFrom(list[0]!, "LIGHTS")).toEqual(["Sunday"]);
    expect(renamedIn(list[0]!, "Sunday", "Weekend")).toEqual(["Weekend", "Lights"]);
    expect(renamedIn(list[0]!, "Sunday", "lights")).toEqual(["lights"]);
  });
});

describe("names and copies", () => {
  it("finds free names", () => {
    expect(freeName([{ name: "Macro 1" }, { name: "macro 2" }])).toBe("Macro 3");
    expect(copyName("Walk-in", [{ name: "Walk-in copy" }])).toBe("Walk-in copy 2");
    expect(copyName("Walk-in", [])).toBe("Walk-in copy");
  });
  it("copies with fresh IDs unless a cut macro comes back", () => {
    const src = m("a", ["Sunday"], { sortKey: "k", actions: [{ id: "x", kind: { type: "slideDestination" } }] });
    let n = 0;
    const id = () => `n${++n}`;
    const c = copyOf(src, id, { name: "Copy" });
    expect(c).toEqual({ id: "n1", name: "Copy", collections: ["Sunday"], actions: [{ id: "n2", kind: { type: "slideDestination" } }] });
    expect(c).not.toHaveProperty("revision");
    expect(c).not.toHaveProperty("sortKey");
    const back = copyOf(src, id, { keepId: true, collections: ["Youth"] });
    expect(back.id).toBe("a");
    expect(back.collections).toEqual(["Youth"]);
    expect(back.actions![0]!.id).toBe("x");
  });
  it("moves in the macro list", () => {
    const ms = [
      { id: "a", sortKey: "a0" },
      { id: "b", sortKey: "a1" },
      { id: "c", sortKey: "a2" },
    ];
    const [k, ...more] = movedKey(ms, "c", -1)!;
    expect(more).toEqual([]);
    expect(k!.id).toBe("c");
    expect(k!.sortKey > "a0" && k!.sortKey < "a1").toBe(true);
    expect(movedKey(ms, "a", -1)).toBeNull();
  });
  it("gives the whole list fresh keys when neighbours have equal or no keys", () => {
    // Macros never given a key (imported) or given the same one: no key fits between them.
    for (const keys of [
      ["", "", ""],
      ["M", "M", "M"],
      ["", "M", "M"],
    ]) {
      const ms = keys.map((sortKey, i) => ({ id: "abc"[i]!, sortKey }));
      for (const [id, dir, want] of [
        ["c", -1, "acb"],
        ["a", 1, "bac"],
        ["b", -1, "bac"],
      ] as const) {
        const changes = movedKey(ms, id, dir)!;
        const key = new Map(ms.map((m) => [m.id, m.sortKey]));
        for (const c of changes) key.set(c.id, c.sortKey);
        const order = [...ms].sort((x, y) => (key.get(x.id)! < key.get(y.id)! ? -1 : key.get(x.id)! > key.get(y.id)! ? 1 : 0));
        expect(order.map((m) => m.id).join(""), `${keys} ${id} ${dir}`).toBe(want);
        // The moved macro's key is its own (the others may still tie: they keep their order).
        expect([...key.values()].filter((k) => k === key.get(id)).length).toBe(1);
      }
    }
  });
});

describe("icons", () => {
  it("shows digits and letters as characters", () => {
    expect(iconText("three")).toBe("3");
    expect(iconText("zero")).toBe("0");
    expect(iconText("letterQ")).toBe("Q");
    expect(iconText("star")).toBeNull();
    expect(iconText(null)).toBeNull();
  });
});

describe("the macro menu", () => {
  const calls: string[] = [];
  const acts = (paste: boolean): MacroMenuActions => ({
    addTo: (n) => calls.push(`addTo ${n}`),
    moveTo: (n) => calls.push(`moveTo ${n}`),
    newCollection: (move) => calls.push(`new ${move}`),
    removeFromView: () => calls.push("removeFromView"),
    rename: () => calls.push("rename"),
    setColor: (c) => calls.push(`color ${c ? c.r : "none"}`),
    changeIcon: () => calls.push("icon"),
    toggleStartup: () => calls.push("startup"),
    addAction: [{ type: "item", id: "x", label: "Clear" }],
    fromMedia: () => calls.push("media"),
    videoStream: [],
    edit: () => calls.push("edit"),
    cut: () => calls.push("cut"),
    copy: () => calls.push("copy"),
    paste: paste ? () => calls.push("paste") : null,
    duplicate: () => calls.push("duplicate"),
    remove: () => calls.push("remove"),
  });
  const items = (xs: MenuItem[]) => xs.filter((i): i is Extract<MenuItem, { type: "item" }> => i.type === "item");
  const find = (xs: MenuItem[], label: string) => items(xs).find((i) => i.label === label)!;

  it("has ProPresenter's items in its order", () => {
    const menu = macroMenu(list[0]!, ALL, ["Lights", "Sunday", "Youth"], acts(false));
    expect(items(menu).map((i) => i.label)).toEqual([
      "Edit Actions…",
      "Add To",
      "Move To",
      "Rename…",
      "Change Color",
      "Change Icon…",
      "Trigger on Startup",
      "Add Action",
      "Add Media Action",
      "Cut",
      "Copy",
      "Paste",
      "Duplicate",
      "Delete",
    ]);
    expect(items(find(menu, "Add To").submenu!).map((i) => i.label)).toEqual(["Youth", "New Collection…"]);
    expect(find(menu, "Paste")).toMatchObject({ disabled: true, shortcut: "Ctrl+V" });
    expect(find(menu, "Duplicate").shortcut).toBe("Ctrl+D");
    expect(find(menu, "Delete").shortcut).toBe("Delete");
    expect(find(menu, "Trigger on Startup").checked).toBe(false);
    const media = items(find(menu, "Add Media Action").submenu!);
    expect(media.map((i) => i.label)).toEqual(["From Media Bin…", "Video Stream…", "Audio Stream…"]);
    expect(media[1]!.disabled).toBe(true);
    expect(media[2]!.disabled).toBe(true);
    expect(media[2]!.title).toMatch(/audio/);
  });
  it("runs its actions", () => {
    calls.length = 0;
    const blue = MACRO_COLORS.find((c) => c.label === "Blue")!.color;
    const menu = macroMenu(m("9", ["Sunday"], { color: blue, runOnStartup: true }), "Sunday", ["Lights", "Sunday"], acts(true));
    expect(items(find(menu, "Move To").submenu!).map((i) => i.label)).toEqual(["Lights", "New Collection…"]);
    find(find(menu, "Move To").submenu!, "Lights").run!();
    find(menu, "Remove from “Sunday”").run!();
    const colors = find(menu, "Change Color").submenu!;
    expect(find(colors, "Blue").checked).toBe(true);
    find(colors, "None").run!();
    expect(find(menu, "Trigger on Startup").checked).toBe(true);
    find(menu, "Paste").run!();
    find(find(menu, "Add To").submenu!, "New Collection…").run!();
    expect(calls).toEqual(["moveTo Lights", "removeFromView", "color none", "paste", "new false"]);
  });
});

describe("keys and media", () => {
  const k = (key: string, mods: Partial<{ ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }> = {}) => macroKey({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods });
  it("maps the shortcuts", () => {
    expect(k("x", { ctrlKey: true })).toBe("cut");
    expect(k("C", { metaKey: true })).toBe("copy");
    expect(k("v", { ctrlKey: true })).toBe("paste");
    expect(k("d", { ctrlKey: true })).toBe("duplicate");
    expect(k("Delete")).toBe("delete");
    expect(k("a", { altKey: true })).toBe("palette");
    expect(k("x")).toBeNull();
    expect(k("v", { ctrlKey: true, shiftKey: true })).toBeNull();
  });
  it("makes media actions on the right layer", () => {
    expect(mediaActionKind("asset", "video")).toEqual({ type: "media", asset: "asset", layer: "background" });
    expect(mediaActionKind("asset", "audio")).toEqual({ type: "media", asset: "asset", layer: "audio" });
  });
});
