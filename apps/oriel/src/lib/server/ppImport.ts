// Import ▸ ProPresenter Library…'s logic (state/ppImport drives it; the desktop shell reads the
// library, `src-tauri/src/ppimport.rs`): the item picker (sections with per-item ticks, a
// library ticking its presentations, everything ticked by default but the configuration after
// the first import into the collection, counts, search), the looks' screens matched to the
// chosen server's (audience to audience, stage to stage; preselected only on the same name,
// ignoring case), the looks' stage themes set once the package brought their stage layouts,
// the audio inputs' ProPresenter devices bound on the chosen server only when it has a device
// of exactly that name, the progress's words, and the report after the import (on screen and
// as the text Save report… writes, with the audio inputs that need a sound device). Plain
// TypeScript, unit tested.

import type {
  AudioInputBinding,
  AudioInputDeviceInfo,
  ImportSources,
  Look,
  LookImportPreview,
  LooksImported,
  PackageImported,
  Screen,
  StageScreenLook,
  TemplateOverride,
} from "$protocol";
import { itemKey, sameNameChoice, type CollisionState } from "./collisions";
import type { PpPickItem, PpPickSection, PpProgress, PpReport, PpScan, PpScreen } from "../tauri";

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

/** What goes to a Vesper server, in words, from the server sections ticked: "Looks and
 *  masks", "Audio inputs", "Looks, masks and audio inputs" ("Looks and masks" when none). */
export function serverWhat(on: Picks, sections: PpPickSection[]): string {
  const words: Record<string, string> = { looks: "looks", masks: "masks", audioInputs: "audio inputs" };
  const ticked = importable(sections)
    .filter((s) => s.server && words[s.key] && s.items.some((i) => on.has(i.id)))
    .map((s) => words[s.key]!);
  const list = ticked.length ? ticked : ["looks", "masks"];
  const text = list.length === 1 ? list[0]! : `${list.slice(0, -1).join(", ")} and ${list[list.length - 1]}`;
  return text[0]!.toUpperCase() + text.slice(1);
}

/** The audio inputs' ProPresenter devices that the chosen server has: a device whose name or
 *  description is exactly the one ProPresenter used (surrounding spaces aside; nothing else is
 *  guessed), bound under the server's device name. The others stay unbound (someone picks
 *  their device in Settings ▸ Audio). */
export function devicesHere(library: AudioInputBinding[], devices: AudioInputDeviceInfo[]): AudioInputBinding[] {
  const out: AudioInputBinding[] = [];
  for (const b of library) {
    const src = b.source;
    if (src?.type !== "device") continue;
    const want = src.name.trim();
    if (!want) continue;
    const hit = devices.find((d) => d.name.trim() === want) ?? devices.find((d) => d.description.trim() === want);
    if (hit) out.push({ ...b, source: { type: "device", name: hit.name } });
  }
  return out;
}

/** "2 audio inputs need a sound device: Settings ▸ Audio" (null for none). */
export function noDeviceLine(n: number): string | null {
  if (n <= 0) return null;
  return `${n} audio input${n === 1 ? " needs" : "s need"} a sound device: Settings ▸ Audio`;
}

/** The audio inputs' devices before the import: "Audio inputs: 1 with its sound device on
 *  Main Hall, 2 without (pick one in Settings ▸ Audio)" (null without audio inputs). */
export function inputDevicesText(inputs: number, bound: number, server: string): string | null {
  if (inputs <= 0) return null;
  const without = inputs - bound;
  if (!bound) return `Audio inputs: ${server} has none of their sound devices: they come without one (pick it in Settings ▸ Audio)`;
  const w = `${bound} with ${bound === 1 ? "its" : "their"} sound device on ${server}`;
  return without ? `Audio inputs: ${w}, ${without} without (pick one in Settings ▸ Audio)` : `Audio inputs: ${w}`;
}

