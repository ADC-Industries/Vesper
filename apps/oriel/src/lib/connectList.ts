// The connect screen's list of servers, in three groups. Plain TypeScript, unit tested.
//
// - This PC: the server on this computer (127.0.0.1:5555, when it answers). It trusts its own
//   machine: one click connects, no pairing.
// - Linked: servers this computer holds a key for (its own, or its site's: a site key works on
//   every server of the site), seen on the network, the last server used, and the site's
//   server this PC's Vesper Launcher handed Oriel the key for. One click connects, no pairing.
// - Not linked yet: the other servers seen on the network. Connecting pairs (the code, or a
//   site administrator's approval).

/** The site's server this PC's Launcher handed Oriel its key for (`OrielKeyHandoff`). */
export interface LauncherSite {
  serverId: string;
  siteId: string;
  siteName: string;
  baseUrl: string;
}

/** A server for the list. */
export interface ListedServer {
  id: string;
  name: string;
  /** `http://<address>:<port>`; null when its announcement carried no address. */
  baseUrl: string | null;
  version: string;
  /** The name of the site it runs (mDNS), if any. */
  site?: string | null;
  /** The id of the site it runs (`GET /server`), when known. */
  siteId?: string | null;
  /** Not seen on the network just now (the last server used, remembered). */
  remembered?: boolean;
  /** Linked by this PC's Vesper Launcher (its key for the site). */
  fromLauncher?: boolean;
}

export interface ServerGroups {
  local: ListedServer | null;
  linked: ListedServer[];
  unlinked: ListedServer[];
}

/** The keys this computer holds (`Credentials`). */
export interface HeldKeys {
  token(serverId: string): string | null;
  siteToken(siteId: string): string | null;
}

/** True when this computer holds a key for `s` (its own, or its site's). */
export function isLinked(s: Pick<ListedServer, "id" | "siteId">, keys: HeldKeys): boolean {
  return !!keys.token(s.id) || (!!s.siteId && !!keys.siteToken(s.siteId));
}

const byName = (a: ListedServer, b: ListedServer) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id);

/**
 * The three groups: `local` (the server on this PC, if it answered), the servers `found` on the
 * network, the `last` server used and the site's server this PC's `launcher` linked, split by
 * whether this computer holds a key for them. A server is listed once (this PC's first, then by
 * id); the Launcher's site's server is Linked even before the network search finds it.
 */
export function groupServers(
  local: ListedServer | null,
  found: ListedServer[],
  last: { id: string; name: string; baseUrl: string } | null,
  keys: HeldKeys,
  launcher: LauncherSite | null = null,
): ServerGroups {
  const seen = new Set<string>(local ? [local.id] : []);
  const linked: ListedServer[] = [];
  const unlinked: ListedServer[] = [];
  for (const s of found) {
    if (seen.has(s.id)) continue;
    seen.add(s.id);
    const fromLauncher = !!launcher && (s.id === launcher.serverId || (!!s.siteId && s.siteId === launcher.siteId));
    if (fromLauncher) linked.push({ ...s, siteId: s.siteId ?? launcher.siteId, site: s.site ?? launcher.siteName, fromLauncher: true });
    else (isLinked(s, keys) ? linked : unlinked).push(s);
  }
  if (launcher && !seen.has(launcher.serverId)) {
    seen.add(launcher.serverId);
    linked.push({ id: launcher.serverId, name: launcher.siteName, baseUrl: launcher.baseUrl, version: "", site: launcher.siteName, siteId: launcher.siteId, fromLauncher: true });
  }
  if (last && !seen.has(last.id) && keys.token(last.id))
    linked.push({ id: last.id, name: last.name, baseUrl: last.baseUrl, version: "", remembered: true });
  return { local, linked: linked.sort(byName), unlinked: unlinked.sort(byName) };
}
