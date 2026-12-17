// Fonts in the media library (crates/protocol/README.md: `GET /fonts`, `GET /fonts/missing`,
// `GET /codex/fonts`): the font pickers mark the library's families and offer "Add font…"
// (an upload into the media library: every render box takes it in); the Show page warns
// before a service when a box lacks a font a presentation or playlist uses.

import type { FontFamilyInfo, FontUse, MissingFonts } from "$protocol";
import { weightName } from "./ops";

/** The font picker's choice that uploads a font into the media library. */
export const ADD_FONT = "__add-font";

/** The file endings of fonts the media library takes (TrueType, OpenType, collections). */
export const FONT_ACCEPT = ".ttf,.otf,.ttc,.otc";

/** Of `files`, the font files (by their endings). */
export function fontFiles(files: Iterable<File>): File[] {
  return [...files].filter((f) => !f.name.startsWith(".") && /\.(ttf|otf|ttc|otc)$/i.test(f.name));
}

/** A family as the font pickers list it: the media library's marked. */
export function familyLabel(f: FontFamilyInfo): string {
  return f.library ? `${f.family} · library` : f.family;
}

/** A face in words: "Made-up Serif Bold Italic"; a regular face is the family alone. */
export function faceName(u: FontUse): string {
  const parts = [u.family];
  if (u.weight !== 400) parts.push(weightName(u.weight));
  if (u.italic) parts.push("Italic");
  return parts.join(" ");
}

/** One line per box: "Lobby box: Made-up Serif Bold missing" ("This box" for the one asked). */
export function missingFontLines(r: MissingFonts | null): string[] {
  return (r?.boxes ?? [])
    .filter((b) => b.missing.length)
    .map((b) => `${b.thisBox ? `${b.name} (this box)` : b.name}: ${b.missing.map(faceName).join(", ")} missing`);
}

/** The warning mark's words: how many boxes lack fonts. */
export function missingFontsSummary(r: MissingFonts | null): string {
  const n = (r?.boxes ?? []).filter((b) => b.missing.length).length;
  if (!n) return "";
  return n === 1 ? "A box lacks fonts" : `${n} boxes lack fonts`;
}

/** Callbacks run when a font was added to the media library (the font pickers load the list again). */
const fontsAdded = new Set<() => void>();

/** Runs `f` whenever a font was added; returns the unsubscribe. */
export function onFontAdded(f: () => void): () => void {
  fontsAdded.add(f);
  return () => fontsAdded.delete(f);
}

/** A font was added to the media library. */
export function fontAdded() {
  for (const f of fontsAdded) f();
}
