// Site access in words and checks (plain TypeScript, unit tested): the three access setups,
// the admin password form, what this window acts as, pairing codes (their countdown, when to
// read them again, the role they give), the PCs' app keys and the role an approval gives.
// README: "Site access and pairing".

import type { AccessSetup, PcRole, SitePairingCode, SitePc, SiteSession, SiteSetupState, SiteUser } from "$protocol";
import { ROLE_NAME } from "../../connection/siteSession";
import { ago } from "./logic";

/** The admin password's least length (`protocol::ADMIN_PASSWORD_MIN_CHARS`). */
export const ADMIN_PASSWORD_MIN = 8;

/** The access setups, in the order Oriel offers them, with plain explanations. */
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
    ? "A PC that pairs with this code becomes an Admin PC, because the site isn't set up yet. Once it is set up, this code gives Operator."
    : "A PC that pairs with this code becomes an Operator PC. For an Admin PC, make a one-time Admin code, or change the PC's role after it paired.";
}

/** One of a PC's apps and where its key stands. */
export interface PcApp {
  app: "launcher" | "oriel";
  /** `ok`: it holds its key; `waiting`: made, not used yet (Oriel not installed); `none`. */
  state: "ok" | "waiting" | "none";
  text: string;
}

/** A PC's app keys: its Launcher's (when it has one) and Oriel's. */
export function pcApps(pc: Pick<SitePc, "launcher" | "orielState" | "browser">): PcApp[] {
  const out: PcApp[] = [];
  if (pc.launcher) out.push({ app: "launcher", state: "ok", text: "Launcher" });
  if (pc.orielState === "inUse") out.push({ app: "oriel", state: "ok", text: pc.browser ? "Oriel in a browser" : "Oriel" });
  else if (pc.orielState === "notInstalled") out.push({ app: "oriel", state: "waiting", text: "Oriel not installed yet" });
  else out.push({ app: "oriel", state: "none", text: "No Oriel (a display PC)" });
  return out;
}

/** A display-only PC: no Oriel key at all ("No Oriel (a display PC)"), so its role (what its
 *  Oriel may do) means nothing and isn't offered. */
export function displayOnly(pc: Pick<SitePc, "oriel" | "orielState">): boolean {
  return !pc.oriel && pc.orielState === "none";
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
export function removePcText(pc: Pick<SitePc, "name" | "launcher" | "oriel">, thisPc: boolean): string {
  const keys = [pc.launcher && "its Launcher's", pc.oriel && "Oriel's"].filter(Boolean).join(" and ");
  return `“${pc.name}” leaves the site: every key it holds${keys ? ` (${keys})` : ""} stops working on every server of the site at once.${thisPc ? " This is this PC: Oriel here pairs again afterwards." : " It can pair again later."}`;
}
