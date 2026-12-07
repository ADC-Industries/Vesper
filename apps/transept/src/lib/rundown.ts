// Rundowns, pure (unit tested): the Switcher's Rundown tab (each item's place: on air, held,
// next, done; the on-air item's elapsed and remaining time; the keys that step) and the Library's
// rundown editor (lengths typed as m:ss, items moved, the server's field errors placed).

import type { PutTranseptRundown, RundownItem, RundownState, TranseptRundown, TranseptScene, TranseptTransition } from "$protocol";

// ---------------------------------------------------------------- times

/** Seconds as `m:ss` (`h:mm:ss` from an hour). */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** The longest item, seconds (the server's `TRANSEPT_MAX_ITEM_SECONDS`). */
export const MAX_ITEM_SECONDS = 43_200;

/**
 * A length as typed: `90`, `1:30` or `1:02:30` → seconds; `""` → null (open-ended); anything
 * else, or outside 1 s – 12 h → undefined (not a length).
 */
export function parseLength(text: string): number | null | undefined {
  const t = text.trim();
  if (!t) return null;
  if (!/^\d+(:\d{1,2}){0,2}$/.test(t)) return undefined;
  const parts = t.split(":").map(Number);
  if (parts.slice(1).some((p) => p >= 60)) return undefined;
  const s = parts.reduce((acc, p) => acc * 60 + p, 0);
  return s >= 1 && s <= MAX_ITEM_SECONDS ? s : undefined;
}

/** A length for its field (`""`: none). */
export function lengthText(seconds: number | undefined | null): string {
  return seconds ? clock(seconds) : "";
}

/** The items' planned lengths added up (items without one count 0), and how many have none. */
export function totalLength(items: readonly Pick<RundownItem, "length">[]): { seconds: number; open: number } {
  return items.reduce((t, i) => (i.length ? { ...t, seconds: t.seconds + i.length } : { ...t, open: t.open + 1 }), { seconds: 0, open: 0 });
}

/** The on-air item's time at `now` (ms): elapsed, and with a length what's left (negative: over). */
export interface Timing {
  elapsed: number;
  remaining: number | null;
  over: boolean;
}

export function timing(state: Pick<RundownState, "onAirSince">, item: Pick<RundownItem, "length"> | undefined, now: number): Timing | null {
  if (state.onAirSince === undefined || !item) return null;
  const elapsed = Math.max(0, Math.floor((now - state.onAirSince) / 1000));
  if (!item.length) return { elapsed, remaining: null, over: false };
  const remaining = item.length - elapsed;
  return { elapsed, remaining, over: remaining < 0 };
}

/** What's left (or over) in words: `0:46 left`, `0:30 over`. */
export function remainingText(t: Timing): string {
  if (t.remaining === null) return "";
  return t.over ? `${clock(-t.remaining)} over` : `${clock(t.remaining)} left`;
}

// ---------------------------------------------------------------- the Switcher's list

/** An item's place in the show. */
export type ItemRole = "onAir" | "held" | "next" | "upNext" | "done" | null;

export interface ItemRow {
  item: RundownItem;
  /** 1-based. */
  n: number;
  role: ItemRole;
  sceneName: string;
}

/**
 * Each item with its place: `onAir` (its scene went to program), `held` (on air, but program
 * left its scene), `next` (gone to, its scene on preview: a take puts it on air), `upNext` (where
 * the next step goes, when nothing is cued past the on-air item), `done` (before the on-air one).
 */
export function itemRows(r: TranseptRundown, state: RundownState, scenes: readonly TranseptScene[]): ItemRow[] {
  const at = (id: string | undefined) => (id ? r.items.findIndex((i) => i.id === id) : -1);
  const onAir = at(state.onAir);
  const cued = state.cued !== state.onAir ? at(state.cued) : -1;
  const upNext = cued < 0 ? at(state.next) : -1;
  return r.items.map((item, i) => ({
    item,
    n: i + 1,
    sceneName: scenes.find((s) => s.id === item.scene)?.name ?? "Scene gone",
    role: i === onAir ? (state.held ? "held" : "onAir") : i === cued ? "next" : i === upNext ? "upNext" : onAir >= 0 && i < onAir ? "done" : null,
  }));
}

/** The tab's header: where the show is ("Item 3 of 8", "8 items"). */
export function positionText(r: TranseptRundown, state: RundownState): string {
  const i = state.onAir ? r.items.findIndex((x) => x.id === state.onAir) : -1;
  const n = r.items.length;
  return i >= 0 ? `Item ${i + 1} of ${n}` : `${n} item${n === 1 ? "" : "s"}`;
}

/** A rundown's name with its date, for pickers. */
export function rundownLabel(r: Pick<TranseptRundown, "name" | "date">): string {
  return r.date ? `${r.name} · ${r.date}` : r.name;
}

/** Where the rundown keys are pressed. */
export interface RundownKeyContext {
  key: string;
  /** The focus is in a text field, a select or an editable element. */
  typing: boolean;
  /** The rundown's list has the focus. */
  inList: boolean;
  ctrl?: boolean;
  alt?: boolean;
  meta?: boolean;
  shift?: boolean;
  inDialog?: boolean;
}

/**
 * The rundown's keys: Page Down / Page Up anywhere on the Switcher page (a presentation clicker
 * sends them), ↓ / ↑ while the list has the focus. Never while typing, in a dialog or with a
 * modifier; Space, Enter and 1–9 stay the switcher's.
 */
export function rundownKey(c: RundownKeyContext): "next" | "previous" | null {
  if (c.ctrl || c.alt || c.meta || c.shift || c.inDialog || c.typing) return null;
  if (c.key === "PageDown" || (c.inList && c.key === "ArrowDown")) return "next";
  if (c.key === "PageUp" || (c.inList && c.key === "ArrowUp")) return "previous";
  return null;
}

// ---------------------------------------------------------------- the editor

/** An item as the editor holds it: the length as typed, a key for the list. */
export interface DraftItem {
  key: string;
  id: string;
  title: string;
  scene: string;
  notes: string;
  length: string;
  transition: TranseptTransition | null;
}

export interface Draft {
  name: string;
  date: string;
  items: DraftItem[];
}

let keys = 0;
const newKey = () => `k${++keys}`;

export function draftOf(r: TranseptRundown): Draft {
  return {
    name: r.name,
    date: r.date ?? "",
    items: r.items.map((i) => ({ key: newKey(), id: i.id ?? "", title: i.title, scene: i.scene, notes: i.notes ?? "", length: lengthText(i.length), transition: i.transition ?? null })),
  };
}

/** A new item showing `scene`, titled as it. */
export function itemFromScene(scene: Pick<TranseptScene, "id" | "name">): DraftItem {
  return { key: newKey(), id: "", title: scene.name, scene: scene.id, notes: "", length: "", transition: null };
}

/** `items` with the one at `from` moved to `to` (a drop's index, before the move). */
export function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  const out = items.slice();
  if (from < 0 || from >= out.length) return out;
  const [it] = out.splice(from, 1);
  const at = Math.max(0, Math.min(out.length, to > from ? to - 1 : to));
  out.splice(at, 0, it!);
  return out;
}