/** The ticked looks, masks and audio inputs (they go to a Vesper server, not the collection). */
export function serverIds(on: Picks, sections: PpPickSection[]): string[] {
  return importable(sections)
    .filter((s) => s.server)
    .flatMap((s) => s.items.filter((i) => on.has(i.id)).map((i) => i.id));
}

/** Ticked items that go into the collection (not counting looks and masks). */
export function collectionCount(on: Picks, sections: PpPickSection[]): number {
  return importable(sections)
    .filter((s) => !s.server)
    .reduce((n, s) => n + s.items.filter((i) => on.has(i.id)).length, 0);
}

/** The library's screens the ticked looks restyle or set the stage theme of: the audience
 *  screens, then the stage screens, each in the library's order. */
export function usedScreens(scan: Pick<PpScan, "screens" | "lookUses">, on: Picks): PpScreen[] {
  const used = new Set(scan.lookUses.filter((u) => on.has(u.look)).flatMap((u) => u.screens));
  const list = scan.screens.filter((s) => used.has(s.id));
  return [...list.filter((s) => !s.stage), ...list.filter((s) => s.stage)];
}

/** The server's screens a look can restyle (its audience screens). */
export function audienceScreens(screens: Screen[]): Screen[] {
  return screens.filter((s) => (s.kind?.type ?? "audience") === "audience");
}

/** The server's stage screens (a look sets their stage theme). */
export function stageScreens(screens: Screen[]): Screen[] {
  return screens.filter((s) => s.kind?.type === "stage");
}

/** The server's screens a library screen may go to: audience to audience, stage to stage. */
export function screensFor(screen: Pick<PpScreen, "stage">, server: Screen[]): Screen[] {
  return screen.stage ? stageScreens(server) : audienceScreens(server);
}

const nameKey = (n: string | undefined) => (n ?? "").trim().toLowerCase();

/** The screens' first match: a server screen of the same kind and exactly the same name
 *  (ignoring case and surrounding spaces), else "not used" (null). Nothing else is guessed:
 *  the user confirms. */
export function initialMatch(used: PpScreen[], server: Screen[]): Record<string, string | null> {
  const out: Record<string, string | null> = {};
  for (const s of used) {
    const hit = nameKey(s.name) ? screensFor(s, server).find((t) => nameKey(t.name) === nameKey(s.name)) : undefined;
    out[s.id] = hit?.id ?? null;
  }
  return out;
}

/** The server screens taken by more than one of the library's screens (only the first one's
 *  column of a look is kept there). */
export function doubleMatches(matched: Record<string, string | null>): string[] {
  const seen = new Map<string, number>();
  for (const v of Object.values(matched)) if (v) seen.set(v, (seen.get(v) ?? 0) + 1);
  return [...seen].filter(([, n]) => n > 1).map(([id]) => id);
}

/** The looks' IDs that changed on their server (`from` → `to`), for the package's macros. */
export function remapOf(r: LooksImported | null): Record<string, string> {
  const out: Record<string, string> = {};
  for (const x of r?.remapped ?? []) out[x.from] = x.to;
  return out;
}

/** A stage layout of the server's collection, as `GET /stage-layouts` lists it. */
export type StageLayoutRef = { id: string; name?: string };

/** The server has the stage theme a link names: by its ID, else by its name (a package may
 *  merge a stage layout into the collection's one of that name; the server does the same). */
export function hasStageTheme(layouts: StageLayoutRef[], link: StageScreenLook["layout"]): boolean {
  const name = nameKey(link.name ?? "");
  return layouts.some((l) => l.id === link.id || (!!name && nameKey(l.name) === name));
}

/** A theme of the server's collection, as `GET /themes` lists it: its template slides too. */
export type ThemeRef = { id: string; name?: string; slides: { id: string }[] };

/** What the server's collection has of what the looks name: stage layouts and themes. */
export type LookRefs = { layouts: StageLayoutRef[]; themes: ThemeRef[] };

/** An audience screen's Theme row (template override) held back for the package. */
export type LaterTheme = { screen: string; templateOverride: TemplateOverride };

