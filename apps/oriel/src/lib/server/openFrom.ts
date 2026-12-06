// File ▸ Open from… (several Codexes in one site; crates/protocol/README.md, "Several
// Codexes"): presentations and playlists picked in a collection of another Codex of the site,
// copied with what they reach into a collection of the Codex the library is on. The same
// package path as Send to, the other way round (server/sendTo `sendPackage`: the source makes
// a `selection` package, the target previews it, the collision dialog answers it, the apply
// imports it with the package import's rules). Plain TypeScript, unit tested.

import type { CollectionItem, CollectionItems, PackageImported, PackageItemRef, SiteCodex } from "$protocol";
import { resultCounts } from "./packages";

/** A picked item's key ("presentation:<id>", "playlist:<id>"). */
export type PickKey = `${"presentation" | "playlist"}:${string}`;

export function pickKey(kind: "presentation" | "playlist", id: string): PickKey {
  return `${kind}:${id}`;
}

/** The picked items as the package request names them, in the list's order. */
export function pickedRefs(items: CollectionItems | null, picked: ReadonlySet<string>): PackageItemRef[] {
  if (!items) return [];
  return [
    ...items.playlists.filter((p) => picked.has(pickKey("playlist", p.id))).map((p) => ({ kind: "playlistNode" as const, id: p.id })),
    ...items.presentations.filter((p) => picked.has(pickKey("presentation", p.id))).map((p) => ({ kind: "presentation" as const, id: p.id })),
  ];
}

/** Items whose name or place holds `q` (case and accents ignored). */
export function filterItems(list: readonly CollectionItem[], q: string): CollectionItem[] {
  const f = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
  const needle = f(q.trim());
  if (!needle) return [...list];
  return list.filter((i) => f(i.name).includes(needle) || f(i.place ?? "").includes(needle));
}

/** The Codexes Open from offers: the site's others, those that answer first. */
export function openSources(list: readonly SiteCodex[], current: string | null): SiteCodex[] {
  return list
    .filter((c) => c.serverId !== current)
    .sort((a, b) => Number(b.online) - Number(a.online) || Number(b.siteServer) - Number(a.siteServer) || a.name.localeCompare(b.name));
}

/** "2 playlists and 3 presentations". */
export function pickedText(refs: readonly PackageItemRef[]): string {
  const pl = refs.filter((r) => r.kind === "playlistNode").length;
  const pr = refs.length - pl;
  const part = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
  if (pl && pr) return `${part(pl, "playlist")} and ${part(pr, "presentation")}`;
  if (pl) return part(pl, "playlist");
  return part(pr, "presentation");
}

/** The toast after an Open from. */
export function openedSummary(r: PackageImported, what: string, source: string, collection: string): string {
  return `Opened ${what} from ${source} into ${collection}: ${resultCounts(r).join(", ")}`;
}
