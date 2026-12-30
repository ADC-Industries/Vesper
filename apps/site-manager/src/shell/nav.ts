// Site Manager's pages (plain TypeScript, unit tested): three groups in the left navigation
// (Site, Library, System), each page at `#/<id>`, and which of them the server connected to has.
// "Setup" is listed only while the site isn't set up.

import type { SetupView } from "@vesper/client/site";

export type PageId =
  | "overview"
  | "setup"
  | "devices"
  | "users"
  | "security"
  | "codex"
  | "collections"
  | "backups"
  | "cloud"
  | "remote"
  | "machine"
  | "outputs"
  | "logs";

export interface NavItem {
  id: PageId;
  name: string;
  /** The capability the server must announce for the page (absent: always). */
  cap?: string;
  /** Only on the site's own server (the site runs there), not on a machine that joined it. */
  siteServer?: true;
}

export interface NavGroup {
  name: string;
  items: NavItem[];
}

export const NAV: NavGroup[] = [
  {
    name: "Site",
    items: [
      { id: "overview", name: "Overview" },
      { id: "setup", name: "Setup" },
      { id: "devices", name: "Devices" },
      { id: "users", name: "Users" },
      { id: "security", name: "Security" },
    ],
  },
  {
    name: "Library",
    items: [
      { id: "codex", name: "Codex", cap: "codex" },
      { id: "collections", name: "Collections", cap: "codex" },
      { id: "backups", name: "Backups", cap: "codex" },
      { id: "cloud", name: "Cloud backup", siteServer: true },
    ],
  },
  {
    name: "System",
    items: [
      { id: "machine", name: "Server Status" },
      { id: "remote", name: "Remote access", siteServer: true },
      { id: "outputs", name: "Outputs" },
      { id: "logs", name: "Logs" },
    ],
  },
];

const ITEMS = new Map(NAV.flatMap((g) => g.items.map((i) => [i.id as string, i] as const)));

/** What the navigation needs to know of the server connected to. */
export interface NavFacts {
  setup: SetupView;
  has: (cap: string) => boolean;
  /** The site runs on this server. */
  siteServer: boolean;
}

/** True when `page` can be shown at the server connected to. */
export function pageAvailable(page: PageId, f: NavFacts): boolean {
  const i = ITEMS.get(page);
  if (!i) return false;
  if (page === "setup") return f.setup !== "none";
  return (!i.cap || f.has(i.cap)) && (!i.siteServer || f.siteServer);
}

/** The groups and pages to list; a group with none isn't. */
export function visibleNav(f: NavFacts): NavGroup[] {
  return NAV.map((g) => ({ ...g, items: g.items.filter((i) => pageAvailable(i.id, f)) })).filter((g) => g.items.length > 0);
}

/** The pages the server's events keep current (`siteChanged`, `codexChanged`): not read again
 *  every few seconds while the events socket is open. */
export const EVENT_PAGES: readonly PageId[] = ["setup", "security", "users", "codex", "collections", "backups", "remote", "cloud"];

/** Whether the poll reads `page` again (always while the events socket is closed). */
export function polled(page: PageId, eventsLive: boolean): boolean {
  return !eventsLive || !EVENT_PAGES.includes(page);
}

/** The page named `id`, or null. */
export function pageOf(id: string): PageId | null {
  return ITEMS.has(id) ? (id as PageId) : null;
}

/** The page a URL hash names (`#/devices`), or null. */
export function pageFromHash(hash: string): PageId | null {
  const id = /^#\/?([^/?#]+)/.exec(hash)?.[1];
  return id ? pageOf(id) : null;
}

export function hashOf(id: PageId): string {
  return `#/${id}`;
}

/** A page's name, as the navigation lists it. */
export function pageName(id: PageId): string {
  return ITEMS.get(id)?.name ?? id;
}

/** The page to open: the one asked for when the server has it, else Setup while the site isn't
 *  set up, else Overview. */
export function startPage(asked: PageId | null, f: NavFacts): PageId {
  if (asked && pageAvailable(asked, f)) return asked;
  return f.setup !== "none" ? "setup" : "overview";
}
