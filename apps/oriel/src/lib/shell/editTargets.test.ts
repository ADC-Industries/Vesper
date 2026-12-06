import { describe, expect, it, vi } from "vitest";
import { editCommandForKey, editTargets, regFor, type EditCommand, type EditTarget } from "./editTargets.svelte";
import { itemCopy, itemsFromClip, slideCopy } from "../edit/listClipboard.svelte";
import type { Slide } from "$protocol";

/** A stand-in DOM element: parent chain, attributes as plain words, `contains` / `closest`. */
interface FakeEl {
  tagName: string;
  type?: string;
  isConnected: boolean;
  isContentEditable: boolean;
  parent: FakeEl | null;
  attrs: string[];
  contains(n: unknown): boolean;
  closest(sel: string): FakeEl | null;
}
type El = FakeEl & HTMLElement;
function el(parent: FakeEl | null = null, tagName = "DIV", attrs: string[] = []): El {
  const node: FakeEl = {
    tagName,
    isConnected: true,
    isContentEditable: false,
    parent,
    attrs,
    contains(n) {
      for (let x = n as FakeEl | null; x; x = x.parent) if (x === node) return true;
      return false;
    },
    closest(sel) {
      for (let x: FakeEl | null = node; x; x = x.parent) if (x.attrs.some((a) => sel.includes(a))) return x;
      return null;
    },
  };
  return node as El;
}

function target(name: string, ok: EditCommand[] = ["copy", "paste", "delete"]) {
  const run = vi.fn();
  const t: EditTarget = { name, can: (c) => ok.includes(c), run };
  return { t, run };
}

function key(k: string, code: string, mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}, targetEl: unknown = null) {
  return {
    key: k,
    code,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...mods,
    target: targetEl,
    defaultPrevented: false,
    preventDefault: vi.fn(),
  } as unknown as KeyboardEvent & { preventDefault: ReturnType<typeof vi.fn> };
}

