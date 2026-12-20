// A delete's questions: what happens to a folder's or
// bin's contents, the query a delete sends, and what an Undo of one says. Plain TypeScript,
// unit tested.

import type { DeleteContents, MovedContents } from "$protocol";

/** "North", "North and South", "North, South and East". */
export function joinNames(names: readonly string[]): string {
  const n = names.filter((x) => x.trim());
  if (n.length <= 1) return n[0] ?? "";
  return `${n.slice(0, -1).join(", ")} and ${n[n.length - 1]}`;
}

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

/** A delete's answer: what happens to the contents (none asked: `{}`). */
export interface DeleteAnswer {
  contents?: DeleteContents;
  /** With `move`: where to (null: a playlist folder's top level). */
  to?: string | null;
}

/** The query a delete sends (`?contents=move&to=…`). */
export function deleteQuery(a: DeleteAnswer | undefined): Record<string, string> {
  if (!a) return {};
  return {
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
