// The connect screen's list of servers, in three groups. Plain TypeScript, unit tested.
//
// - This PC: the server on this computer (127.0.0.1:5555, when it answers). It trusts its own
//   machine: one click connects, no pairing.
// - Linked: servers this computer holds a key for (its own, or its site's: a site key works on
//   every server of the site), seen on the network, and the last server used. One click
//   connects, no pairing.
// - Not linked yet: the other servers seen on the network. Connecting pairs (the code, or a
//   site administrator's approval).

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
 * network and the `last` server used, split by whether this computer holds a key for them. A
 * server is listed once (this PC's first, then by id).
 */
export function groupServers(
  local: ListedServer | null,
  found: ListedServer[],
  last: { id: string; name: string; baseUrl: string } | null,
  keys: HeldKeys,
): ServerGroups {
  const seen = new Set<string>(local ? [local.id] : []);
  const linked: ListedServer[] = [];
  const unlinked: ListedServer[] = [];
  for (const s of found) {
    if (seen.has(s.id)) continue;
    seen.add(s.id);
    (isLinked(s, keys) ? linked : unlinked).push(s);
  }
  if (last && !seen.has(last.id) && keys.token(last.id))
    linked.push({ id: last.id, name: last.name, baseUrl: last.baseUrl, version: "", remembered: true });
  return { local, linked: linked.sort(byName), unlinked: unlinked.sort(byName) };
}
