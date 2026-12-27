// Oriel's links and where Oriel connects first. Plain TypeScript, unit tested.
//
// Desktop app: `vesper-oriel://<page>` (the installers register the scheme). The system starts
// Oriel with the link, or hands it to the Oriel already running (it comes to the front):
//
//   vesper-oriel://open                     Oriel to the front, nothing else
//   vesper-oriel://library                  the Library (any page: bible, screens, settings…)
//   vesper-oriel://library?server=<address>    the same, at that server (e.g. 127.0.0.1:5555)
//
// Not connected yet, a page link connects (to `server`, else the server on this PC) and opens
// the page once connected; when that server doesn't answer, the connect screen shows and the page
// opens after the operator connects. Browser build: the page's URL hash, e.g.
// `http://<server>:5555/#/library`.

import { LOCAL_ADDRESS } from "@vesper/client";
import { parseRoute, routeHash, type Route } from "./shell/pages";

/** The URL scheme of Oriel's links. */
export const LINK_SCHEME = "vesper-oriel";

export interface OrielLink {
  /** The page to open; null: only bring Oriel to the front (`open`). */
  route: Route | null;
  /** The server to connect to when not connected yet (`?server=`); null: this PC's. */
  server: string | null;
}

/** What a `vesper-oriel:` link asks for, or null when it isn't one Oriel knows. */
export function parseLink(url: string): OrielLink | null {
  const m = /^([a-z][a-z0-9+.-]*):(.*)$/i.exec(url.trim());
  if (!m || m[1]!.toLowerCase() !== LINK_SCHEME) return null;
  const [path, query = ""] = m[2]!.split(/[?#]/, 2) as [string, string?];
  const name = path.replace(/^\/+/, "").replace(/\/+$/, "").toLowerCase();
  const server = new URLSearchParams(query).get("server")?.trim() || null;
  if (name === "open" || name === "") return { route: null, server };
  const route = parseRoute(`#/${name}`);
  return route ? { route, server } : null;
}

/** What following a link needs from the app (the session and the URL hash). */
export interface LinkTarget {
  /** Connected to a server (the main view). */
  connected(): boolean;
  /** Connecting or pairing just now: the link doesn't start another connection. */
  busy(): boolean;
  /** Connects quietly (a failure leaves the connect screen as it is). */
  connect(address: string): Promise<void>;
  /** Sets the URL hash (the shell follows it, and reads it when the main view starts). */
  setHash(hash: string): void;
}

/** Follows a link: the page's hash, then a connection if there is none yet. False: not a link. */
export async function followLink(url: string, t: LinkTarget): Promise<boolean> {
  const link = parseLink(url);
  if (!link) return false;
  if (!link.route) return true;
  t.setHash(routeHash(link.route));
  if (!t.connected() && !t.busy()) await t.connect(link.server ?? LOCAL_ADDRESS);
  return true;
}
