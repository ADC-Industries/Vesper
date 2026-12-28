// Several Codexes in one site (crates/protocol/README.md, "Several Codexes"): every Vesper
// server keeps its own Codex; the site's are the site server's and those of the boxes set to
// show their own (Vesper Site Manager ▸ Devices). There is no main Codex: each Oriel picks the one its
// library works on, by connecting to the server that holds it (the site key works on every
// server of the site), and remembers the choice on this computer. Plain TypeScript, unit
// tested.

import type { SiteCodex, SiteCodexes } from "$protocol";
import { RestClient } from "@vesper/client";

/** The preference holding this computer's choice (a server ID). */
export const CODEX_PREF = "libraryCodex";

/** The Codex the library is on now: the one the connected server shows. */
export function currentCodex(s: SiteCodexes | null): SiteCodex | null {
  if (!s) return null;
  return s.codexes.find((c) => c.serverId === s.shown) ?? s.codexes.find((c) => c.thisServer) ?? null;
}

/** The Codexes in the order the switcher lists them: the site server's first, then by name. */
export function orderCodexes(list: readonly SiteCodex[]): SiteCodex[] {
  return [...list].sort((a, b) => Number(b.siteServer) - Number(a.siteServer) || a.name.localeCompare(b.name) || a.serverId.localeCompare(b.serverId));
}

/** A Codex's second line: whose it is and whether it answers. */
export function codexLine(c: SiteCodex): string {
  const who = c.siteServer ? "The site's server" : "A Vesper in the site";
  if (!c.online) return `${who} · away`;
  return c.addresses[0] ? `${who} · ${c.addresses[0].replace(/^https?:\/\//, "")}` : who;
}

/** The remembered choice when the library is on another Codex and that one answers (the
 *  switcher offers to go back to it). */
export function rememberedElsewhere(s: SiteCodexes | null, remembered: string | null): SiteCodex | null {
  if (!s || !remembered || remembered === currentCodex(s)?.serverId) return null;
  return s.codexes.find((c) => c.serverId === remembered && c.online) ?? null;
}

/** The first of `c`'s addresses that answers as that server (its ID), or null. */
export async function answeringAddress(c: Pick<SiteCodex, "serverId" | "addresses">, opts: { fetch?: typeof fetch; timeoutMs?: number } = {}): Promise<string | null> {
  for (const address of c.addresses) {
    try {
      const info = await new RestClient({ baseUrl: address, token: () => null, fetch: opts.fetch, timeoutMs: opts.timeoutMs ?? 2500 }).serverInfo();
      if (info.id === c.serverId) return address;
    } catch {
      /* the next one */
    }
  }
  return null;
}
