import { describe, expect, it } from "vitest";
import type { TranseptScene } from "$protocol";
import {
  MAX_LAYERS,
  clampRect,
  cropFromInsets,
  cropInsets,
  firstSource,
  inputBody,
  inputFormField,
  inputFormFrom,
  inputUses,
  layerRoom,
  libraryRights,
  moveItem,
  moveRect,
  nearest,
  nestingDepth,
  newInputForm,
  nudgeRect,
  parseField,
  propField,
  resizeRect,
  sameLayers,
  sceneBody,
  sceneChoices,
  snapLines,
  tileFor,
  tilePixels,
  uniqueName,
  validateInput,
  type Rect,
} from "./library";

const close = (a: number[], b: number[]) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i]!, 4));

describe("roles", () => {
  it("lets admins edit, operators show and hide, viewers nothing", () => {
    expect(libraryRights("admin")).toEqual({ edit: true, scenes: true, live: true });
    expect(libraryRights("operator")).toEqual({ edit: false, scenes: true, live: true });
    expect(libraryRights("viewer")).toEqual({ edit: false, scenes: false, live: false });
  });
});

describe("the editor's geometry", () => {
  const lines = snapLines(true);

  it("snaps to the nearest line within reach only", () => {
    expect(nearest(0.495, lines)).toBe(0.5);
    expect(nearest(0.06, lines)).toBe(0.05);
    expect(nearest(0.3, lines)).toBeNull();
  });

  it("moves a layer, snapping its left edge, centre or right edge", () => {
    const r: Rect = [0.1, 0.1, 0.3, 0.2];
    // free move
    close(moveRect(r, 0.1, 0.1, lines), [0.2, 0.2, 0.3, 0.2]);
    // the centre lands near the middle: snapped there
    close(moveRect(r, 0.248, 0, lines).slice(0, 1), [0.35]);
    // the right edge near the safe area's
    close(moveRect(r, 0.552, 0, lines).slice(0, 1), [0.65]);
    // no lines (Alt): exactly where dragged
    close(moveRect(r, 0.248, 0, []), [0.348, 0.1, 0.3, 0.2]);
  });

  it("keeps part of a layer in the frame when dragged out", () => {
    const r = moveRect([0.5, 0.5, 0.4, 0.4], 5, -5);
    expect(r[0]).toBeLessThan(1);
    expect(r[1] + r[3]).toBeGreaterThan(0);
    close(clampRect([2, -3, 0.001, 9]), [0.98, -3, 0.02, 4]);
    close(clampRect([0, -5, 1, 1]), [0, 0.02 - 1, 1, 1]);
  });

  it("resizes from each handle, snapping the moving edges", () => {
    const r: Rect = [0.2, 0.2, 0.4, 0.4];
    close(resizeRect(r, "se", 0.1, 0.05), [0.2, 0.2, 0.5, 0.45]);
    close(resizeRect(r, "nw", -0.1, -0.1), [0.1, 0.1, 0.5, 0.5]);
    close(resizeRect(r, "e", 0.345, 0.3, lines), [0.2, 0.2, 0.75, 0.4]);
    // the right edge pulled to near the frame's edge snaps to the safe area (0.95)
    close(resizeRect(r, "e", 0.347, 0, lines), [0.2, 0.2, 0.75, 0.4]);
    close(resizeRect(r, "n", 0, 0.1), [0.2, 0.3, 0.4, 0.3]);
  });

  it("never turns a layer inside out", () => {
    const r = resizeRect([0.2, 0.2, 0.4, 0.4], "w", 0.9, 0);
    expect(r[2]).toBeGreaterThanOrEqual(0.02);
    expect(r[0] + r[2]).toBeCloseTo(0.6, 4);
  });

  it("keeps the shape on a corner with Shift", () => {
    const r = resizeRect([0, 0, 0.32, 0.18], "se", 0.32, 0, [], true);
    expect(r[2] / r[3]).toBeCloseTo(0.32 / 0.18, 3);
    close(r, [0, 0, 0.64, 0.36]);
    const nw = resizeRect([0.5, 0.5, 0.4, 0.2], "nw", 0, -0.2, [], true);
    expect(nw[0] + nw[2]).toBeCloseTo(0.9, 4);
    expect(nw[1] + nw[3]).toBeCloseTo(0.7, 4);
    expect(nw[2] / nw[3]).toBeCloseTo(2, 3);
  });

  it("nudges with the arrows, further with Shift", () => {
    close(nudgeRect([0.5, 0.5, 0.1, 0.1], "ArrowLeft", false)!, [0.495, 0.5, 0.1, 0.1]);
    close(nudgeRect([0.5, 0.5, 0.1, 0.1], "ArrowDown", true)!, [0.5, 0.55, 0.1, 0.1]);
    expect(nudgeRect([0.5, 0.5, 0.1, 0.1], "a", false)).toBeNull();
  });

  it("turns a crop into insets and back, refusing one that leaves nothing", () => {
    expect(cropInsets(undefined)).toEqual([0, 0, 0, 0]);
    expect(cropInsets([0.1, 0, 0.75, 0.9])).toEqual([10, 0, 25, 10]);
    expect(cropFromInsets([10, 0, 25, 10])).toEqual([0.1, 0, 0.75, 0.9]);
    expect(cropFromInsets([60, 0, 50, 0])).toBeNull();
  });
});