/** A look's parts that wait for the package: stage themes whose stage layout, and Theme rows
 *  whose theme, the server's collection hasn't yet (the server would leave them out). */
export type LaterParts = { stage?: StageScreenLook[]; themes?: LaterTheme[] };

/** The server's theme a Theme row names, with the row's template slide: by its ID, else by
 *  its name (a package may give the theme another ID: a same-name merge into the collection's
 *  theme of that name, or a copy kept beside it), as stage layouts are matched. */
export function themeFor(themes: ThemeRef[], o: TemplateOverride): ThemeRef | undefined {
  const name = nameKey(o.theme.name ?? "");
  const holds = (t: ThemeRef) => t.slides.some((s) => s.id === o.slide);
  return themes.find((t) => t.id === o.theme.id && holds(t)) ?? (name ? themes.find((t) => nameKey(t.name) === name && holds(t)) : undefined);
}

/** A Theme row naming the server's theme as `themes` has it ([`themeFor`]: its ID may differ
 *  from the program's); as it is when the server hasn't it. */
export function onServer(themes: ThemeRef[], o: TemplateOverride): TemplateOverride {
  const there = themeFor(themes, o);
  return there && there.id !== o.theme.id ? { ...o, theme: { ...o.theme, id: there.id } } : o;
}

/** The server has the theme a Theme row names and its template slide ([`themeFor`]). */
export function hasTheme(themes: ThemeRef[], o: TemplateOverride): boolean {
  return !!themeFor(themes, o);
}

/** The looks split: what the server has (stage layouts, themes) goes with the looks now; the
 *  stage themes and Theme rows naming what it hasn't yet (`later`, by look ID) wait for the
 *  package that brings them into the collection, and are set on the stored looks after it
 *  ([`withLater`]). */
export function splitLater(looks: Look[], have: LookRefs): { looks: Look[]; later: Record<string, LaterParts> } {
  const later: Record<string, LaterParts> = {};
  const now = looks.map((look) => {
    // The Theme rows sent now name the server's theme by its ID there (the server finds
    // themes by ID only): one found by name has another ID.
    const renamed = (look.screens ?? []).some((s) => s.templateOverride && onServer(have.themes, s.templateOverride) !== s.templateOverride);
    const l: Look = renamed
      ? { ...look, screens: (look.screens ?? []).map((s) => (s.templateOverride ? { ...s, templateOverride: onServer(have.themes, s.templateOverride) } : s)) }
      : look;
    const list = l.stageScreens ?? [];
    const stage = list.filter((st) => !hasStageTheme(have.layouts, st.layout));
    const themes: LaterTheme[] = [];
    for (const s of l.screens ?? []) {
      if (s.templateOverride && !hasTheme(have.themes, s.templateOverride)) themes.push({ screen: s.screen, templateOverride: s.templateOverride });
    }
    if (!stage.length && !themes.length) return l;
    const parts: LaterParts = {};
    const n: Look = { ...l };
    if (stage.length) {
      parts.stage = stage;
      const keep = list.filter((st) => hasStageTheme(have.layouts, st.layout));
      if (keep.length) n.stageScreens = keep;
      else delete n.stageScreens;
    }
    if (themes.length) {
      parts.themes = themes;
      n.screens = (l.screens ?? []).map((s) => {
        if (!s.templateOverride || hasTheme(have.themes, s.templateOverride)) return s;
        const { templateOverride: _, ...rest } = s;
        return rest;
      });
    }
    later[l.id] = parts;
    return n;
  });
  return { looks: now, later };
}

/** Everything waiting (`later`) is on the server now (the package reached its collection). */
export function laterArrived(later: Record<string, LaterParts>, have: LookRefs): boolean {
  return Object.values(later).every(
    (p) => (p.stage ?? []).every((st) => hasStageTheme(have.layouts, st.layout)) && (p.themes ?? []).every((t) => hasTheme(have.themes, t.templateOverride)),
  );
}

