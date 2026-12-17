// The Library page's decisions, pure (unit tested): who may change what, the scene editor's
// geometry (drag, resize, snap, nudge, crop), the limits (16 layers with the global ones, scenes
// nested 4 deep), the requests' bodies, the server's field errors put on the right layer, the
// inputs' forms and words, and the multiview tile a thumbnail is cut from.

import type {
  LayerSource,
  MultiviewTile,
  PutTranseptInput,
  PutTranseptScene,
  SceneLayer,
  SiteRole,
  TitleStyle,
  TranseptCameraEntry,
  TranseptInputEntry,
  TranseptInputSource,
  TranseptScene,
} from "$protocol";

// ---------------------------------------------------------------- limits (protocol constants)

/** Layers in a scene, the global layers counted (`TRANSEPT_MAX_LAYERS`). */
export const MAX_LAYERS = 16;
/** Global layers (`TRANSEPT_MAX_GLOBAL_LAYERS`). */
export const MAX_GLOBAL_LAYERS = 8;
/** Scenes inside scenes (`TRANSEPT_MAX_NESTING`). */
export const MAX_NESTING = 4;
export const MAX_INPUTS = 64;
export const MAX_SCENES = 64;
/** A layer's fade, seconds (`TRANSEPT_MAX_FADE_S`, `TRANSEPT_DEFAULT_FADE_S`). */
export const MAX_FADE_S = 10;
export const DEFAULT_FADE_S = 0.5;
/** The safe area's inset, a fraction of the frame on each side. */
export const SAFE_INSET = 0.05;

// ---------------------------------------------------------------- roles

export interface LibraryRights {
  /** Set up inputs besides titles, and global layers (admins). */
  edit: boolean;
  /** Make and change scenes and titles, the collection's documents (operators and admins). */
  scenes: boolean;
  /** Show and hide layers, change a title's text (operators and admins). */
  live: boolean;
}

export function libraryRights(role: SiteRole): LibraryRights {
  const operates = role === "admin" || role === "operator";
  return { edit: role === "admin", scenes: operates, live: operates };
}

// ---------------------------------------------------------------- geometry

/** `[x, y, w, h]`, fractions of the frame. */
export type Rect = [number, number, number, number];
/** `[x0, y0, x1, y1]`, fractions of the source. */
export type Crop = [number, number, number, number];

export const FULL: Rect = [0, 0, 1, 1];
export const NO_CROP: Crop = [0, 0, 1, 1];
/** The smallest a layer is drawn, a fraction of the frame. */
export const MIN_SIZE = 0.02;
/** How far past the frame a layer may go: at least this much of it stays inside. */
export const KEEP_INSIDE = 0.02;
/** How near (a fraction of the frame) an edge or centre snaps. */
export const SNAP = 0.012;

const round = (v: number) => Math.round(v * 10000) / 10000;

/** The lines edges and centres snap to: the frame's edges and centre, and the safe area. */
export function snapLines(safe: boolean): number[] {
  return safe ? [0, SAFE_INSET, 0.5, 1 - SAFE_INSET, 1] : [0, 0.5, 1];
}

/** The nearest line within `tol` of `v`, else null. */
export function nearest(v: number, lines: readonly number[], tol = SNAP): number | null {
  let best: number | null = null;
  for (const l of lines) if (Math.abs(l - v) <= tol && (best === null || Math.abs(l - v) < Math.abs(best - v))) best = l;
  return best;
}

/** Keeps a rectangle drawable: no smaller than MIN_SIZE, at most 4 frames wide, partly in the frame. */
export function clampRect([x, y, w, h]: Rect): Rect {
  w = Math.min(4, Math.max(MIN_SIZE, w));
  h = Math.min(4, Math.max(MIN_SIZE, h));
  x = Math.min(1 - KEEP_INSIDE, Math.max(KEEP_INSIDE - w, x));
  y = Math.min(1 - KEEP_INSIDE, Math.max(KEEP_INSIDE - h, y));
  return [round(x), round(y), round(w), round(h)];
}

/**
 * A layer dragged by (dx, dy) from where it was: its left edge, centre or right edge (and top,
 * middle, bottom) snaps to the nearest line (`lines`, empty: no snap, e.g. Alt held).
 */
