// Site Manager's links (`vesper-site-manager:`, registered by its installers). The Vesper
// Launcher opens them ("Site settings"). Plain TypeScript, unit tested.
//
//   vesper-site-manager://open                     to the front, on the page it shows
//   vesper-site-manager://devices                  a page (any page of nav.ts)
//   vesper-site-manager://open?server=<address>    the same, at that server (e.g. 127.0.0.1:5555)

import { isTauri } from "@vesper/client";
import { LINK_SCHEME } from "./config";
import { pageOf, type PageId } from "../shell/nav";

export interface AppLink {
  /** The page to open; null: the one it shows. */
  page: PageId | null;
  /** The server to connect to when not connected yet; null: none named. */
  server: string | null;
}

/** What a link asks for, or null when it isn't one of this app's. */
export function parseLink(url: string): AppLink | null {
  const m = /^([a-z][a-z0-9+.-]*):(.*)$/i.exec(url.trim());
  if (!m || m[1]!.toLowerCase() !== LINK_SCHEME) return null;
  const [path, query = ""] = m[2]!.split(/[?#]/, 2) as [string, string?];
  const name = path.replace(/^\/+/, "").replace(/\/+$/, "").toLowerCase();
  const server = new URLSearchParams(query).get("server")?.trim() || null;
  if (name === "open" || name === "") return { page: null, server };
  const page = pageOf(name);
  return page ? { page, server } : null;
}

/** The link the app was started with, once (null afterwards, or in a browser). */
export async function launchLink(): Promise<string | null> {
  if (!isTauri()) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string | null>("launch_link");
}

/** Calls `fn` with each link given to a later start of the app (the desktop shell passes them
 *  on: single instance). Returns the cleanup; nothing happens in a browser. */
export async function onLink(fn: (url: string) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<string>("site-manager-link", (e) => fn(e.payload));
}
