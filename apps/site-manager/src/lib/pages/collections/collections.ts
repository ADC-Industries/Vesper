// The Collections page's words and colours (plain TypeScript, unit tested).

import type { CodexBoxSync, CollectionBoxes, CollectionCounts, Color } from "$protocol";

/** The colours offered for a collection. */
export const SWATCHES = ["#6E5CE6", "#4FB487", "#F5A524", "#5B8DEF", "#E0607E", "#2FB8C6", "#B27BE0", "#8A8E9A"] as const;

/** "#rrggbb" as the wire's colour (0 to 1 per channel). */
export function toColor(hex: string): Color {
  const c = (i: number) => parseInt(hex.slice(i, i + 2), 16) / 255;
  return { r: c(1), g: c(3), b: c(5) };
}

/** The wire's colour as "#rrggbb", null for none. */
export function hexOf(c: Color | null | undefined): string | null {
  if (!c) return null;
  const h = (v: number) =>
    Math.round(Math.min(1, Math.max(0, v)) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${h(c.r)}${h(c.g)}${h(c.b)}`.toUpperCase();
}

/** What a collection holds, for its panel. */
export function facts(c: CollectionCounts): [string, number][] {
  return [
    ["Songs", c.presentations],
    ["Shelves", c.libraries],
    ["Playlists", c.playlists],
    ["Media files", c.mediaAssets],
    ["Themes", c.themes],
    ["Props", c.props],
    ["Stage themes", c.stageLayouts],
    ["Transept scenes", c.transeptScenes],
    ["Transept titles", c.transeptTitles],
  ];
}

/** "Synced to 2 of 3 Vespers" for a collection (null when no Vesper shows it, or on a show box,
 *  which doesn't know). `ok`: every one is up to date. */
export function syncedText(b: CollectionBoxes | undefined | null): { text: string; ok: boolean } | null {
  if (!b || !b.showing) return null;
  return { text: `Synced to ${b.synced} of ${b.showing} Vesper${b.showing === 1 ? "" : "s"}`, ok: b.synced === b.showing };
}

/** A show box's state in words, with its dot. */
export function boxState(b: Pick<CodexBoxSync, "online" | "behind">): { status: "ok" | "warn" | "off"; text: string } {
  if (!b.online) return { status: "off", text: "Not heard from" };
  if (b.behind == null) return { status: "warn", text: "Copying" };
  if (b.behind === 0) return { status: "ok", text: "Up to date" };
  return { status: "warn", text: `${b.behind} change${b.behind === 1 ? "" : "s"} behind` };
}
