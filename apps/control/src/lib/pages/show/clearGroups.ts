// The clear group editor's logic (the bottom bin's Clear Groups tab, ClearGroupsPanel): what a
// group can clear (the `ClearTarget` list, in order: a layer, and for slides and "everything"
// the destination), each target's words, adding / removing / moving targets, the icons and
// tints offered, a free name, and the sort key that moves a group up or down. Plain TypeScript,
// unit tested. The documents are the server's (`/clear-groups`, crates/protocol/README.md).

import type { ClearGroupEntry, ClearLayer, ClearTarget, Color } from "$protocol";
import { movedKeys, type KeyChange } from "../screens/looks";

/** One thing a group can clear, as the editor offers it. */
export interface TargetOption {
  /** Its key (`layer` or `layer:destination`). */
  key: string;
  label: string;
  target: ClearTarget;
}

/** What a group can clear, in the order the editor lists them. */
export const TARGET_OPTIONS: TargetOption[] = [
  { key: "all", label: "Everything", target: { layer: "all" } },
  { key: "all:announcements", label: "Everything on Announcements", target: { layer: "all", destination: "announcements" } },
  { key: "slide", label: "Slide", target: { layer: "slide" } },
  { key: "slide:announcements", label: "Announcements slide", target: { layer: "slide", destination: "announcements" } },
  { key: "media", label: "Media", target: { layer: "media" } },
  { key: "videoInput", label: "Video input", target: { layer: "videoInput" } },
  { key: "announcements", label: "Announcements", target: { layer: "announcements" } },
  { key: "props", label: "Props", target: { layer: "props" } },
  { key: "messages", label: "Messages", target: { layer: "messages" } },
  { key: "audio", label: "Audio", target: { layer: "audio" } },
  { key: "audioEffects", label: "Sound cues", target: { layer: "audioEffects" } },
  { key: "mask", label: "Mask", target: { layer: "mask" } },
  { key: "timelines", label: "Timelines and auto-advance", target: { layer: "timelines" } },
];

/** A target's key (`layer`, or `layer:destination`). */
export function targetKey(t: ClearTarget): string {
  const layer: ClearLayer = t.layer ?? "all";
  return t.destination && t.destination !== "unknown" ? `${layer}:${t.destination}` : layer;
}

/** A target's words ("Everything", "Announcements slide"). */
export function targetLabel(t: ClearTarget): string {
  return TARGET_OPTIONS.find((o) => o.key === targetKey(t))?.label ?? (t.layer ?? "all");
}

/** The options not in `targets` yet. */
export function freeOptions(targets: ClearTarget[]): TargetOption[] {
  const taken = new Set(targets.map(targetKey));
  return TARGET_OPTIONS.filter((o) => !taken.has(o.key));
}

/** `targets` with the option `key` added last (unchanged when it is there or unknown). */
export function addTarget(targets: ClearTarget[], key: string): ClearTarget[] {
  const o = TARGET_OPTIONS.find((x) => x.key === key);
  if (!o || targets.some((t) => targetKey(t) === key)) return targets;
  return [...targets, { ...o.target }];
}

/** `targets` without the one at `i`. */
export function removeTarget(targets: ClearTarget[], i: number): ClearTarget[] {
  return targets.filter((_, k) => k !== i);
}

/** `targets` with the one at `i` moved one place up (`-1`) or down (`1`). */
export function moveTarget(targets: ClearTarget[], i: number, dir: -1 | 1): ClearTarget[] {
  const j = i + dir;
  if (i < 0 || j < 0 || i >= targets.length || j >= targets.length) return targets;
  const out = [...targets];
  [out[i], out[j]] = [out[j]!, out[i]!];
  return out;
}

/** The icons a group can show (the names ProPresenter's imported groups carry; none: the
 *  eraser). */
export const ICONS: { name: string; label: string }[] = [
  { name: "all", label: "Layers" },
  { name: "star", label: "Star" },
  { name: "sun", label: "Sun" },
  { name: "bell", label: "Bell" },
  { name: "play", label: "Play" },
  { name: "bulb", label: "Light bulb" },
  { name: "target", label: "Target" },
  { name: "arrow", label: "Arrow" },
  { name: "megahorn", label: "Megaphone" },
  { name: "heart", label: "Heart" },
  { name: "flower", label: "Flower" },
  { name: "cloud", label: "Cloud" },
  { name: "message", label: "Message" },
  { name: "audio", label: "Audio" },
  { name: "slide", label: "Slide" },
  { name: "exclamation", label: "Exclamation" },
  { name: "one", label: "1" },
  { name: "two", label: "2" },
  { name: "three", label: "3" },
  { name: "four", label: "4" },
];

/** The digit a number icon shows ("one" → "1"), or null. */
export function iconDigit(name: string | null | undefined): string | null {
  const n = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"].indexOf(name ?? "");
  return n < 0 ? null : String(n);
}

/** The tints offered (none: the default grey). */
export const TINTS: { label: string; color: Color }[] = [
  { label: "Red", color: { r: 0.86, g: 0.24, b: 0.24, a: 1 } },
  { label: "Orange", color: { r: 0.93, g: 0.52, b: 0.16, a: 1 } },
  { label: "Yellow", color: { r: 0.93, g: 0.78, b: 0.2, a: 1 } },
  { label: "Green", color: { r: 0.25, g: 0.7, b: 0.36, a: 1 } },
  { label: "Teal", color: { r: 0.16, g: 0.66, b: 0.7, a: 1 } },
  { label: "Blue", color: { r: 0.26, g: 0.5, b: 0.92, a: 1 } },
  { label: "Purple", color: { r: 0.6, g: 0.36, b: 0.86, a: 1 } },
  { label: "Pink", color: { r: 0.9, g: 0.36, b: 0.66, a: 1 } },
];

/** Whether two colours are the same tint (to two decimals). */
export function sameTint(a: Color | null | undefined, b: Color | null | undefined): boolean {
  if (!a || !b) return !a && !b;
  const q = (v: number | undefined) => Math.round((v ?? 1) * 100);
  return q(a.r) === q(b.r) && q(a.g) === q(b.g) && q(a.b) === q(b.b) && q(a.a) === q(b.a);
}

/** A free "Clear group N" name. */
export function freeName(groups: Pick<ClearGroupEntry, "name">[], base = "Clear group"): string {
  const taken = new Set(groups.map((g) => (g.name ?? "").trim().toLowerCase()));
  for (let n = 1; ; n++) if (!taken.has(`${base} ${n}`.toLowerCase())) return `${base} ${n}`;
}

/** The sort-key changes that move group `id` one place earlier (`-1`) or later (`1`), or null
 *  ([`movedKeys`]: one key, or fresh keys for the whole list when its neighbours' keys are
 *  equal or empty). */
export function movedKey(list: Pick<ClearGroupEntry, "id" | "sortKey">[], id: string, dir: -1 | 1): KeyChange[] | null {
  return movedKeys(list, id, dir);
}