export function moveRect(start: Rect, dx: number, dy: number, lines: readonly number[] = []): Rect {
  const [, , w, h] = start;
  const snapAxis = (pos: number, size: number) => {
    for (const [edge, off] of [
      [pos, 0],
      [pos + size / 2, size / 2],
      [pos + size, size],
    ] as const) {
      const n = nearest(edge, lines);
      if (n !== null) return n - off;
    }
    return pos;
  };
  return clampRect([snapAxis(start[0] + dx, w), snapAxis(start[1] + dy, h), w, h]);
}

/** Which handle is dragged: the corners and the edges' middles. */
export type Handle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";
export const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/**
 * A layer resized by dragging `handle` by (dx, dy): the moving edges snap to the lines; with
 * `keepAspect` (Shift, or a corner of a full-frame layer) the shape stays, by the wider change.
 */
export function resizeRect(start: Rect, handle: Handle, dx: number, dy: number, lines: readonly number[] = [], keepAspect = false): Rect {
  let [x0, y0] = start;
  let x1 = start[0] + start[2];
  let y1 = start[1] + start[3];
  const snap = (v: number) => nearest(v, lines) ?? v;
  if (handle.includes("w")) x0 = Math.min(snap(x0 + dx), x1 - MIN_SIZE);
  if (handle.includes("e")) x1 = Math.max(snap(x1 + dx), x0 + MIN_SIZE);
  if (handle.includes("n")) y0 = Math.min(snap(y0 + dy), y1 - MIN_SIZE);
  if (handle.includes("s")) y1 = Math.max(snap(y1 + dy), y0 + MIN_SIZE);
  if (keepAspect && handle.length === 2 && start[3] > 0) {
    const aspect = start[2] / start[3];
    const w = x1 - x0;
    const h = y1 - y0;
    // The larger relative change wins; the edge opposite the handle stays put.
    if (w / start[2] >= h / start[3]) {
      const nh = w / aspect;
      if (handle.includes("n")) y0 = y1 - nh;
      else y1 = y0 + nh;
    } else {
      const nw = h * aspect;
      if (handle.includes("w")) x0 = x1 - nw;
      else x1 = x0 + nw;
    }
  }
  return clampRect([x0, y0, x1 - x0, y1 - y0]);
}

/** An arrow key's nudge: one pixel-ish step (1/200 of the frame), ten with Shift. */
export function nudgeRect(r: Rect, key: string, shift: boolean): Rect | null {
  const s = shift ? 0.05 : 0.005;
  const d: Record<string, [number, number]> = { ArrowLeft: [-s, 0], ArrowRight: [s, 0], ArrowUp: [0, -s], ArrowDown: [0, s] };
  const v = d[key];
  return v ? clampRect([r[0] + v[0], r[1] + v[1], r[2], r[3]]) : null;
}

/** The crop as insets in percent from each side (left, top, right, bottom), for the form. */
export function cropInsets(c: Crop | undefined): [number, number, number, number] {
  const [x0, y0, x1, y1] = c ?? NO_CROP;
  return [x0, y0, 1 - x1, 1 - y1].map((v) => Math.round(v * 1000) / 10) as [number, number, number, number];
}

/** Insets in percent back to a crop; null when they leave less than 2 % of the source. */
export function cropFromInsets([l, t, r, b]: [number, number, number, number]): Crop | null {
  const f = (v: number) => Math.min(100, Math.max(0, Number.isFinite(v) ? v : 0)) / 100;
  const c: Crop = [round(f(l)), round(f(t)), round(1 - f(r)), round(1 - f(b))];
  return c[2] - c[0] >= 0.02 && c[3] - c[1] >= 0.02 ? c : null;
}

/** Percent of the frame, for the position fields. */
export const pct = (v: number) => Math.round(v * 1000) / 10;

// ---------------------------------------------------------------- layers

/** A layer as the server sends it, every field filled. */
export type FullLayer = Required<SceneLayer>;

export function fullLayer(l: SceneLayer): FullLayer {
  return {
    id: l.id ?? 0,
    name: l.name ?? "",
    source: l.source,
    rect: l.rect ?? FULL,
    crop: l.crop ?? NO_CROP,
    opacity: l.opacity ?? 1,
    visible: l.visible ?? true,
    fade: l.fade ?? DEFAULT_FADE_S,
  };
}