describe("Edit menu commands", () => {
  it("maps the shortcut table's keys (physical keys, no AltGr or Shift)", () => {
    expect(editCommandForKey(key("x", "KeyX", { ctrlKey: true }))).toBe("cut");
    expect(editCommandForKey(key("c", "KeyC", { metaKey: true }))).toBe("copy");
    expect(editCommandForKey(key("v", "KeyV", { ctrlKey: true }))).toBe("paste");
    expect(editCommandForKey(key("d", "KeyD", { ctrlKey: true }))).toBe("duplicate");
    expect(editCommandForKey(key("a", "KeyA", { ctrlKey: true }))).toBe("selectAll");
    // AZERTY: the A key is labelled Q; the physical key counts.
    expect(editCommandForKey(key("q", "KeyA", { ctrlKey: true }))).toBe("selectAll");
    expect(editCommandForKey(key("Delete", "Delete"))).toBe("delete");
    expect(editCommandForKey(key("Backspace", "Backspace"))).toBe("delete");
    expect(editCommandForKey(key("c", "KeyC", { ctrlKey: true, altKey: true }))).toBeNull();
    expect(editCommandForKey(key("V", "KeyV", { ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(editCommandForKey(key("c", "KeyC"))).toBeNull();
    expect(editCommandForKey(key("Delete", "Delete", { shiftKey: true }))).toBeNull();
  });

  it("finds the innermost registered view holding an element", () => {
    const page = el();
    const list = el(page);
    const row = el(list);
    const regs = [{ root: page, n: "page" }, { root: list, n: "list" }];
    expect(regFor(regs, row)?.n).toBe("list");
    expect(regFor(regs, el(page))?.n).toBe("page");
    expect(regFor(regs, el())).toBeNull();
  });

  it("acts on the view used last; the header, menus and dialogs don't change it; a fallback takes the rest", () => {
    const body = el();
    const canvas = el(body);
    const slides = el(body);
    const header = el(body, "HEADER", ["data-edit-neutral"]);
    const elsewhere = el(body);
    const a = target("objects", ["copy", "selectAll"]);
    const b = target("slides", ["copy", "duplicate", "delete"]);
    const offA = editTargets.register(canvas, a.t, true);
    const offB = editTargets.register(slides, b.t);
    try {
      // Nothing used yet: the fallback (the editor's objects).
      editTargets.note(elsewhere);
      expect(editTargets.current?.name).toBe("objects");
      expect(editTargets.can("duplicate")).toBe(false);
      editTargets.note(el(slides, "BUTTON"));
      expect(editTargets.current?.name).toBe("slides");
      // Opening the Oriel menu (in the header) keeps the slides.
      editTargets.note(el(header, "BUTTON"));
      expect(editTargets.current?.name).toBe("slides");
      expect(editTargets.can("duplicate")).toBe(true);
      editTargets.run("duplicate");
      expect(b.run).toHaveBeenCalledWith("duplicate");
      // A command the view doesn't take now does nothing.
      editTargets.run("paste");
      expect(b.run).toHaveBeenCalledTimes(1);
      // The keys: one dispatcher, the browser's default prevented only when it ran.
      const del = key("Delete", "Delete", {}, el(slides, "BUTTON"));
      expect(editTargets.key(del)).toBe(true);
      expect(del.preventDefault).toHaveBeenCalled();
      expect(b.run).toHaveBeenLastCalledWith("delete");
      const sa = key("a", "KeyA", { ctrlKey: true }, el(slides));
      expect(editTargets.key(sa)).toBe(false);
      expect(sa.preventDefault).not.toHaveBeenCalled();
      // Clicking elsewhere: back to the fallback.
      editTargets.note(elsewhere);
      expect(editTargets.current?.name).toBe("objects");
      // A view that went away is never the target.
      editTargets.note(el(slides));
      offB();
      expect(editTargets.current?.name).toBe("objects");
    } finally {
      offA();
      offB();
    }
    expect(editTargets.current).toBeNull();
  });

  it("leaves text fields their own keys, and the menu acts on the field", () => {
    const body = el();
    const list = el(body);
    const t = target("items", ["copy", "paste", "delete", "duplicate"]);
    const off = editTargets.register(list, t.t);
    try {
      const input = Object.assign(el(list, "INPUT"), { type: "text", value: "Lantern", selectionStart: 0, selectionEnd: 3, readOnly: false, disabled: false });
      const k = key("c", "KeyC", { ctrlKey: true }, input);
      expect(editTargets.key(k)).toBe(false);
      expect(k.preventDefault).not.toHaveBeenCalled();
      editTargets.note(input);
      expect(editTargets.current).toBeNull();
      expect(editTargets.field).toBe(input);
      expect(editTargets.can("copy")).toBe(true);
      expect(editTargets.can("duplicate")).toBe(false);
      expect(editTargets.can("selectAll")).toBe(true);
      editTargets.note(el(list));
      expect(editTargets.field).toBeNull();
      expect(editTargets.current?.name).toBe("items");
    } finally {
      off();
    }
  });

  it("gives the commands back to the view when a field loses the focus to nothing (R8 H07-2)", () => {
    const body = el();
    const canvas = el(body);
    const inspector = el(body);
    const header = el(body, "HEADER", ["data-edit-neutral"]);
    const t = target("objects", ["copy", "paste", "delete", "duplicate"]);
    const off = editTargets.register(canvas, t.t, true);
    try {
      const field = Object.assign(el(inspector, "TEXTAREA"), { value: "Words", selectionStart: 0, selectionEnd: 0, readOnly: false, disabled: false });
      editTargets.note(field, true);
      expect(editTargets.current).toBeNull();
      // Escape blurs the field: the focus goes to nothing.
      editTargets.left(field, null);
      expect(editTargets.field).toBeNull();
      expect(editTargets.current?.name).toBe("objects");
      expect(editTargets.can("delete")).toBe(true);
      const del = key("Delete", "Delete", {}, body);
      expect(editTargets.key(del)).toBe(true);
      expect(t.run).toHaveBeenLastCalledWith("delete");

      // A press on the Oriel menu (in the header) that takes the focus keeps the field: the
      // menu acts on it.
      editTargets.note(field);
      editTargets.note(el(header, "BUTTON"), true);
      editTargets.left(field, null);
      expect(editTargets.field).toBe(field);
      // The menu's command focused the field again; a later Escape gives the keys back.
      editTargets.note(field);
      editTargets.left(field, null);
      expect(editTargets.field).toBeNull();
      // Focus moving to another element is noted by its focusin, not here.
      editTargets.note(field);
      editTargets.left(field, el(inspector, "BUTTON"));
      expect(editTargets.field).toBe(field);
    } finally {
      off();
    }
  });
});

describe("list clipboard", () => {
  const E1 = "11111111-1111-4111-8111-111111111111";
  const E2 = "22222222-2222-4222-8222-222222222222";
  it("copies a slide with fresh IDs, its builds and second text following the new elements", () => {
    const slide = {
      id: "s-old",
      elements: [
        { id: E1, name: "Lyrics", visibility: [{ type: "elementHasText", element: E2 }] },
        { id: E2, name: "Second" },
      ],
      builds: [{ element: E1 }],
      translation: { texts: [{ element: E2, paragraphs: [] }] },
      actions: [{ id: "a-old", kind: { type: "clear", target: "slide" } }],
      label: { text: "Verse 1" },
    } as unknown as Slide;
    let n = 0;
    const copy = slideCopy(slide, () => `new-${++n}`) as unknown as {
      id: string;
      elements: { id: string; visibility?: { element: string }[] }[];
      builds: { element: string }[];
      translation: { texts: { element: string }[] };
      actions: { id: string }[];
      label: { text: string };
    };
    expect(copy.elements.map((e) => e.id)).toEqual(["new-1", "new-2"]);
    expect(copy.elements[0]!.visibility![0]!.element).toBe("new-2");
    expect(copy.builds[0]!.element).toBe("new-1");
    expect(copy.translation.texts[0]!.element).toBe("new-2");
    expect(copy.id).toBe("new-3");
    expect(copy.actions[0]!.id).toBe("new-4");
    expect(copy.label.text).toBe("Verse 1");
    // The original is untouched.
    expect((slide.elements ?? [])[0]!.id).toBe(E1);
  });

  it("makes playlist items from copied items or library presentations", () => {
    let n = 0;
    const id = () => `i${++n}`;
    expect(itemsFromClip({ kind: "presentations", presentations: [{ id: "p1", name: "Morning Lantern" }] }, id)).toEqual([
      { id: "i1", kind: { type: "presentation", presentation: { id: "p1", name: "Morning Lantern" } } },
    ]);
    const header = { type: "header", name: "Worship" } as const;
    expect(itemsFromClip({ kind: "items", items: [{ kind: header }] }, id)).toEqual([{ id: "i2", kind: header }]);
    expect(itemsFromClip({ kind: "slides", slides: [] }, id)).toEqual([]);
  });

  it("keeps a copied item's rename and disabled state (R8 H07-1)", () => {
    const kind = { type: "presentation", presentation: { id: "p1", name: "Morning Lantern" } } as const;
    const listed = { id: "x1", displayName: "Welcome loop", name: "Welcome loop", enabled: false, kind, presentation: null };
    const copy = itemCopy(listed);
    expect(copy).toEqual({ name: "Welcome loop", enabled: false, kind });
    expect(copy.kind).not.toBe(kind);
    expect(itemsFromClip({ kind: "items", items: [copy] }, () => "x2")).toEqual([{ id: "x2", name: "Welcome loop", enabled: false, kind }]);
    // No rename: none kept.
    expect(itemCopy({ enabled: true, kind })).toEqual({ enabled: true, kind });
  });
});