/** The draft's own errors before saving, keyed as the server's fields (`name`, `items[2].length`). */
export function draftErrors(d: Draft, scenes: readonly Pick<TranseptScene, "id">[]): Record<string, string> {
  const e: Record<string, string> = {};
  const name = d.name.trim();
  if (!name || [...name].length > 64) e.name = "A rundown's name is 1–64 characters";
  if (d.date.trim() && !/^\d{4}-\d{2}-\d{2}$/.test(d.date.trim())) e.date = "A date is YYYY-MM-DD";
  d.items.forEach((it, i) => {
    const t = it.title.trim();
    if (!t || [...t].length > 100) e[`items[${i}].title`] = "A title is 1–100 characters";
    if (!scenes.some((s) => s.id === it.scene)) e[`items[${i}].scene`] = "Pick one of the scenes";
    if (parseLength(it.length) === undefined) e[`items[${i}].length`] = "A length like 3:30 (12 hours at most), or empty";
    if ([...it.notes].length > 2000) e[`items[${i}].notes`] = "Notes are at most 2000 characters";
  });
  return e;
}

/** The request for a draft (call once `draftErrors` is empty). */
export function toPut(d: Draft): PutTranseptRundown {
  const date = d.date.trim();
  return {
    name: d.name.trim(),
    ...(date ? { date } : {}),
    items: d.items.map((it) => {
      const length = parseLength(it.length);
      return {
        ...(it.id ? { id: it.id } : {}),
        title: it.title.trim(),
        scene: it.scene,
        notes: it.notes,
        ...(length ? { length } : {}),
        ...(it.transition ? { transition: it.transition } : {}),
      };
    }),
  };
}

/** A server's `field` for the editor: `items[2].transition.durationMs` → `items[2].transition`. */
export function editorField(field: string | null | undefined): string | null {
  if (!field) return null;
  const m = /^(items\[\d+\]\.(?:title|scene|notes|length|transition))/.exec(field);
  if (m) return m[1]!;
  return field === "name" || field === "date" ? field : null;
}

/** The item transitions the editor offers (a luma wipe needs a pattern: set it in the switcher). */
export const ITEM_TRANSITIONS: { value: string; label: string }[] = [
  { value: "", label: "Switcher's own" },
  { value: "cut", label: "Cut" },
  { value: "mix", label: "Mix" },
  { value: "fade", label: "Fade through black" },
  { value: "wipeLeft", label: "Wipe left" },
  { value: "wipeRight", label: "Wipe right" },
  { value: "wipeUp", label: "Wipe up" },
  { value: "wipeDown", label: "Wipe down" },
  { value: "wipeCircle", label: "Wipe circle" },
];

/** The item's transition for a choice (`""`: none; the length kept, 1 s for a new one). */
export function transitionFor(kind: string, was: TranseptTransition | null): TranseptTransition | null {
  if (!kind) return null;
  return { kind: kind as TranseptTransition["kind"], durationMs: was?.durationMs ?? 1000 };
}
