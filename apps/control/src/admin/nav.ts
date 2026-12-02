// The web admin panel's pages (plain TypeScript, unit tested): two groups in the left nav,
// Site administration and Maintenance & status, each page at `/admin/<id>` (the server serves
// admin.html for every path under /admin). "Setup" is listed only while the site isn't set up.

import type { SetupView } from "../lib/site/setup.svelte";

export type AdminPageId = "setup" | "security" | "pcs" | "codes" | "users" | "codex" | "updates" | "machine" | "status" | "machines" | "logs";

export interface NavItem {
  id: AdminPageId;
  name: string;
  /** The capability the server must announce for the page (absent: always). */
  cap?: string;
}

export interface NavGroup {
  name: string;
  items: NavItem[];
}

export const NAV: NavGroup[] = [
  {
    name: "Site administration",
    items: [
      { id: "setup", name: "Setup" },
      { id: "security", name: "Security" },
      { id: "pcs", name: "PCs" },
      { id: "codes", name: "Pairing codes" },
      { id: "users", name: "Users" },
      { id: "codex", name: "Codex", cap: "codex" },
      { id: "updates", name: "Updates", cap: "updates" },
    ],
  },
  {
    name: "Maintenance & status",
    items: [
      { id: "machine", name: "Server machine" },
      { id: "status", name: "Storage, GPU & network" },
      { id: "machines", name: "Machines online" },
      { id: "logs", name: "Logs" },
    ],
  },
];

const IDS = new Set<string>(NAV.flatMap((g) => g.items.map((i) => i.id)));

/** The groups and pages to list: those the server has, "Setup" only while it isn't set up. */
export function visibleNav(setup: SetupView, has: (cap: string) => boolean): NavGroup[] {
  return NAV.map((g) => ({ ...g, items: g.items.filter((i) => (i.id !== "setup" || setup !== "none") && (!i.cap || has(i.cap))) }));
}

/** The page a path names (`/admin/pcs` → `pcs`), or null for `/admin` itself and unknown ones. */
export function pageFromPath(pathname: string): AdminPageId | null {
  const m = /^\/admin\/([^/?#]+)/.exec(pathname);
  const id = m?.[1];
  return id && IDS.has(id) ? (id as AdminPageId) : null;
}

/** A page's path. */
export function pathOf(id: AdminPageId): string {
  return `/admin/${id}`;
}

/** The page to open: the one asked for, else Setup while the site isn't set up, else Security. */
export function startPage(asked: AdminPageId | null, setup: SetupView): AdminPageId {
  if (asked && (asked !== "setup" || setup !== "none")) return asked;
  return setup !== "none" ? "setup" : "security";
}