const cam = (id: string, cameraId: string): TranseptScene => ({ id, name: id, camera: cameraId, layers: [{ id: 1, source: { kind: "camera", camera: cameraId } }] });
const nest = (id: string, inner: string[]): TranseptScene => ({ id, name: id, layers: inner.map((s, i) => ({ id: i + 1, source: { kind: "scene", scene: s } })) });

describe("limits", () => {
  it("counts the global layers against 16", () => {
    expect(layerRoom(3, 2)).toBe(MAX_LAYERS - 5);
    expect(layerRoom(14, 2)).toBe(0);
    expect(layerRoom(15, 4)).toBe(0);
  });

  it("measures nesting and never offers a loop or a fifth level", () => {
    const scenes = [cam("c", "cam-1"), nest("a", ["c"]), nest("b", ["a"]), nest("d", ["b"]), nest("e", [])];
    expect(nestingDepth("c", scenes)).toBe(1);
    expect(nestingDepth("d", scenes)).toBe(4);
    // e may show c, a and b (b is 3 deep: e + b = 4); not d (5)
    expect(sceneChoices("e", scenes).map((s) => s.id)).toEqual(["c", "a", "b"]);
    // a may not show b or d (they show a), nor itself
    expect(sceneChoices("a", scenes).map((s) => s.id)).toEqual(["c", "e"]);
    // a shown by b and d: a scene put in a can be one deep only
    expect(sceneChoices("a", [...scenes, nest("f", ["c"])]).map((s) => s.id)).toEqual(["c", "e"]);
  });

  it("finds a first source of each kind, or none", () => {
    const names = { cameras: [{ id: "cam-1", name: "Wide" }], inputs: [], scenes: [] };
    expect(firstSource("camera", names, null, [])).toEqual({ kind: "camera", camera: "cam-1" });
    expect(firstSource("input", names, null, [])).toBeNull();
    expect(firstSource("colour", names, null, [])?.kind).toBe("colour");
  });
});

