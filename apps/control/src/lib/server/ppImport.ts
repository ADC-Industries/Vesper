// Import ▸ ProPresenter Library…'s logic (state/ppImport drives it; the desktop shell reads the
// library, `src-tauri/src/ppimport.rs`): the item picker (sections with per-item ticks, a
// library ticking its presentations, everything ticked by default but the configuration after
// the first import into the collection, counts, search), the progress's words, and the report
// after the import (on screen and as the text Save report… writes). Plain TypeScript, unit
// tested.

import type { ImportSources, PackageImported } from "$protocol";
import type { PpPickItem, PpPickSection, PpProgress, PpReport } from "../tauri";

/** The program's name in the dialog's words (and the suffix of a document kept both). */
export const PROGRAM = "ProPresenter";

/** What is ticked: item IDs. */
export type Picks = ReadonlySet<string>;

/** The items an import may take (sections a collection can take). */
export function importable(sections: PpPickSection[]): PpPickSection[] {
  return sections.filter((s) => !s.unavailable);
}

/** Whether the collection took ProPresenter documents before (its configuration then stays
 *  unticked by default). */
export function importedBefore(sources: ImportSources | null): boolean {
  return !!sources?.sources.some((s) => s.program === "proPresenter" && s.documents > 0);
}

/** The ticks by default: every item of every section a collection can take, but the
 *  configuration's when the collection took a ProPresenter import before. */
export function defaultPicks(sections: PpPickSection[], firstImport: boolean): Set<string> {
  const on = new Set<string>();
  for (const s of importable(sections)) {
    if (s.config && !firstImport) continue;
    for (const i of s.items) on.add(i.id);
  }
  return on;
}

/** A library's presentations (in the Libraries section). */
export function libraryItems(section: PpPickSection, library: string): PpPickItem[] {
  return section.items.filter((i) => i.kind === "presentation" && i.group === library);
}

/** `item` ticked or not; a library ticks its presentations with it. */
export function setItem(on: Picks, section: PpPickSection, item: PpPickItem, value: boolean): Set<string> {
  const out = new Set(on);
  const ids = [item.id, ...(item.kind === "library" ? libraryItems(section, item.id).map((i) => i.id) : [])];
  for (const id of ids) {
    if (value) out.add(id);
    else out.delete(id);
  }
  // A presentation ticked ticks its library (the library is taken with it anyway).
  if (value && item.kind === "presentation" && item.group) out.add(item.group);
  // Every presentation of a library unticked: the library too.
  if (!value && item.kind === "presentation" && item.group && !libraryItems(section, item.group).some((i) => out.has(i.id))) out.delete(item.group);
  return out;
}

/** Every item of `section` (only those `items`, e.g. the search's) ticked or not. A library
 *  follows its presentations (only the ones shown are ticked); an empty one is ticked itself. */
export function setSection(on: Picks, section: PpPickSection, value: boolean, items: PpPickItem[] = section.items): Set<string> {
  let out = new Set(on);
  for (const i of items) {
    if (i.kind === "library") {
      if (!libraryItems(section, i.id).length) {
        if (value) out.add(i.id);
        else out.delete(i.id);
      }
      continue;
    }
    out = setItem(out, section, i, value);
  }
  return out;
}

/** "all", "some" or "none" of these items ticked (the section's or a library's checkbox). */
export function tickState(on: Picks, items: PpPickItem[]): "all" | "some" | "none" {
  const n = items.filter((i) => on.has(i.id)).length;
  return n === 0 ? "none" : n === items.length ? "all" : "some";
}

/** "12 of 40" (a section's documents ticked; a library's presentations, not the library). */
export function countText(on: Picks, section: PpPickSection): string {
  const items = section.items.filter((i) => i.kind !== "library");
  return `${items.filter((i) => on.has(i.id)).length} of ${items.length}`;
}

/** The items of a section that match `query` (name or folder, ignoring case; a library is
 *  listed when it or one of its presentations matches, with only the matching ones). */
export function filterItems(section: PpPickSection, query: string): PpPickItem[] {
  const q = query.trim().toLowerCase();
  if (!q) return section.items;
  const hit = (i: PpPickItem) => i.name.toLowerCase().includes(q) || (i.kind !== "presentation" && !!i.group?.toLowerCase().includes(q));
  const libs = new Set(section.items.filter((i) => i.kind === "presentation" && hit(i)).map((i) => i.group));
  return section.items.filter((i) => hit(i) || (i.kind === "library" && libs.has(i.id)));
}

