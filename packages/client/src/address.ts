// Where a Vesper app connects first. Plain TypeScript, unit tested.

import { DEFAULT_PORT } from "./config";

/** The server on this PC. */
export const LOCAL_ADDRESS = `127.0.0.1:${DEFAULT_PORT}`;

/** The host the desktop app's own page is served from on Windows (WebView2); never a server. */
const APP_HOSTS = ["tauri.localhost"];

/** Where the page is served from, for `startAddress`. */
export interface PageLocation {
  protocol: string;
  hostname: string;
  origin: string;
}

/** True for the desktop app's own page origin (`http://tauri.localhost`): never a server. */
export function isAppOrigin(urlOrHost: string): boolean {
  let host = urlOrHost;
  try {
    host = new URL(/^[a-z]+:\/\//i.test(urlOrHost) ? urlOrHost : `http://${urlOrHost}`).hostname;
  } catch {
    /* not a URL: taken as a host name */
  }
  return APP_HOSTS.includes(host.toLowerCase());
}

/**
 * The address the connect screen starts with: the last server, else (browser build) the server
 * the page came from, else the server on this PC. The desktop app's page origin is never a
 * server (`http://tauri.localhost` on Windows, a custom scheme on Linux).
 */
export function startAddress(last: string | null, page: PageLocation | null, desktop: boolean): string {
  if (last && !isAppOrigin(last)) return last;
  if (!desktop && page && /^https?:$/.test(page.protocol) && !isAppOrigin(page.hostname)) return page.origin;
  return LOCAL_ADDRESS;
}
