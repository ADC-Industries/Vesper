// Site ▸ Codex on a show box: which way the box reaches its Codex, for its documents and its
// media (`sync.docsVia`, `sync.mediaVia`): on the site's network, or over the site's link (the
// box is off site). The words, unit tested.

import type { CodexSync } from "$protocol";

/** One line on the way to the Codex, or `null` before the box has reached it. */
export function codexViaText(sync: Pick<CodexSync, "docsVia" | "mediaVia" | "mediaNote" | "reachable">): string | null {
  const docs = sync.reachable ? sync.docsVia : undefined;
  const media = sync.mediaVia;
  if (!docs && !media) return sync.mediaNote ?? null;
  const way = (v: string | undefined) => (v === "link" ? "over the site's link" : "on the site's network");
  let line: string;
  if (docs && media && docs === media) {
    line = `Documents and media come ${way(docs)}.`;
  } else {
    const parts: string[] = [];
    if (docs) parts.push(`documents come ${way(docs)}`);
    if (media) parts.push(`media come ${way(media)}`);
    line = parts.join("; ");
    line = line.charAt(0).toUpperCase() + line.slice(1) + ".";
  }
  // Media only on the network while documents take the link: why (the link carries another
  // Codex's library).
  if (sync.mediaNote && media !== "link") line += ` ${sync.mediaNote}.`;
  return line;
}

/** Whether the box reaches its Codex over the site's link for anything (shown as a note). */
export function offSite(sync: Pick<CodexSync, "docsVia" | "mediaVia">): boolean {
  return sync.docsVia === "link" || sync.mediaVia === "link";
}