/** The IDs sent: what is ticked in the sections a collection can take. */
export function pickedIds(on: Picks, sections: PpPickSection[]): string[] {
  return importable(sections).flatMap((s) => s.items.filter((i) => on.has(i.id)).map((i) => i.id));
}

/** The documents ticked in all (libraries not counted). */
export function pickedCount(on: Picks, sections: PpPickSection[]): number {
  return importable(sections).reduce((n, s) => n + s.items.filter((i) => i.kind !== "library" && on.has(i.id)).length, 0);
}

function bytes(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(n / 1024))} KB`;
}

/** The step under way in words: "Reading the media files… 120 MB of 480 MB". */
export function progressText(p: PpProgress | null, target: string): string {
  if (!p) return "Starting…";
  const of = p.total > 0 ? ` ${bytes(p.done)} of ${bytes(p.total)}` : "";
  switch (p.phase) {
    case "hash":
      return `Reading the media files…${of}`;
    case "have":
      return `Asking ${target} which media files it has…`;
    case "write":
      return `Packing…${of}`;
    case "upload":
      return `Sending to ${target}…${of}`;
  }
}

/** The progress bar's fraction (0…1) of the step under way. */
export function progressFraction(p: PpProgress | null): number {
  if (!p || p.total <= 0) return 0;
  return Math.min(1, p.done / p.total);
}

/** The import's report: what came of it, and what didn't come over. */
export interface ImportReportView {
  counts: { label: string; n: number }[];
  missing: { name: string; reason: string }[];
  fonts: { family: string; substitute: string }[];
  unreadable: { file: string; error: string }[];
  noEquivalent: { feature: string; n: number }[];
  skipped: { name: string; reason: string }[];
}

/** The report of an import: the Codex's answer (`r`), the media files not on this computer
 *  (`missing`), and the conversion's report (fonts, unreadable files, features Vesper has no
 *  equivalent for). */
export function importReport(r: PackageImported, missing: { name: string; reason: string }[], report: PpReport | null): ImportReportView {
  const counts = [
    { label: "Added", n: r.added + r.keptBoth },
    { label: "Updated (changed in ProPresenter)", n: r.updated ?? 0 },
    { label: "Replaced", n: r.replaced },
    { label: "Kept (edited here)", n: r.keptHere ?? 0 },
    { label: "Kept as they were", n: r.kept },
    { label: "Already there", n: r.same },
    { label: "Not restored (deleted here)", n: r.notRestored ?? 0 },
    { label: "Skipped", n: r.skipped.length },
    { label: "Media files", n: r.media },
  ].filter((c, i) => i === 0 || c.n > 0);
  const fonts = (report?.fonts ?? []).filter((f) => f.substitute && f.substitute !== f.family).map((f) => ({ family: f.family, substitute: f.substitute! }));
  const noEquivalent = [...Object.entries(report?.unsupportedActions ?? {}), ...Object.entries(report?.unmappedFeatures ?? {})]
    .map(([feature, n]) => ({ feature, n }))
    .sort((a, b) => b.n - a.n || a.feature.localeCompare(b.feature));
  return {
    counts,
    missing,
    fonts,
    unreadable: report?.parseFailures ?? [],
    noEquivalent,
    skipped: r.skipped.map((s) => ({ name: s.name || s.id, reason: s.reason })),
  };
}

/** The report as text (Save report…). */
export function reportText(v: ImportReportView, head: { library: string; folder: string; target: string; at: Date }): string {
  const out: string[] = [
    `# ProPresenter import`,
    ``,
    `- Library: ${head.library} (${head.folder})`,
    `- Into: ${head.target}`,
    `- When: ${head.at.toISOString()}`,
    ``,
    `## Counts`,
    ``,
    ...v.counts.map((c) => `- ${c.label}: ${c.n}`),
  ];
  const list = (title: string, lines: string[]) => {
    if (!lines.length) return;
    out.push(``, `## ${title} (${lines.length})`, ``, ...lines.map((l) => `- ${l}`));
  };
  list("Media files not found", v.missing.map((m) => `${m.name}: ${m.reason}`));
  list("Fonts substituted", v.fonts.map((f) => `${f.family} → ${f.substitute}`));
  list("Files that couldn't be read", v.unreadable.map((f) => `${f.file}: ${f.error}`));
  list("Features with no Vesper equivalent", v.noEquivalent.map((f) => `${f.feature} (${f.n})`));
  list("Documents not imported", v.skipped.map((s) => `${s.name}: ${s.reason}`));
  return out.join("\n") + "\n";
}

/** "ProPresenter import 2026-12-01.txt". */
export function reportFileName(at: Date): string {
  const d = `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
  return `ProPresenter import ${d}.txt`;
}