/** A new layer showing `source` (full frame, or the lower third for a title). */
export function newLayer(source: LayerSource, name = ""): FullLayer {
  return fullLayer({ id: 0, name, source });
}

/** The layer as a request sends it (its id kept: `0` is a new one). */
export function layerBody(l: SceneLayer): SceneLayer {
  const f = fullLayer(l);
  return {
    id: f.id,
    name: f.name,
    source: f.source,
    rect: f.rect.map(round) as Rect,
    crop: f.crop.map(round) as Crop,
    opacity: round(f.opacity),
    visible: f.visible,
    fade: round(f.fade),
  };
}

/**
 * `PUT /scenes/{id}`'s body. Each layer the server has keeps the server's `visible`: operators
 * show and hide layers live, and a save must not undo that.
 */
export function sceneBody(name: string, layers: readonly SceneLayer[], server?: readonly SceneLayer[]): PutTranseptScene {
  return {
    name: name.trim(),
    layers: layers.map((l) => {
      const now = l.id ? server?.find((s) => s.id === l.id) : undefined;
      return layerBody(now ? { ...l, visible: now.visible ?? true } : l);
    }),
  };
}

/** The same layers (the editor's dirty check), ignoring `visible` (it changes live). */
export function sameLayers(a: readonly SceneLayer[], b: readonly SceneLayer[]): boolean {
  const norm = (ls: readonly SceneLayer[]) => JSON.stringify(ls.map((l) => ({ ...layerBody(l), visible: true })));
  return norm(a) === norm(b);
}

/** Room for another layer in a scene: its layers plus the global ones stay within 16. */
export function layerRoom(sceneLayers: number, globalLayers: number): number {
  return Math.max(0, MAX_LAYERS - sceneLayers - globalLayers);
}

/** Moves an item of a list (layers up and down, scenes dragged): a new list. */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  const out = list.slice();
  if (from < 0 || from >= out.length) return out;
  const [x] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(out.length, to)), 0, x as T);
  return out;
}

/** How deep a scene's nesting goes (1: no scene inside it). Unknown scenes count as leaves. */
export function nestingDepth(id: string, scenes: readonly TranseptScene[], seen: ReadonlySet<string> = new Set()): number {
  if (seen.has(id)) return Infinity;
  const sc = scenes.find((s) => s.id === id);
  if (!sc) return 1;
  const next = new Set(seen).add(id);
  let deepest = 0;
  for (const l of sc.layers) if (l.source.kind === "scene") deepest = Math.max(deepest, nestingDepth(l.source.scene, scenes, next));
  return 1 + deepest;
}

/** Does `id` show `target` (at any depth)? */
export function shows(id: string, target: string, scenes: readonly TranseptScene[], seen: Set<string> = new Set()): boolean {
  if (seen.has(id)) return false;
  seen.add(id);
  const sc = scenes.find((s) => s.id === id);
  return !!sc?.layers.some((l) => l.source.kind === "scene" && (l.source.scene === target || shows(l.source.scene, target, scenes, seen)));
}

/**
 * The scenes a layer of `editing` may show: never itself, never one that shows it (a loop),
 * and only those that keep the whole within 4 deep (counting the scenes that show `editing`).
 */
export function sceneChoices(editing: string | null, scenes: readonly TranseptScene[]): TranseptScene[] {
  const above = editing ? depthAbove(editing, scenes) : 0;
  return scenes.filter((s) => s.id !== editing && !(editing && shows(s.id, editing, scenes)) && above + 1 + nestingDepth(s.id, scenes) <= MAX_NESTING);
}

/** How many scenes sit above `id` at most (0: nothing shows it). */
function depthAbove(id: string, scenes: readonly TranseptScene[], seen: Set<string> = new Set()): number {
  if (seen.has(id)) return 0;
  seen.add(id);
  let best = 0;
  for (const s of scenes) if (s.layers.some((l) => l.source.kind === "scene" && l.source.scene === id)) best = Math.max(best, 1 + depthAbove(s.id, scenes, new Set(seen)));
  return best;
}

// ---------------------------------------------------------------- field errors

