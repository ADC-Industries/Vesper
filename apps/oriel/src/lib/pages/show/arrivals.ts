// The media of the open playlist's items that aren't all on the server yet (a show box copying the
// site's Codex, a new server after a restore): each item's mark and progress in words. Plain
// functions, unit tested (arrivals.test.ts).

import type { PlaylistItemMedia, PlaylistMedia } from "$protocol";

export interface ArrivalMark {
  state: PlaylistItemMedia["state"];
  /** The tooltip and what a screen reader says. */
  text: string;
  /** Percent here, for the bar (null: no bar). */
  percent: number | null;
}

/** Some media are still to come here: ask again soon, and show the marks. */
export function arriving(m: PlaylistMedia | null): boolean {
  return !!m?.items.some((i) => i.state === "arriving" || i.state === "waiting" || i.state === "elsewhere");
}

function mark(i: PlaylistItemMedia): ArrivalMark {
  const of = i.files === 1 ? "" : ` (${i.here} of ${i.files} files)`;
  const gone = i.missing && i.state !== "missing" ? ` ${i.missing} can't be found.` : "";
  const percent = Math.min(99, Math.floor(i.progress * 100));
  switch (i.state) {
    case "here":
      return { state: i.state, text: "Its media are on the server, ready to play", percent: null };
    case "missing":
      return { state: i.state, text: i.files === 1 ? "Its media file can't be found" : `${i.missing} of its ${i.files} media files can't be found`, percent: null };
    case "elsewhere":
      return { state: i.state, text: `Not on the server yet: copied here when it's needed${of}.${gone}`, percent: null };
    case "waiting":
      return { state: i.state, text: `Waiting to be copied to the server${of}.${gone}`, percent };
    default:
      // (The end of a large file: all of it is fetched, and it is being checked and put in place.)
      if (i.files === 1 && percent === 99) return { state: i.state, text: "Copying to the server: finishing", percent };
      return { state: i.state, text: `Copying to the server: ${percent}%${of}.${gone}`, percent };
  }
}

/** Every item's mark by item ID; none once everything that can come is here. */
export function arrivalMarks(m: PlaylistMedia | null): Map<string, ArrivalMark> {
  return arriving(m) ? new Map(m!.items.map((i) => [i.id, mark(i)])) : new Map();
}

/** "Media: 3 of 8 ready" over the list while media arrive (null: nothing to say). */
export function arrivalLine(m: PlaylistMedia | null): string | null {
  if (!arriving(m)) return null;
  const ready = m!.items.filter((i) => i.state === "here").length;
  return `Media: ${ready} of ${m!.items.length} ready`;
}
