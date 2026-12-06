// The collision dialog's logic (crates/protocol/README.md, "Vesper packages": the collision
// model), shared by Import ▸ Codex Export File…, File ▸ Send to… and Import ▸ ProPresenter
// Library…: a preview's documents by class; each conflict asked in turn (Replace / Keep
// existing / Keep both, or Replace all / Skip all for the ones left); the same-name documents
// listed with their default, each changeable; a re-import's documents deleted here since the
// last import, each not restored unless ticked; then the apply's choices. Immutable: each step
// answers a new state. Unit tested.

import type { ApplyPackage, CollisionChoice, PackageDecision, PackagePreviewItem } from "$protocol";

/** Who asks: an import keeps the collection's own by default, Send to offers Replace first. */
export type CollisionMode = "import" | "send";

export interface CollisionState {
  /** The conflicts, in the order asked (by kind, then name). */
  conflicts: PackagePreviewItem[];
  /** The same-name documents. */
  sameName: PackagePreviewItem[];
  /** A re-import's documents deleted here since the last import (not restored unless chosen). */
  deleted: PackagePreviewItem[];
  /** The choices made (key: `kind:id`). */
  choices: Readonly<Record<string, CollisionChoice>>;
  /** How many conflicts were answered (the next one asked is `conflicts[asked]`). */
  asked: number;
}

/** An item's key in `choices`. */
export const itemKey = (i: Pick<PackagePreviewItem, "kind" | "id">) => `${i.kind}:${i.id}`;

/** The choice highlighted for a conflict (the primary button). */
export function suggested(mode: CollisionMode): CollisionChoice {
  return mode === "send" ? "replace" : "keepExisting";
}

/** The buttons' and lists' words. */
export const CHOICE_LABEL: Record<CollisionChoice, string> = {
  replace: "Replace",
  keepExisting: "Keep existing",
  keepBoth: "Keep both",
};

/** A same-name item's words: Skip rather than Keep existing (it is another document). A library
 *  kept is its presentations going into the one here. */
export function sameNameLabel(i: Pick<PackagePreviewItem, "kind">, c: CollisionChoice): string {
  if (c === "keepExisting") return i.kind === "library" ? "Use the one here" : "Skip";
  return CHOICE_LABEL[c];
}

/** The kinds' words in a question ("The presentation “Lanterns” is different here"). */
export const KIND_WORD: Partial<Record<PackagePreviewItem["kind"], string>> = {
  presentation: "presentation",
  playlistNode: "playlist",
  library: "library",
  theme: "theme",
  mediaAsset: "media item",
  mediaBin: "media bin",
  globalGroup: "group",
  timer: "timer",
  message: "message",
  prop: "prop",
  stageLayout: "stage layout",
  clearGroup: "clear group",
  macro: "macro",
  look: "look",
  mask: "mask",
  audioInput: "audio input",
};

const ORDER: PackagePreviewItem["kind"][] = [
  "playlistNode",
  "presentation",
  "library",
  "theme",
  "mediaAsset",
  "mediaBin",
  "globalGroup",
  "timer",
  "message",
  "prop",
  "stageLayout",
  "clearGroup",
  "macro",
  "look",
  "mask",
  "audioInput",
];
const byKindName = (a: PackagePreviewItem, b: PackagePreviewItem) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || (a.name ?? "").localeCompare(b.name ?? "");

/** The state for a preview's items: nothing chosen yet. */
export function collisionState(items: PackagePreviewItem[]): CollisionState {
  return {
    conflicts: items.filter((i) => i.class === "conflict").sort(byKindName),
    sameName: items.filter((i) => i.class === "sameName").sort(byKindName),
    deleted: items.filter((i) => i.class === "deletedHere").sort(byKindName),
    choices: {},
    asked: 0,
  };
}

/** The conflict asked now, or null when every one was answered. */
export function currentConflict(s: CollisionState): PackagePreviewItem | null {
  return s.conflicts[s.asked] ?? null;
}

/** Every conflict was answered (the apply may go). */
export function settled(s: CollisionState): boolean {
  return s.asked >= s.conflicts.length;
}

