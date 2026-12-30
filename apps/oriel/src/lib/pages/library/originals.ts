// An imported presentation's original file (the PowerPoint deck it came from, kept in the
// media library: crates/protocol/README.md, "The original file"), as the Library shows it:
// "Original file: Notices.pptx (4.2 MB)", where it stands on this box, the routes of its
// download and removal. Plain functions, unit tested (originals.test.ts).

import type { LibraryItemState, OriginalFile, PresentationOriginal } from "$protocol";
import { formatBytes } from "./logic";

/** "Notices.pptx (4.2 MB)". */
export function originalLabel(f: Pick<OriginalFile, "name" | "size">): string {
  return `${f.name || "Untitled"} (${formatBytes(f.size ?? 0)})`;
}

/** Where the file stands on this box, in plain words (`null`: here, nothing to say). `gone`:
 *  it can't be downloaded any more (deleted from the media library). `download`: Download can
 *  get it now. The file is downloaded from the box hosting the site's Codex (`codexHere`: this
 *  box), which serves only a file on its own disk: there, a file not on this box can't be
 *  downloaded until it is. */
export function originalState(state: LibraryItemState, codexHere: boolean): { text: string; long: string; gone: boolean; download: boolean } | null {
  const then = codexHere ? " Download works once it is on this box." : " Download fetches it from the site's server.";
  switch (state) {
    case "local":
      return null;
    case "missing":
      return { text: "Not in the media library", long: "Its file was deleted from the media library (it may still be in the library's trash).", gone: true, download: false };
    case "cloud":
      return { text: "In the cloud", long: "Its file is only in the cloud. Download fetches it to the server first: try again a minute later.", gone: false, download: true };
    case "fetching":
    case "waiting":
      return { text: "Fetching", long: `Being copied to this box.${then}`, gone: false, download: !codexHere };
    case "failed":
      return { text: "Fetching", long: `Copying it to this box failed; it is tried again.${then}`, gone: false, download: !codexHere };
    case "notLocal":
      return {
        text: "Not on this box",
        long: codexHere ? "The media library keeps it at another place, not on this box (the site's server): it can't be downloaded from here." : `The media library keeps it at another place.${then}`,
        gone: false,
        download: !codexHere,
      };
  }
}

/** The Codex route of the file (download: `GET`; removal: `DELETE`). */
export function originalPath(o: Pick<PresentationOriginal, "collection" | "presentation">): string {
  return `/codex/collections/${encodeURIComponent(o.collection)}/presentations/${encodeURIComponent(o.presentation)}/original`;
}