/** Whether the look import wrote this look (new, already there, replaced or kept both), so
 *  its stored copy is the program's: not one the user kept as it was, nor one skipped. */
export function lookWritten(preview: LookImportPreview, collisions: CollisionState, result: LooksImported, id: string): boolean {
  if (result.skipped.some((x) => x.kind === "look" && x.id === id)) return false;
  const item = preview.items.find((i) => i.kind === "look" && i.id === id);
  if (!item) return false;
  if (item.class === "conflict") {
    const c = collisions.choices[itemKey(item)] ?? "keepExisting";
    return c !== "keepExisting";
  }
  if (item.class === "sameName") return sameNameChoice(collisions, item) !== "keepExisting";
  return item.class === "new" || item.class === "identical";
}

/** A stored look with the parts that waited: the stage themes replace its entries for those
 *  stage screens; the Theme rows go on its entries for those screens (an entry made when the
 *  server left it out, as it changed nothing without its Theme row), each naming the server's
 *  theme as `themes` (the server's) has it now ([`themeFor`]: its ID may have changed). */
export function withLater(stored: Look, parts: LaterParts, themes: ThemeRef[] = []): Look {
  const out: Look = { ...stored };
  if (parts.stage?.length) {
    const screens = new Set(parts.stage.map((e) => e.screen));
    out.stageScreens = [...(stored.stageScreens ?? []).filter((s) => !screens.has(s.screen)), ...parts.stage];
  }
  if (parts.themes?.length) {
    const rows = [...(stored.screens ?? [])];
    for (const t of parts.themes) {
      const o = onServer(themes, t.templateOverride);
      const i = rows.findIndex((s) => s.screen === t.screen);
      if (i >= 0) rows[i] = { ...rows[i]!, templateOverride: o };
      else rows.push({ screen: t.screen, templateOverride: o });
    }
    out.screens = rows;
  }
  return out;
}

/** The second look import's looks: each look written whose parts waited, as the server stores
 *  it (under its ID there, `remapped`) with those parts (their themes as `themes` has them). */
export function laterLooks(
  later: Record<string, LaterParts>,
  stored: Look[],
  preview: LookImportPreview,
  collisions: CollisionState,
  result: LooksImported,
  themes: ThemeRef[] = [],
): Look[] {
  const remap = remapOf(result);
  const out: Look[] = [];
  for (const [id, parts] of Object.entries(later)) {
    if (!lookWritten(preview, collisions, result, id)) continue;
    const here = stored.find((l) => l.id === (remap[id] ?? id));
    if (here) out.push(withLater(here, parts, themes));
  }
  return out;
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
  /** The looks and masks on their server (null: none were imported). */
  looks: { label: string; n: number }[] | null;
  /** What was changed in the looks on the way in. */
  lookNotes: string[];
  /** The imported audio inputs without a sound device on their server (their names). */
  noDevice: string[];
  missing: { name: string; reason: string }[];
  fonts: { family: string; substitute: string }[];
  unreadable: { file: string; error: string }[];
  noEquivalent: { feature: string; n: number }[];
  skipped: { name: string; reason: string }[];
  /** Documents imported with an action changed or left out (a delay clamped, an action to the
   *  server's own machine dropped), and what changed. */
  tidied: { name: string; reason: string }[];
}

/** The report of an import: the Codex's answer (`r`; null when nothing went into the
 *  collection), the media files not on this computer (`missing`), the conversion's report
 *  (fonts, unreadable files, features Vesper has no equivalent for), and the looks' server's
 *  answer (`looks`). */
