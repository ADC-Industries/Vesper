// Site ▸ Codex: whose media library the site offers over its link, for the machines that reach
// the site by the link alone (off site). One library per site (IDN's link); a box showing
// another Codex gets its media on the site's network only. The words, unit tested.

import type { LinkLibrary } from "$protocol";

/** The value of the "default" choice (no setting). */
export const DEFAULT_CHOICE = "";

export interface LinkLibraryChoice {
  value: string;
  label: string;
}

/** The setting's choices: the default (with whose it is now), this server's, then the boxes
 *  showing their own Codex (one away says so). */
export function linkLibraryOptions(l: LinkLibrary): LinkLibraryChoice[] {
  const nameOf = (id: string | undefined) => {
    const c = l.choices.find((x) => x.serverId === id);
    return c ? (c.thisServer ? "this server" : c.name) : null;
  };
  const now = nameOf(l.served);
  const out: LinkLibraryChoice[] = [{ value: DEFAULT_CHOICE, label: now ? `Default (${now})` : "Default" }];
  for (const c of l.choices) {
    const label = c.thisServer ? "This server" : c.online ? c.name : `${c.name} (away)`;
    out.push({ value: c.serverId, label });
  }
  return out;
}

/** What the site offers now, in words. */
export function linkLibraryText(l: LinkLibrary): string {
  if (l.problem) return l.problem;
  const c = l.choices.find((x) => x.serverId === l.served);
  if (!c) return "No media library is offered over the site's link.";
  const whose = c.thisServer ? "This server's" : `${c.name}'s`;
  return `${whose} media library is offered to machines off site, through the site's link. Show boxes take it there only when they can't reach it on the site's network.`;
}
