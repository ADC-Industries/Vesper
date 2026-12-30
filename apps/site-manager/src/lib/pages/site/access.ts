// Site access in words and checks (plain TypeScript, unit tested): the three access setups,
// the admin password form, what this window acts as, pairing codes (their countdown, when to
// read them again, the role they give), the PCs' app keys and the role an approval gives.
// README: "Site access and pairing".

import type { AccessSetup, PcApp, PcRole, SitePairingCode, SitePc, SiteSession, SiteSetupState, SiteUser } from "$protocol";
import { ROLE_NAME } from "@vesper/client";
import { ADMIN_PASSWORD_MIN, ago } from "@vesper/client/site";

/** The access setups, in the order they are offered, with plain explanations. */
export const ACCESS_SETUPS: { value: AccessSetup; name: string; desc: string }[] = [
  {
    value: "open",
    name: "Open",
    desc: "Every paired PC can do everything, admin actions too: approving and removing PCs and devices, pairing codes, these settings. Pairing with the server is the only gate.",
  },
  {
    value: "operatorPcs",
    name: "Operator PCs + admin password",
    desc: "Each PC acts with its own role. Operator PCs run the show; for admin actions, someone types the site's admin password in that window (Unlock admin). The window locks again on Lock, or 30 minutes after its last admin action.",
  },
  {
    value: "users",
    name: "Full users",
    desc: "People sign in with their own user name and password and act with their own role (Admin, Operator or Viewer), whichever PC they use. A window nobody signed in to can only view the site.",
  },
];

/** An access setup's name. */
export function accessName(a: AccessSetup): string {
  return ACCESS_SETUPS.find((s) => s.value === a)?.name ?? a;
}

/** The PC roles in words. */
export const PC_ROLE_NAME: Record<PcRole, string> = { operator: "Operator", admin: "Admin" };

/** Why the site can't switch to `to` yet (the server answers `409` then), or null. */
export function setupSwitchProblem(to: AccessSetup, site: { adminPasswordSet: boolean; users: Pick<SiteUser, "role">[] }): string | null {
  if (to === "operatorPcs" && !site.adminPasswordSet) return "Set the admin password first: Operator PCs unlock admin with it.";
  if (to === "users" && !site.users.some((u) => u.role === "admin")) return "Add a user with the Admin role first, so someone can sign in as an admin.";
  return null;
}

/** What's wrong with the admin password form, or null. `needCurrent`: one is set already. */
export function adminPasswordProblem(f: { current: string; password: string; again: string }, needCurrent: boolean): string | null {
  if (needCurrent && !f.current) return "Type the admin password it has now.";
  if ([...f.password].length < ADMIN_PASSWORD_MIN) return `The new password needs at least ${ADMIN_PASSWORD_MIN} characters.`;
  if (f.password !== f.again) return "The two new passwords differ.";
  return null;
}

/** What this window acts as on the site, in one line. */
export function windowLine(you: SiteSession): string {
  if (!you.pc && you.unlocked) {
    const min = you.unlockSecondsLeft ? Math.max(1, Math.ceil(you.unlockSecondsLeft / 60)) : null;
    return `Signed in with the site's admin password${min ? `: it locks after ${min} min without a change` : ""}. This computer isn't added to the site.`;
  }
  if (!you.pc) return "This is the server machine itself: it is always the site's Admin.";
  if (you.access === "open") return "The site is Open: every paired PC acts as Admin, so there is nothing to unlock.";
  if (you.access === "operatorPcs") {
    if (you.unlocked) {
      const min = you.unlockSecondsLeft ? Math.max(1, Math.ceil(you.unlockSecondsLeft / 60)) : null;
      return `Admin is unlocked in this window${min ? `: it locks after ${min} min without an admin action` : ""}. Other windows aren't unlocked.`;
    }
    return `This PC acts as ${PC_ROLE_NAME[you.pc.role]}. Unlock admin for admin actions in this window.`;
  }
  if (you.signedIn) return `Signed in as ${you.user ?? "a user"} (${you.userRole ? ROLE_NAME[you.userRole] : you.role ? ROLE_NAME[you.role] : "view only"}) in this window.`;
  return "Nobody is signed in to this window: it can only view the site. Sign in to do more.";
}

