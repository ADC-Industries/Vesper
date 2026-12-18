// Content choices between campuses and a delete's scope (crates/protocol/README.md, "Campuses":
// `GET /codex/content/choices`, "A delete's scope"): the plain-words sentences and the small
// rules the dialogs use. Plain TypeScript, unit tested.

import type { ChoiceSide, CollectionSync, ContentChoice, ContentChoices, DeleteContents, DocumentKind, HeldContent, MovedContents } from "$protocol";

/** A document waiting for a choice, or held, with its collection. */
export type ChoiceEntry =
  | { type: "choice"; collection: string; campuses: string[]; choice: ContentChoice }
  | { type: "held"; collection: string; held: HeldContent };

/** Every document that waits or is held, by its ID. */
export function choiceIndex(c: ContentChoices | null | undefined): Map<string, ChoiceEntry> {
  const out = new Map<string, ChoiceEntry>();
  for (const col of c?.collections ?? []) {
    for (const choice of col.choices) out.set(choice.id, { type: "choice", collection: col.collection, campuses: col.campuses, choice });
    for (const held of col.held) out.set(held.id, { type: "held", collection: col.collection, held });
  }
  return out;
}

/** "North", "North and South", "North, South and East". */
export function joinNames(names: readonly string[]): string {
  const n = names.filter((x) => x.trim());
  if (n.length <= 1) return n[0] ?? "";
  return `${n.slice(0, -1).join(", ")} and ${n[n.length - 1]}`;
}

/** The other campus of a choice, in words. */
export function campusOf(c: ContentChoice, campuses: readonly string[] = []): string {
  return c.by?.name?.trim() || (campuses.length === 1 ? campuses[0]! : "") || "another campus";
}

const KIND_WORDS: Partial<Record<DocumentKind, string>> = {
  presentation: "presentation",
  playlistNode: "playlist",
  theme: "theme",
  library: "library",
};

/** "presentation", "playlist"… */
export function kindWord(k: DocumentKind): string {
  return KIND_WORDS[k] ?? "item";
}

/** What happened, in one plain sentence. */
export function whySentence(c: ContentChoice, campuses: readonly string[] = []): string {
  const name = c.mine?.name ?? c.theirs?.name ?? "This";
  const at = campusOf(c, campuses);
  switch (c.why) {
    case "changedElsewhere":
      return `“${name}” was changed at ${at} while you changed it here.`;
    case "conflict":
      return `“${name}” was kept twice: once with your changes here and once with ${at}'s.`;
    case "bothCampuses":
      return `“${name}” exists at both campuses, here and at ${at}, with different content.`;
  }
}

/** The line a held document shows. */
export const HELD_SENTENCE = "This was saved by a newer Vesper. Update this server to open it.";