/** The conflict asked now answered with `c`; the next one is asked. */
export function choose(s: CollisionState, c: CollisionChoice): CollisionState {
  const cur = currentConflict(s);
  if (!cur) return s;
  return { ...s, choices: { ...s.choices, [itemKey(cur)]: c }, asked: s.asked + 1 };
}

/** Replace all / Skip all: every conflict not answered yet. */
export function chooseRest(s: CollisionState, c: CollisionChoice): CollisionState {
  const choices = { ...s.choices };
  for (const i of s.conflicts.slice(s.asked)) choices[itemKey(i)] = c;
  return { ...s, choices, asked: s.conflicts.length };
}

/** Back to the previous conflict (its answer is asked again). */
export function back(s: CollisionState): CollisionState {
  if (s.asked === 0) return s;
  const prev = s.conflicts[s.asked - 1]!;
  const choices = { ...s.choices };
  delete choices[itemKey(prev)];
  return { ...s, choices, asked: s.asked - 1 };
}

/** Every conflict asked again (the same-name choices stay). */
export function restart(s: CollisionState): CollisionState {
  const choices = { ...s.choices };
  for (const i of s.conflicts) delete choices[itemKey(i)];
  return { ...s, choices, asked: 0 };
}

/** A same-name item's choice now (its own, else the server's default). */
export function sameNameChoice(s: CollisionState, i: PackagePreviewItem): CollisionChoice {
  return s.choices[itemKey(i)] ?? i.defaultChoice ?? "keepBoth";
}

/** A same-name item's choice changed. */
export function setSameName(s: CollisionState, i: PackagePreviewItem, c: CollisionChoice): CollisionState {
  return { ...s, choices: { ...s.choices, [itemKey(i)]: c } };
}

/** The choices a same-name item offers (its default first). */
export function sameNameOptions(i: PackagePreviewItem): CollisionChoice[] {
  const all: CollisionChoice[] = ["keepBoth", "replace", "keepExisting"];
  const d = i.defaultChoice ?? "keepBoth";
  return [d, ...all.filter((c) => c !== d)];
}

/** Whether a document deleted here is to be restored (ticked; not by default). */
export function restoring(s: CollisionState, i: PackagePreviewItem): boolean {
  return s.choices[itemKey(i)] === "replace";
}

/** A document deleted here ticked (restored by the import) or not. */
export function setRestore(s: CollisionState, i: PackagePreviewItem, on: boolean): CollisionState {
  const choices = { ...s.choices };
  if (on) choices[itemKey(i)] = "replace";
  else delete choices[itemKey(i)];
  return { ...s, choices };
}

/** How the conflicts were answered: "2 replaced, 1 kept both" (empty: none asked). */
export function answeredText(s: CollisionState): string {
  const n: Record<CollisionChoice, number> = { replace: 0, keepExisting: 0, keepBoth: 0 };
  for (const i of s.conflicts.slice(0, s.asked)) {
    const c = s.choices[itemKey(i)];
    if (c) n[c] += 1;
  }
  const parts: string[] = [];
  if (n.replace) parts.push(`${n.replace} to replace`);
  if (n.keepExisting) parts.push(`${n.keepExisting} kept as they are`);
  if (n.keepBoth) parts.push(`${n.keepBoth} kept both`);
  return parts.join(", ");
}

/** The apply's choices: one decision per conflict and per same-name item (nothing left to the
 *  server's defaults but what the user saw). */
export function applyChoices(s: CollisionState): Pick<ApplyPackage, "decisions"> {
  const decisions: PackageDecision[] = [];
  for (const i of s.conflicts) {
    const c = s.choices[itemKey(i)];
    if (c) decisions.push({ kind: i.kind, id: i.id, choice: c });
  }
  for (const i of s.sameName) decisions.push({ kind: i.kind, id: i.id, choice: sameNameChoice(s, i) });
  for (const i of s.deleted) if (restoring(s, i)) decisions.push({ kind: i.kind, id: i.id, choice: "replace" });
  return decisions.length ? { decisions } : {};
}