/** Seconds a code has left, `readAt` (ms) being when it was read. */
export function secondsLeft(c: Pick<SitePairingCode, "expiresInSeconds">, readAt: number, now: number): number {
  return Math.max(0, c.expiresInSeconds - Math.floor((now - readAt) / 1000));
}

/** True when a code shown ran out, so the codes are read again (the rolling code is new then). */
export function codesStale(codes: (Pick<SitePairingCode, "expiresInSeconds"> | null)[], readAt: number, now: number): boolean {
  return codes.some((c) => !!c && secondsLeft(c, readAt, now) <= 0);
}

/** The rolling code's role, explained. */
export function rollingRoleText(c: Pick<SitePairingCode, "role">): string {
  return c.role === "admin"
    ? "The device becomes an Admin, because the site isn't set up yet. Once it is, this code gives Operator."
    : "The device becomes an Operator. You can change that later under Devices.";
}

/** The apps that hold a key per PC, in the order a PC's row lists them, with their names. */
export const PC_APPS: readonly { app: PcApp; name: string }[] = [
  { app: "oriel", name: "Oriel" },
  { app: "site-manager", name: "Site Manager" },
  { app: "transept", name: "Transept" },
  { app: "cantor", name: "Cantor | Live" },
];

/** One of a PC's apps and where its key stands. */
export interface PcAppChip {
  app: "launcher" | PcApp | "none";
  /** `ok`: it holds its key; `waiting`: made, not used yet (the app not installed); `none`. */
  state: "ok" | "waiting" | "none";
  text: string;
}

/** A PC's app keys: its Launcher's (when it has one), then each app's. A PC with a Launcher
 *  lists every app (one it holds no key for yet gets one from the Launcher once installed); a
 *  PC paired by an app alone lists only that key (Oriel's; a browser's: "Vesper in a browser"). */
export function pcApps(pc: Pick<SitePc, "launcher" | "apps" | "browser">): PcAppChip[] {
  const out: PcAppChip[] = [];
  if (pc.launcher) out.push({ app: "launcher", state: "ok", text: "Launcher" });
  const held = pc.apps ?? [];
  if (!held.length) {
    out.push({ app: "none", state: "none", text: "No apps (a display PC)" });
    return out;
  }
  for (const { app, name } of PC_APPS) {
    const k = held.find((a) => a.app === app);
    if (k?.state === "inUse") out.push({ app, state: "ok", text: pc.browser && app === "oriel" ? "Vesper in a browser" : name });
    else if (k || pc.launcher) out.push({ app, state: "waiting", text: `${name} not installed yet` });
  }
  return out;
}

/** A display-only PC: no app key at all ("No apps (a display PC)"), so its role (what its apps
 *  may do) means nothing and isn't offered. */
export function displayOnly(pc: Pick<SitePc, "apps">): boolean {
  return !pc.apps?.length;
}

/** A PC's "last seen", in words. */
export function lastSeenText(pc: Pick<SitePc, "lastSeen">, now = Date.now()): string {
  return pc.lastSeen ? ago(pc.lastSeen, now) : "Not yet";
}

/** The role an approval gives unless someone picks another: Admin while the site isn't set up
 *  (the server's own default), else Operator. */
export function defaultApproveRole(setup: Pick<SiteSetupState, "setUp"> | null | undefined): PcRole {
  return setup && !setup.setUp ? "admin" : "operator";
}

/** What "Remove" does to a PC, for its confirmation. */
export function removePcText(pc: Pick<SitePc, "name" | "launcher" | "apps">, thisPc: boolean): string {
  const apps = PC_APPS.filter(({ app }) => pc.apps?.some((a) => a.app === app)).map(({ name }) => `${name}'s`);
  const all = [pc.launcher ? "its Launcher's" : null, ...apps].filter((x): x is string => !!x);
  const keys = all.length > 1 ? `${all.slice(0, -1).join(", ")} and ${all[all.length - 1]}` : (all[0] ?? "");
  return `“${pc.name}” leaves the site: every key it holds${keys ? ` (${keys})` : ""} stops working on every server of the site at once.${thisPc ? " This is this PC: it has to pair again afterwards." : " It can pair again later."}`;
}