export function importReport(
  r: PackageImported | null,
  missing: { name: string; reason: string }[],
  report: PpReport | null,
  looks: LooksImported | null = null,
): ImportReportView {
  const lookCounts = looks
    ? [
        { label: "Added", n: looks.added + looks.keptBoth },
        { label: "Replaced", n: looks.replaced },
        { label: "Kept as they were", n: looks.kept },
        { label: "Already there", n: looks.same },
        { label: "Skipped", n: looks.skipped.length },
      ].filter((c, i) => i === 0 || c.n > 0)
    : null;
  const skippedLooks = (looks?.skipped ?? []).map((s) => ({ name: s.name || s.id, reason: s.reason }));
  if (!r) {
    return {
      counts: [],
      looks: lookCounts,
      lookNotes: looks?.notes ?? [],
      noDevice: looks?.noDevice ?? [],
      missing,
      fonts: fontsOf(report),
      unreadable: report?.parseFailures ?? [],
      noEquivalent: noEquivalentOf(report),
      skipped: skippedLooks,
      tidied: [],
    };
  }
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
  return {
    counts,
    looks: lookCounts,
    lookNotes: looks?.notes ?? [],
    noDevice: looks?.noDevice ?? [],
    missing,
    fonts: fontsOf(report),
    unreadable: report?.parseFailures ?? [],
    noEquivalent: noEquivalentOf(report),
    skipped: [...r.skipped.map((s) => ({ name: s.name || s.id, reason: s.reason })), ...skippedLooks],
    tidied: (r.tidied ?? []).map((s) => ({ name: s.name || s.id, reason: s.reason })),
  };
}

function fontsOf(report: PpReport | null): { family: string; substitute: string }[] {
  return (report?.fonts ?? []).filter((f) => f.substitute && f.substitute !== f.family).map((f) => ({ family: f.family, substitute: f.substitute! }));
}

function noEquivalentOf(report: PpReport | null): { feature: string; n: number }[] {
  return [...Object.entries(report?.unsupportedActions ?? {}), ...Object.entries(report?.unmappedFeatures ?? {})]
    .map(([feature, n]) => ({ feature, n }))
    .sort((a, b) => b.n - a.n || a.feature.localeCompare(b.feature));
}

/** The report as text (Save report…). `looksTo`: the server the looks went to; `what`: what
 *  went there ([`serverWhat`]). */
export function reportText(v: ImportReportView, head: { library: string; folder: string; target: string; at: Date; looksTo?: string; what?: string }): string {
  const what = head.what ?? "Looks and masks";
  const out: string[] = [`# ProPresenter import`, ``, `- Library: ${head.library} (${head.folder})`];
  if (v.counts.length) out.push(`- Into: ${head.target}`);
  if (v.looks) out.push(`- ${what} onto: ${head.looksTo ?? "a Vesper"}`);
  out.push(`- When: ${head.at.toISOString()}`);
  const line = noDeviceLine(v.noDevice.length);
  if (line) out.push(``, `**${line}**`);
  if (v.counts.length) out.push(``, `## Counts`, ``, ...v.counts.map((c) => `- ${c.label}: ${c.n}`));
  if (v.looks) out.push(``, `## ${what}`, ``, ...v.looks.map((c) => `- ${c.label}: ${c.n}`));
  const list = (title: string, lines: string[]) => {
    if (!lines.length) return;
    out.push(``, `## ${title} (${lines.length})`, ``, ...lines.map((l) => `- ${l}`));
  };
  list("Audio inputs without a sound device", v.noDevice);
  list("Changed in the looks on the way in", v.lookNotes);
  list("Media files not found", v.missing.map((m) => `${m.name}: ${m.reason}`));
  list("Fonts substituted", v.fonts.map((f) => `${f.family} → ${f.substitute}`));
  list("Files that couldn't be read", v.unreadable.map((f) => `${f.file}: ${f.error}`));
  list("Features with no Vesper equivalent", v.noEquivalent.map((f) => `${f.feature} (${f.n})`));
  list("Documents not imported", v.skipped.map((s) => `${s.name}: ${s.reason}`));
  list("Actions changed on the way in", v.tidied.map((s) => `${s.name}: ${s.reason}`));
  return out.join("\n") + "\n";
}

/** "ProPresenter import 2026-12-01.txt". */
export function reportFileName(at: Date): string {
  const d = `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
  return `ProPresenter import ${d}.txt`;
}
