// Two-way sync of a collection with the site server's Codex (on a box showing its own Codex;
// crates/protocol/README.md "Several Codexes"): the words the Library shows, unit tested.

import type { SiteCodex, SyncConflictInfo, SyncLinkInfo } from "$protocol";

/** This Oriel's Codex can sync with the site server's: it is a box's own Codex in a site (the
 *  server it's connected to shows its own, not the site server's nor another box's). */
export function canSync(current: SiteCodex | null, codexes: readonly SiteCodex[]): boolean {
  return !!current && current.thisServer && !current.siteServer && codexes.some((c) => c.siteServer);
}

/** "2 min ago" for an RFC 3339 time (`now` in ms). */
export function ago(at: string | null | undefined, now: number): string {
  if (!at) return "not yet";
  const s = Math.max(0, Math.round((now - Date.parse(at)) / 1000));
  if (s < 60) return "just now";
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} h ago`;
  return `${Math.round(h / 24)} d ago`;
}

/** The link in a line: with what, and when it last ran (or what kept it from running). */
export function syncLine(l: SyncLinkInfo, now: number): { text: string; problem: boolean } {
  if (l.problem) return { text: `Not synced: ${l.problem}`, problem: true };
  return { text: `Last synced ${ago(l.lastRun, now)}`, problem: false };
}

/** A conflict in words: whose edit won and where the other is kept. */
export function conflictText(c: SyncConflictInfo, siteName: string): string {
  const won = c.wonHere ? "this Codex's edit was newer" : `${siteName}'s edit was newer`;
  const kept = c.copy ? "the other is kept as a “(conflict)” copy" : "the other is in its history";
  return `${c.name || "A document"}: ${won}; ${kept}.`;
}

/** What a run did, for the toast. */
export function runSummary(r: { toHere: number; toThere: number; trashedHere: number; trashedThere: number; failed: string[] }, siteName: string): string {
  const parts: string[] = [];
  if (r.toHere) parts.push(`${r.toHere} from ${siteName}`);
  if (r.toThere) parts.push(`${r.toThere} to ${siteName}`);
  const trashed = r.trashedHere + r.trashedThere;
  if (trashed) parts.push(`${trashed} to the trash`);
  const done = parts.length ? `Synced: ${parts.join(", ")}.` : "Synced: nothing had changed.";
  return r.failed.length ? `${done} ${r.failed.length} couldn't be synced; the next run tries again.` : done;
}
