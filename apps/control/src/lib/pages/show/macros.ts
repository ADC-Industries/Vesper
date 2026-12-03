// The Macros tab's logic (the Show page's bottom bin, MacrosPanel): macro collections (names on
// each macro: a collection exists while a macro is in it), which macros a view shows, Add To /
// Move To, copies for Copy / Paste / Duplicate (fresh IDs), the icons offered, and the macro
// context menu (ProPresenter's items: Add To, Move To, Rename, Change Color, Change Icon,
// Trigger on Startup, Add Action, Add Media Action, Cut / Copy / Paste / Duplicate / Delete).
// Plain TypeScript, unit tested. The documents are the server's (`/macros`).

import type { ActionKind, Color, Macro, MacroEntry } from "$protocol";
import type { MenuItem } from "../../shell/menu";
import { movedKeys, type KeyChange } from "../screens/looks";

/** The view showing every macro. */
export const ALL = "";

/** A collection name as compared (case-insensitive). */
const key = (n: string) => n.trim().toLowerCase();

/** The collections (names as first written, alphabetical) with how many macros each holds. */
export function collectionsOf(macros: Pick<Macro, "collections">[]): { name: string; count: number }[] {
  const by = new Map<string, { name: string; count: number }>();
  for (const m of macros)
    for (const c of m.collections ?? []) {
      const e = by.get(key(c));
      if (e) e.count++;
      else by.set(key(c), { name: c, count: 1 });
    }
  return [...by.values()].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
}

/** Whether `m` is in collection `name`. */
export function isIn(m: Pick<Macro, "collections">, name: string): boolean {
  return (m.collections ?? []).some((c) => key(c) === key(name));
}

/** The macros a view shows, in their order (`ALL`: every one). */
export function inView<T extends Pick<Macro, "collections">>(macros: T[], view: string): T[] {
  return view === ALL ? macros : macros.filter((m) => isIn(m, view));
}

/** Its collections with `name` added (unchanged when it is there). */
export function addedTo(m: Pick<Macro, "collections">, name: string): string[] {
  const cur = m.collections ?? [];
  const n = name.trim();
  return !n || isIn(m, n) ? cur : [...cur, n];
}

/** Its collections after a move to `name` from the view `from` (`ALL`: out of every other
 *  collection; a collection: that one replaced). */
export function movedTo(m: Pick<Macro, "collections">, name: string, from: string): string[] {
  const n = name.trim();
  if (!n) return m.collections ?? [];
  if (from === ALL) return [n];
  const rest = (m.collections ?? []).filter((c) => key(c) !== key(from) && key(c) !== key(n));
  return [...rest, n];
}

/** Its collections without `name`. */
export function removedFrom(m: Pick<Macro, "collections">, name: string): string[] {
  return (m.collections ?? []).filter((c) => key(c) !== key(name));
}

/** Its collections with `from` renamed `to` (merged when it is in `to` already). */
export function renamedIn(m: Pick<Macro, "collections">, from: string, to: string): string[] {
  const out: string[] = [];
  for (const c of m.collections ?? []) {
    const n = key(c) === key(from) ? to.trim() : c;
    if (!out.some((x) => key(x) === key(n))) out.push(n);
  }
  return out;
}

/** A free "Macro N" name. */
export function freeName(macros: Pick<Macro, "name">[], base = "Macro"): string {
  const taken = new Set(macros.map((m) => (m.name ?? "").trim().toLowerCase()));
  for (let n = 1; ; n++) if (!taken.has(`${base} ${n}`.toLowerCase())) return `${base} ${n}`;
}