/** `layers[2].rect` → `{index: 2, field: "rect"}`; `name` → `{index: null, field: "name"}`. */
export function parseField(field: string | null | undefined): { index: number | null; field: string } | null {
  if (!field) return null;
  const m = /^layers\[(\d+)\](?:\.(.+))?$/.exec(field);
  if (m) return { index: Number(m[1]), field: m[2] ?? "layer" };
  return { index: null, field };
}

/** The properties panel's field a server field lands on (`source.camera` → `source`). */
export function propField(field: string): LayerProp {
  const head = field.split(/[.[]/)[0] ?? field;
  return (LAYER_PROPS as readonly string[]).includes(head) ? (head as LayerProp) : "layer";
}

export const LAYER_PROPS = ["name", "source", "rect", "crop", "opacity", "fade", "visible", "layer"] as const;
export type LayerProp = (typeof LAYER_PROPS)[number];

// ---------------------------------------------------------------- names and words

/** `base`, else `base 2`, `base 3`… (ignoring case). */
export function uniqueName(base: string, taken: readonly string[]): string {
  const t = new Set(taken.map((n) => n.toLowerCase()));
  if (!t.has(base.toLowerCase())) return base;
  for (let i = 2; ; i++) if (!t.has(`${base} ${i}`.toLowerCase())) return `${base} ${i}`;
}

export interface Names {
  cameras: readonly Pick<TranseptCameraEntry, "id" | "name">[];
  inputs: readonly Pick<TranseptInputEntry, "id" | "name" | "source">[];
  scenes: readonly Pick<TranseptScene, "id" | "name">[];
}

export const SOURCE_KINDS: { value: LayerSource["kind"]; label: string }[] = [
  { value: "camera", label: "Camera" },
  { value: "input", label: "Input" },
  { value: "scene", label: "Scene" },
  { value: "colour", label: "Colour" },
];

/** What a layer shows, for people: `Camera · Wide`, `Title · Speaker`, `#16285a`. */
export function sourceText(s: LayerSource, n: Names): string {
  switch (s.kind) {
    case "camera":
      return `Camera · ${n.cameras.find((c) => c.id === s.camera)?.name ?? "removed"}`;
    case "input": {
      const i = n.inputs.find((x) => x.id === s.input);
      return i ? `${INPUT_KIND_LABEL[i.source.kind]} · ${i.name}` : "Input · removed";
    }
    case "scene":
      return `Scene · ${n.scenes.find((x) => x.id === s.scene)?.name ?? "removed"}`;
    case "colour":
      return `Colour · ${s.colour}`;
  }
}

/** A layer's name: its own, else what it shows. */
export function layerName(l: SceneLayer, n: Names): string {
  if (l.name) return l.name;
  const s = l.source;
  if (s.kind === "camera") return n.cameras.find((c) => c.id === s.camera)?.name ?? "Camera";
  if (s.kind === "input") return n.inputs.find((x) => x.id === s.input)?.name ?? "Input";
  if (s.kind === "scene") return n.scenes.find((x) => x.id === s.scene)?.name ?? "Scene";
  return "Colour";
}

/** A source of `kind` to start a layer with: the first of its kind, else null (none to show). */
export function firstSource(kind: LayerSource["kind"], n: Names, editing: string | null, scenes: readonly TranseptScene[]): LayerSource | null {
  if (kind === "camera") return n.cameras[0] ? { kind, camera: n.cameras[0].id } : null;
  if (kind === "input") return n.inputs[0] ? { kind, input: n.inputs[0].id } : null;
  if (kind === "scene") {
    const s = sceneChoices(editing, scenes)[0];
    return s ? { kind, scene: s.id } : null;
  }
  return { kind: "colour", colour: "#16285a" };
}

// ---------------------------------------------------------------- inputs

export type InputKind = TranseptInputSource["kind"];

export const INPUT_KINDS: { value: InputKind; label: string; title: string }[] = [
  { value: "network", label: "Network", title: "An IDN source, or one compatible with NDI®" },
  { value: "still", label: "Still", title: "An image from Vesper's media library" },
  { value: "colour", label: "Colour", title: "A solid colour" },
  { value: "screen", label: "Screen", title: "One of this server's Vesper screens (lyrics, lower thirds), keyed" },
  { value: "title", label: "Title", title: "Text the switcher draws" },
  { value: "preset", label: "Camera preset", title: "A camera, moved to a preset when it goes to preview" },
];

export const INPUT_KIND_LABEL: Record<InputKind, string> = {
  network: "Network source",
  still: "Still",
  colour: "Colour",
  screen: "Vesper screen",
  title: "Title",
  preset: "Camera preset",
};

export const TITLE_STYLES: { value: TitleStyle; label: string }[] = [
  { value: "lowerThird", label: "Lower third" },
  { value: "centre", label: "Centre" },
  { value: "top", label: "Top" },
];

/** The input dialog's fields, every kind's at once (switching kind keeps what was typed). */
export interface InputForm {
  name: string;
  kind: InputKind;
  source: string;
  media: string;
  colour: string;
  screen: string;
  style: TitleStyle;
  text: string;
  subtext: string;
  font: string;
  /** "" : white. */
  textColour: string;
  /** "" : the style's band; "none": no band. */
  background: string;
  camera: string;
  preset: number;
}

export function newInputForm(kind: InputKind = "network"): InputForm {
  return {
    name: "",
    kind,
    source: "",
    media: "",
    colour: "#16285a",
    screen: "",
    style: "lowerThird",
    text: "",
    subtext: "",
    font: "",
    textColour: "",
    background: "",
    camera: "",
    preset: 1,
  };
}

export function inputFormFrom(i: Pick<TranseptInputEntry, "name" | "source">): InputForm {
  const f = { ...newInputForm(i.source.kind), name: i.name };
  const s = i.source;
  if (s.kind === "network") f.source = s.source;
  else if (s.kind === "still") f.media = s.media;
  else if (s.kind === "colour") f.colour = s.colour;
  else if (s.kind === "screen") f.screen = s.screen;
  else if (s.kind === "preset") ((f.camera = s.camera), (f.preset = s.preset));
  else {
    const t = s.title;
    Object.assign(f, { style: t.style, text: t.text, subtext: t.subtext, font: t.font, textColour: t.colour ?? "", background: t.background === "#00000000" ? "none" : (t.background ?? "") });
  }
  return f;
}

export type InputField = "name" | "source" | "media" | "colour" | "screen" | "text" | "subtext" | "font" | "camera" | "preset" | "textColour" | "background";
export type InputErrors = Partial<Record<InputField, string>>;

const HEX = /^#[0-9a-fA-F]{6}$/;
const HEXA = /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/;

/** The form's checks before saving (the server checks again; its `field` lands on the field). */
export function validateInput(f: InputForm, otherNames: readonly string[]): InputErrors {
  const e: InputErrors = {};
  const name = f.name.trim();
  if (!name) e.name = "Give the input a name.";
  else if ([...name].length > 64) e.name = "At most 64 characters.";
  else if (otherNames.some((n) => n.toLowerCase() === name.toLowerCase())) e.name = `There is an input named "${name}" already.`;
  if (f.kind === "network" && !f.source.trim()) e.source = "Pick a network source, or type its name or host:port.";
  if (f.kind === "still" && !f.media) e.media = "Pick an image.";
  if (f.kind === "colour" && !HEX.test(f.colour)) e.colour = "A colour is #rrggbb.";
  if (f.kind === "screen" && !f.screen) e.screen = "Pick a screen.";
  if (f.kind === "title") {
    if ([...f.text].length > 200) e.text = "At most 200 characters.";
    if ([...f.subtext].length > 200) e.subtext = "At most 200 characters.";
    if (f.textColour && !HEX.test(f.textColour)) e.textColour = "A colour is #rrggbb.";
    if (f.background && f.background !== "none" && !HEXA.test(f.background)) e.background = "A colour is #rrggbb or #rrggbbaa.";
  }
  if (f.kind === "preset") {
    if (!f.camera) e.camera = "Pick a camera.";
    if (!Number.isInteger(f.preset) || f.preset < 1 || f.preset > 16) e.preset = "A preset is 1–16.";
  }
  return e;
}

/** The request's body. */
export function inputBody(f: InputForm): PutTranseptInput {
  const name = f.name.trim();
  switch (f.kind) {
    case "network":
      return { name, source: { kind: "network", source: f.source.trim() } };
    case "still":
      return { name, source: { kind: "still", media: f.media } };
    case "colour":
      return { name, source: { kind: "colour", colour: f.colour.toLowerCase() } };
    case "screen":
      return { name, source: { kind: "screen", screen: f.screen } };
    case "preset":
      return { name, source: { kind: "preset", camera: f.camera, preset: f.preset } };
    case "title":
      return {
        name,
        source: {
          kind: "title",
          title: {
            style: f.style,
            text: f.text,
            subtext: f.subtext,
            font: f.font,
            ...(f.textColour ? { colour: f.textColour.toLowerCase() } : {}),
            ...(f.background ? { background: f.background === "none" ? "#00000000" : f.background.toLowerCase() } : {}),
          },
        },
      };
  }
}

/** The server's `field` (`source.media`, `source.title.text`, `name`) → the form's. */
export function inputFormField(field: string | null | undefined): InputField | null {
  if (!field) return null;
  if (field === "name") return "name";
  const last = field.split(".").pop() ?? "";
  const map: Record<string, InputField> = {
    source: "source",
    media: "media",
    colour: "colour",
    screen: "screen",
    text: "text",
    subtext: "subtext",
    font: "font",
    camera: "camera",
    preset: "preset",
    background: "background",
  };
  if (field.endsWith("title.colour")) return "textColour";
  return map[last] ?? null;
}

/** A line under an input's name: what it is and where from. */
export function inputDetail(s: TranseptInputSource, ctx: { cameras: readonly Pick<TranseptCameraEntry, "id" | "name">[]; screens?: readonly { id: string; name?: string }[]; media?: ReadonlyMap<string, string> }): string {
  switch (s.kind) {
    case "network":
      return s.source;
    case "still":
      return ctx.media?.get(s.media) ?? "Image";
    case "colour":
      return s.colour;
    case "screen":
      return ctx.screens?.find((x) => x.id === s.screen)?.name ?? "Screen";
    case "title":
      return s.title.text ? `"${s.title.text}"` : "No text yet";
    case "preset":
      return `${ctx.cameras.find((c) => c.id === s.camera)?.name ?? "Removed camera"} · preset ${s.preset}`;
  }
}

/** The scenes and global layers that show an input (what keeps it from being removed). */
export function inputUses(id: string, scenes: readonly TranseptScene[], globals: readonly SceneLayer[]): { scenes: TranseptScene[]; globals: SceneLayer[] } {
  const uses = (l: SceneLayer) => l.source.kind === "input" && l.source.input === id;
  return { scenes: scenes.filter((s) => s.layers.some(uses)), globals: globals.filter(uses) };
}

// ---------------------------------------------------------------- multiview thumbnails

/**
 * The multiview tile showing a scene or input (a camera's own scene: its camera's tile when the
 * scene has none), else null (a neutral tile is drawn instead).
 */
export function tileFor(kind: "scene" | "input" | "camera", id: string, multiview: readonly MultiviewTile[], scene?: Pick<TranseptScene, "camera">): MultiviewTile | null {
  return multiview.find((t) => t.kind === kind && t.id === id) ?? (scene?.camera ? (multiview.find((t) => t.kind === "camera" && t.id === scene.camera) ?? null) : null);
}

/**
 * The share of a labelled tile's height its label strip (along its bottom) takes, cut off the
 * thumbnails. The engine's exact strip size isn't in its public API: this errs on the generous
 * side (a thumbnail is drawn `object-fit: cover`, so a little picture lost is fine).
 */
export const LABEL_STRIP = 0.14;
/** A tile left shorter than this (pixels) keeps its strip: too small to cut. */
const MIN_CUT_HEIGHT = 24;

/** The pixels to cut from the multiview picture (`w` × `h`) for a tile, without its label strip when it has one and is big enough. */
export function tilePixels(t: Pick<MultiviewTile, "rect"> & { label?: boolean }, w: number, h: number): [number, number, number, number] {
  const [x, y, tw, th] = t.rect;
  let ph = Math.max(1, Math.round(th * h));
  const strip = t.label ? Math.round(ph * LABEL_STRIP) : 0;
  if (strip && ph - strip >= MIN_CUT_HEIGHT) ph -= strip;
  return [Math.round(x * w), Math.round(y * h), Math.max(1, Math.round(tw * w)), ph];
}