describe("requests", () => {
  it("sends every field of each layer, ids kept, new ones 0, the server's visibility kept", () => {
    const body = sceneBody(
      "  Sermon ",
      [
        { id: 2, source: { kind: "camera", camera: "cam-1" }, visible: true, rect: [0.123456, 0, 1, 1] },
        { source: { kind: "colour", colour: "#000000" } },
      ],
      [{ id: 2, source: { kind: "camera", camera: "cam-1" }, visible: false }],
    );
    expect(body.name).toBe("Sermon");
    expect(body.layers[0]).toEqual({ id: 2, name: "", source: { kind: "camera", camera: "cam-1" }, rect: [0.1235, 0, 1, 1], crop: [0, 0, 1, 1], opacity: 1, visible: false, fade: 0.5 });
    expect(body.layers[1]).toMatchObject({ id: 0, visible: true });
  });

  it("is dirty for a change, not for a show or hide", () => {
    const a = [{ id: 1, source: { kind: "camera" as const, camera: "x" } }];
    expect(sameLayers(a, [{ ...a[0]!, visible: false }])).toBe(true);
    expect(sameLayers(a, [{ ...a[0]!, opacity: 0.5 }])).toBe(false);
    expect(sameLayers(a, [{ ...a[0]!, rect: [0, 0, 1, 1], fade: 0.5 }])).toBe(true);
  });

  it("puts a server field error on its layer and field", () => {
    expect(parseField("layers[2].rect")).toEqual({ index: 2, field: "rect" });
    expect(parseField("layers[0].source.camera")).toEqual({ index: 0, field: "source.camera" });
    expect(parseField("layers[3]")).toEqual({ index: 3, field: "layer" });
    expect(parseField("name")).toEqual({ index: null, field: "name" });
    expect(parseField(null)).toBeNull();
    expect(propField("source.camera")).toBe("source");
    expect(propField("rect")).toBe("rect");
    expect(propField("whatever")).toBe("layer");
  });

  it("reorders lists", () => {
    expect(moveItem(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(moveItem(["a", "b", "c"], 2, 0)).toEqual(["c", "a", "b"]);
    expect(moveItem(["a"], 5, 0)).toEqual(["a"]);
  });

  it("names new things uniquely", () => {
    expect(uniqueName("New scene", ["Wide"])).toBe("New scene");
    expect(uniqueName("New scene", ["new scene", "New scene 2"])).toBe("New scene 3");
  });
});

describe("inputs", () => {
  it("checks each kind's fields", () => {
    expect(validateInput({ ...newInputForm("network"), name: "" }, [])).toMatchObject({ name: expect.any(String), source: expect.any(String) });
    expect(validateInput({ ...newInputForm("still"), name: "Logo" }, ["logo"])).toMatchObject({ name: expect.stringContaining("already"), media: expect.any(String) });
    expect(validateInput({ ...newInputForm("colour"), name: "Black", colour: "black" }, [])).toHaveProperty("colour");
    expect(validateInput({ ...newInputForm("title"), name: "T", text: "x".repeat(201) }, [])).toHaveProperty("text");
    expect(validateInput({ ...newInputForm("title"), name: "T", background: "#11223344" }, [])).toEqual({});
    expect(validateInput({ ...newInputForm("preset"), name: "P" }, [])).toHaveProperty("camera");
  });

  it("sends each kind's body", () => {
    expect(inputBody({ ...newInputForm("network"), name: " Lobby ", source: " LOBBY (Camera) " })).toEqual({ name: "Lobby", source: { kind: "network", source: "LOBBY (Camera)" } });
    expect(inputBody({ ...newInputForm("colour"), name: "Blue", colour: "#16285A" }).source).toEqual({ kind: "colour", colour: "#16285a" });
    expect(inputBody({ ...newInputForm("preset"), name: "P", camera: "cam-2", preset: 3 }).source).toEqual({ kind: "preset", camera: "cam-2", preset: 3 });
    expect(inputBody({ ...newInputForm("title"), name: "Speaker", text: "A Speaker", subtext: "Guest", background: "none" }).source).toEqual({
      kind: "title",
      title: { style: "lowerThird", text: "A Speaker", subtext: "Guest", font: "", background: "#00000000" },
    });
  });

  it("reads an input back into the form", () => {
    const f = inputFormFrom({ name: "Name", source: { kind: "title", title: { style: "top", text: "Hi", subtext: "", font: "Serif", background: "#00000000", colour: "#ffcc00" } } });
    expect(f).toMatchObject({ kind: "title", style: "top", text: "Hi", font: "Serif", background: "none", textColour: "#ffcc00" });
    expect(inputBody(f).source).toEqual({ kind: "title", title: { style: "top", text: "Hi", subtext: "", font: "Serif", colour: "#ffcc00", background: "#00000000" } });
  });

  it("maps the server's fields to the form's", () => {
    expect(inputFormField("source.media")).toBe("media");
    expect(inputFormField("source.title.text")).toBe("text");
    expect(inputFormField("source.title.colour")).toBe("textColour");
    expect(inputFormField("name")).toBe("name");
    expect(inputFormField("other")).toBeNull();
  });

  it("finds what shows an input", () => {
    const scenes: TranseptScene[] = [{ id: "s", name: "S", layers: [{ id: 1, source: { kind: "input", input: "i1" } }] }, cam("c", "cam-1")];
    const u = inputUses("i1", scenes, [{ id: 1, source: { kind: "input", input: "i1" } }]);
    expect(u.scenes.map((s) => s.id)).toEqual(["s"]);
    expect(u.globals).toHaveLength(1);
  });
});

describe("thumbnails", () => {
  const mv = [
    { kind: "camera" as const, id: "cam-1", rect: [0, 0.5, 0.25, 0.25] as [number, number, number, number], label: true },
    { kind: "scene" as const, id: "s1", rect: [0.25, 0.5, 0.25, 0.25] as [number, number, number, number], label: true },
  ];

  it("finds a scene's tile, a camera scene's camera tile, or none", () => {
    expect(tileFor("scene", "s1", mv)?.id).toBe("s1");
    expect(tileFor("scene", "scene-1", mv, { camera: "cam-1" })?.id).toBe("cam-1");
    expect(tileFor("scene", "nope", mv)).toBeNull();
    expect(tileFor("input", "i", [])).toBeNull();
  });

  it("cuts the tile's pixels from the picture, without its label strip", () => {
    // 135 px high: the strip's 19 px go.
    expect(tilePixels(mv[1]!, 960, 540)).toEqual([240, 270, 240, 116]);
    expect(tilePixels({ ...mv[1]!, label: false }, 960, 540)).toEqual([240, 270, 240, 135]);
    // Too small to cut: the strip stays.
    expect(tilePixels({ ...mv[1]!, rect: [0, 0, 0.05, 0.05] }, 960, 540)).toEqual([0, 0, 48, 27]);
  });
});