/** A copy's name: "Walk-in copy", "Walk-in copy 2", … */
export function copyName(name: string, macros: Pick<Macro, "name">[]): string {
  const taken = new Set(macros.map((m) => (m.name ?? "").trim().toLowerCase()));
  const base = `${name.trim() || "Macro"} copy`;
  if (!taken.has(base.toLowerCase())) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base} ${n}`.toLowerCase())) return `${base} ${n}`;
}

/** A macro to create from `m` (Paste, Duplicate): fresh IDs for it (unless `keepId`, a cut
 *  macro coming back: actions naming it keep working) and its actions, last in the list. */
export function copyOf(m: Macro | MacroEntry, newId: () => string, opts: { name?: string; keepId?: boolean; collections?: string[] } = {}): Partial<Macro> {
  const { revision: _r, sortKey: _s, schemaVersion: _v, ...rest } = m as MacroEntry;
  return {
    ...rest,
    id: opts.keepId ? m.id : newId(),
    name: opts.name ?? m.name,
    ...(opts.collections ? { collections: opts.collections } : {}),
    actions: (m.actions ?? []).map((a) => ({ ...a, id: opts.keepId ? a.id : newId() })),
  };
}

/** The sort-key changes that move macro `id` one place earlier (`-1`) or later (`1`), or null
 *  ([`movedKeys`]: one key, or fresh keys for the whole list when its neighbours' keys are
 *  equal or empty). */
export function movedKey(list: Pick<Macro, "id" | "sortKey">[], id: string, dir: -1 | 1): KeyChange[] | null {
  return movedKeys(list, id, dir);
}

/** The icons a macro can show (ProPresenter's names; none: the default). */
export const MACRO_ICONS: { name: string; label: string }[] = [
  ...["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "zero"].map((n, i) => ({ name: n, label: String((i + 1) % 10) })),
  { name: "arrow", label: "Arrow" },
  { name: "audio", label: "Audio" },
  { name: "bell", label: "Bell" },
  { name: "bulb", label: "Light bulb" },
  { name: "cloud", label: "Cloud" },
  { name: "cupcake", label: "Cake" },
  { name: "exclamation", label: "Exclamation" },
  { name: "flask", label: "Flask" },
  { name: "flower", label: "Flower" },
  { name: "glasses", label: "Glasses" },
  { name: "hashtag", label: "Hashtag" },
  { name: "hat", label: "Crown" },
  { name: "heart", label: "Heart" },
  { name: "megaphone", label: "Megaphone" },
  { name: "message", label: "Message" },
  { name: "paperclip", label: "Paperclip" },
  { name: "play", label: "Play" },
  { name: "slide", label: "Slide" },
  { name: "star", label: "Star" },
  { name: "sun", label: "Sun" },
  { name: "sunglasses", label: "Sunglasses" },
  { name: "target", label: "Target" },
  { name: "timer", label: "Timer" },
  { name: "videoInput", label: "Video input" },
  { name: "xClear", label: "Clear" },
  ...[..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"].map((l) => ({ name: `letter${l}`, label: l })),
];

/** The character a digit or letter icon shows ("three" → "3", "letterQ" → "Q"), or null. */
export function iconText(name: string | null | undefined): string | null {
  if (!name) return null;
  const d = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"].indexOf(name);
  if (d >= 0) return String(d);
  const m = /^letter([A-Z])$/.exec(name);
  return m ? m[1]! : null;
}

/** The colours offered (none: the default). */
export const MACRO_COLORS: { label: string; color: Color }[] = [
  { label: "Red", color: { r: 0.8, g: 0.22, b: 0.22, a: 1 } },
  { label: "Orange", color: { r: 0.9, g: 0.5, b: 0.15, a: 1 } },
  { label: "Yellow", color: { r: 0.88, g: 0.74, b: 0.18, a: 1 } },
  { label: "Green", color: { r: 0.22, g: 0.62, b: 0.32, a: 1 } },
  { label: "Teal", color: { r: 0.14, g: 0.58, b: 0.62, a: 1 } },
  { label: "Blue", color: { r: 0.05, g: 0.2, b: 0.4, a: 1 } },
  { label: "Sky", color: { r: 0.24, g: 0.48, b: 0.88, a: 1 } },
  { label: "Purple", color: { r: 0.5, g: 0.28, b: 0.78, a: 1 } },
  { label: "Pink", color: { r: 0.86, g: 0.32, b: 0.6, a: 1 } },
  { label: "Grey", color: { r: 0.4, g: 0.42, b: 0.46, a: 1 } },
];

/** Whether two colours are the same (to two decimals). */
export function sameColor(a: Color | null | undefined, b: Color | null | undefined): boolean {
  if (!a || !b) return !a && !b;
  const q = (v: number | undefined) => Math.round((v ?? 1) * 100);
  return q(a.r) === q(b.r) && q(a.g) === q(b.g) && q(a.b) === q(b.b) && q(a.a) === q(b.a);
}

/** What the macro context menu does (MacrosPanel wires them). */
export interface MacroMenuActions {
  addTo: (name: string) => void;
  moveTo: (name: string) => void;
  newCollection: (move: boolean) => void;
  removeFromView?: () => void;
  rename: () => void;
  setColor: (c: Color | null) => void;
  changeIcon: () => void;
  toggleStartup: () => void;
  addAction: MenuItem[];
  fromMedia: () => void;
  videoStream: MenuItem[];
  edit: () => void;
  cut: () => void;
  copy: () => void;
  paste: (() => void) | null;
  duplicate: () => void;
  remove: () => void;
}

/** Why Add Media Action ▸ Audio Stream… is greyed. */
export const AUDIO_STREAM_UNAVAILABLE = "Vesper doesn't play audio streams or audio inputs yet";

/** The macro context menu (ProPresenter's items, in its order). `view`: the collection shown
 *  (`ALL`: every macro); `all`: every collection's name. */
export function macroMenu(m: Macro, view: string, all: string[], a: MacroMenuActions): MenuItem[] {
  let n = 0;
  const item = (label: string, run: () => void, extra: Partial<Extract<MenuItem, { type: "item" }>> = {}): MenuItem => ({ type: "item", id: `m${n++}`, label, run, ...extra });
  const others = all.filter((c) => !isIn(m, c));
  const moveTargets = all.filter((c) => view === ALL || c.toLowerCase() !== view.toLowerCase());
  return [
    item("Edit Actions…", a.edit),
    { type: "separator" },
    { type: "item", id: "addTo", label: "Add To", submenu: [...others.map((c) => item(c, () => a.addTo(c))), ...(others.length ? [{ type: "separator" } as MenuItem] : []), item("New Collection…", () => a.newCollection(false))] },
    {
      type: "item",
      id: "moveTo",
      label: "Move To",
      submenu: [...moveTargets.map((c) => item(c, () => a.moveTo(c))), ...(moveTargets.length ? [{ type: "separator" } as MenuItem] : []), item("New Collection…", () => a.newCollection(true))],
    },
    ...(view !== ALL && a.removeFromView ? [item(`Remove from “${view}”`, a.removeFromView)] : []),
    { type: "separator" },
    item("Rename…", a.rename),
    {
      type: "item",
      id: "color",
      label: "Change Color",
      submenu: [item("None", () => a.setColor(null), { checked: !m.color }), { type: "separator" }, ...MACRO_COLORS.map((c) => item(c.label, () => a.setColor(c.color), { checked: sameColor(m.color, c.color) }))],
    },
    item("Change Icon…", a.changeIcon),
    item("Trigger on Startup", a.toggleStartup, { checked: !!m.runOnStartup }),
    { type: "separator" },
    { type: "item", id: "addAction", label: "Add Action", submenu: a.addAction },
    {
      type: "item",
      id: "addMedia",
      label: "Add Media Action",
      submenu: [
        item("From Media Bin…", a.fromMedia),
        a.videoStream.length ? { type: "item", id: "video", label: "Video Stream…", submenu: a.videoStream } : { type: "item", id: "video", label: "Video Stream…", disabled: true, title: "There are no video inputs" },
        { type: "item", id: "audio", label: "Audio Stream…", disabled: true, title: AUDIO_STREAM_UNAVAILABLE },
      ],
    },
    { type: "separator" },
    item("Cut", a.cut, { shortcut: "Ctrl+X" }),
    item("Copy", a.copy, { shortcut: "Ctrl+C" }),
    a.paste ? item("Paste", a.paste, { shortcut: "Ctrl+V" }) : { type: "item", id: "paste", label: "Paste", shortcut: "Ctrl+V", disabled: true, title: "Nothing copied" },
    item("Duplicate", a.duplicate, { shortcut: "Ctrl+D" }),
    { type: "separator" },
    item("Delete", a.remove, { shortcut: "Delete" }),
  ];
}

/** The keyboard shortcut a key press is in the macro grid (null: none). */
export function macroKey(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): "cut" | "copy" | "paste" | "duplicate" | "delete" | "palette" | null {
  const mod = e.ctrlKey || e.metaKey;
  if (e.altKey && !mod && e.key.toLowerCase() === "a") return "palette";
  if (e.altKey || e.shiftKey) return null;
  if (!mod) return e.key === "Delete" ? "delete" : null;
  switch (e.key.toLowerCase()) {
    case "x":
      return "cut";
    case "c":
      return "copy";
    case "v":
      return "paste";
    case "d":
      return "duplicate";
  }
  return null;
}

/** A media action for a picked bin item (its layer: audio for audio, else the background). */
export function mediaActionKind(asset: string, kind: string): ActionKind {
  return { type: "media", asset, layer: kind === "audio" ? "audio" : "background" };
}
