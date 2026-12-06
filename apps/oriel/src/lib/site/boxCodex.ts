// Site ▸ Devices' per-box Codex picker (several Codexes in one site, crates/protocol/README.md
// "Several Codexes"): each Vesper box shows any Codex of the site: the site server's (the
// default for a newly joined box), its own, or another box's own. The words, unit tested.

import type { BoxCodex, SiteCodex } from "$protocol";

/** One choice of the picker: a Codex by its server's ID. */
export interface CodexChoice {
  value: string;
  label: string;
}

type Box = Pick<BoxCodex, "serverId" | "codex" | "shows" | "online">;

/** The Codex `id` for the box `b`: the site server's, its own, or another (with its entry). */
function kindOf(b: Box, id: string, codexes: readonly SiteCodex[]): { kind: "site" | "own" | "other"; codex: SiteCodex | null } {
  const codex = codexes.find((c) => c.serverId === id) ?? null;
  if (b.serverId && id === b.serverId) return { kind: "own", codex };
  if (codex?.siteServer) return { kind: "site", codex };
  return { kind: "other", codex };
}

/** The picker's choices for `b`: the site server's Codex, its own, then the other boxes'
 *  (one away says so); the one set is always among them. */
export function codexOptions(b: Box, codexes: readonly SiteCodex[]): CodexChoice[] {
  const out: CodexChoice[] = [];
  const site = codexes.find((c) => c.siteServer);
  if (site) out.push({ value: site.serverId, label: "Site server's Codex" });
  if (b.serverId) out.push({ value: b.serverId, label: "Its own Codex" });
  for (const c of codexes) {
    if (c.siteServer || c.serverId === b.serverId) continue;
    out.push({ value: c.serverId, label: c.online ? `${c.name}'s Codex` : `${c.name}'s Codex (away)` });
  }
  if (b.codex && !out.some((o) => o.value === b.codex)) out.push({ value: b.codex, label: "A Codex not in the site now" });
  return out;
}

/** What the box shows now, in words: taken (the Codex away: its last copy), or waiting for
 *  the box. */
export function boxCodexState(b: Box, codexes: readonly SiteCodex[]): { text: string; pending: boolean } {
  if (b.shows !== b.codex) return { text: b.online ? "Switching…" : "Switches when it's back online", pending: true };
  const { kind, codex } = kindOf(b, b.codex, codexes);
  if (kind === "own") return { text: "Shows its own Codex", pending: false };
  if (kind === "site") return { text: "Shows the site server's Codex", pending: false };
  const name = codex?.name ?? "another box";
  if (!codex?.online) return { text: `${name} is away: shows its last copy`, pending: true };
  return { text: `Shows ${name}'s Codex`, pending: false };
}