/** "12 slides", "1 item". */
export function countText(kind: DocumentKind, n: number | undefined): string | null {
  if (n === undefined) return null;
  const word = kind === "playlistNode" ? "item" : "slide";
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

/** A side's details for the dialog ("Changed Dec 17, 9:05 AM · 12 slides"). The time: this
 * server's own `modifiedAt` for "mine"; for theirs, when the other campus made its change
 * (`changedAt`), else its `modifiedAt`, else when its file arrived here. */
export function sideLines(kind: DocumentKind, side: "mine" | "theirs", s: ChoiceSide | undefined, when: (t: string | number) => string): string[] {
  if (!s) return ["Not on this server"];
  const changed = side === "mine" ? s.modifiedAt : (s.changedAt ?? s.modifiedAt ?? s.fileChangedAt);
  return [changed !== undefined ? `Changed ${when(changed)}` : null, countText(kind, s.count)].filter((x): x is string => !!x);
}

// ---------------------------------------------------------------- deletes

/** How many things a delete moved out of a folder or bin (playlists and folders, bins, a bin's
 * items), and what they are in words. */
export function movedCount(m: MovedContents | null | undefined): { n: number; one: string; many: string } {
  if (!m) return { n: 0, one: "", many: "" };
  const items = m.items.reduce((n, x) => n + x.items.length, 0);
  if (m.playlists.length) return { n: m.playlists.length, one: "playlist", many: "playlists" };
  if (items) return { n: items, one: "file", many: "files" };
  return { n: m.bins.length, one: "bin", many: "bins" };
}

/** The line an Undo of such a delete says when fewer went back than were moved ("3 of 5
 * playlists went back; the others were moved since."); null when all did, or nothing moved. */
export function putBackLine(m: MovedContents | null | undefined, putBack: number | null | undefined): string | null {
  const { n, many } = movedCount(m);
  if (!n || putBack === null || putBack === undefined || putBack >= n) return null;
  return `${putBack} of ${n} ${many} went back; the others were moved since.`;
}

/** Whether a collection's content is synced, and with which campuses (null: not synced). Its
 * playlists (`what: "playlists"`: playlists and playlist folders) have their own set and switch,
 * so a delete of one asks by theirs. */
export function syncedCampuses(list: readonly CollectionSync[], collection: string | null | undefined, what: "content" | "playlists" = "content"): string[] | null {
  const c = collection ? list.find((x) => x.collection === collection) : undefined;
  if (what === "playlists") return c?.playlistsSynced ? (c.playlistsCampuses ?? []) : null;
  return c?.synced ? c.campuses : null;
}

/** The owner's scope question (`act`: what is done, "delete it" by default). */
export function scopeQuestion(campuses: readonly string[], act = "delete it"): string {
  const to = joinNames(campuses) || "other campuses";
  return `This is synced to ${to}. Would you like to ${act} only here, or at all synced locations?`;
}

/** The scope prompt for taking items (`names`) out of bin `bin` in a collection synced to
 * `campuses`: the delete dialog's, worded for a bin; "Only here" is its default. */
export function removeFromBinAsk(bin: string, names: readonly string[], campuses: string[]) {
  const one = names.length === 1;
  return {
    title: one ? `Remove “${names[0]}” from “${bin}”` : `Remove ${names.length} files from “${bin}”`,
    message: one ? "Its file stays in the collection." : "Their files stay in the collection.",
    campuses,
    act: one ? "take it out of the bin" : "take them out of the bin",
  };
}

/** What can hold contents: a playlist folder, a media bin, a bin folder. */
export type ContentsHolder = "playlistFolder" | "bin" | "binFolder";

/** What the server allows done with a holder's contents, in the dialog's order (a bin's
 * items have no level above it). */
export function contentsOptions(h: ContentsHolder): DeleteContents[] {
  return h === "bin" ? ["trash", "move"] : ["up", "trash", "move"];
}

/** The option's words: "Move them up one level"… (`target`: "bin" or "folder"). */
export function contentsLabel(c: DeleteContents, target: string): string {
  if (c === "up") return "Move them up one level";
  if (c === "trash") return "Delete them (to the trash)";
  return `Move them to another ${target}…`;
}

/** A delete's answer: where it applies and what happens to the contents. */
export interface DeleteAnswer {
  everywhere: boolean;
  contents?: DeleteContents;
  /** With `move`: where to (null: a playlist folder's top level). */
  to?: string | null;
}

/** The query a delete sends (`?everywhere=true&contents=move&to=…`). */
export function deleteQuery(a: DeleteAnswer | undefined): Record<string, string> {
  if (!a) return {};
  return {
    ...(a.everywhere ? { everywhere: "true" } : {}),
    ...(a.contents ? { contents: a.contents } : {}),
    ...(a.contents === "move" && a.to ? { to: a.to } : {}),
  };
}

/** The playlist tree's shape these helpers need. */
interface TreeNode {
  id: string;
  name: string;
  kind: string;
  children: readonly TreeNode[];
}

/** Node `id` anywhere in the playlist tree. */
export function findTreeNode<T extends TreeNode>(tree: readonly T[], id: string): T | null {
  for (const n of tree) {
    if (n.id === id) return n;
    const c = findTreeNode(n.children as readonly T[], id);
    if (c) return c;
  }
  return null;
}

/** "2 playlists and 1 folder". */
export function holdsText(kids: readonly Pick<TreeNode, "kind">[]): string {
  const folders = kids.filter((k) => k.kind === "folder").length;
  const lists = kids.length - folders;
  const parts = [lists ? `${lists} playlist${lists === 1 ? "" : "s"}` : "", folders ? `${folders} folder${folders === 1 ? "" : "s"}` : ""];
  return joinNames(parts);
}

/** Where a deleted folder's contents can move: the top level, then every folder outside it
 * ("Sundays › Evening"). */
export function folderTargets(tree: readonly TreeNode[], deleted: string): { value: string; label: string }[] {
  const out = [{ value: "", label: "The top level" }];
  const walk = (nodes: readonly TreeNode[], path: string[]) => {
    for (const n of nodes) {
      if (n.kind !== "folder" || n.id === deleted) continue;
      const p = [...path, n.name];
      out.push({ value: n.id, label: p.join(" › ") });
      walk(n.children, p);
    }
  };
  walk(tree, []);
  return out;
}
