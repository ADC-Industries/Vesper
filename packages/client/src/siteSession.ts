// This window's site session (README "Site access and pairing", sessions): one Oriel window or
// browser tab. An unlock with the admin password (access `operatorPcs`) or a sign-in (`users`)
// answers the session's token once; the window sends it with the PC's key on every request as
// `X-Vesper-Session`. It is kept in this window's memory only: never in storage, so no other
// window (nor a duplicated tab) shares it, and it is gone when the window closes or reloads.
// It is dropped on lock and sign-out, and when the server says the session ended (idle, a
// restart, a change of the access setup): the window then acts with the PC's role alone.

import type { SiteRole, SiteSession } from "$protocol";

/** The roles in words. */
export const ROLE_NAME: Record<SiteRole, string> = { admin: "Admin", operator: "Operator", viewer: "Viewer" };

/** What a session lets this window do, in words: "Admin", "Operator", "view only". */
export function roleText(role: SiteRole | null | undefined): string {
  if (!role || role === "viewer") return "view only";
  return ROLE_NAME[role];
}

/** True when the session raises this window above the PC's own role (an unlock, a sign-in). */
export function elevated(you: Pick<SiteSession, "unlocked" | "signedIn"> | null | undefined): boolean {
  return !!you && (you.unlocked || you.signedIn);
}

/**
 * What to tell people when who this window acts as changed (`prev` → `next`), or null when
 * nothing worth saying changed (the same role, the first read, a change people made here and
 * see happen).
 */
export function sessionChangeText(prev: SiteSession | null | undefined, next: SiteSession): string | null {
  if (!prev) return null;
  if (prev.unlocked && !next.unlocked && !next.signedIn) return `Admin is locked again in this window: it acts as ${roleText(next.role)} now.`;
  if (prev.signedIn && !next.signedIn && !next.unlocked)
    return `${prev.user ? `${prev.user} is signed out` : "Signed out"} in this window: it acts as ${roleText(next.role)} now.`;
  if (prev.access !== next.access && (prev.role ?? null) !== (next.role ?? null)) return `The site's access setup changed: this window acts as ${roleText(next.role)} now.`;
  return null;
}

/** The session tokens of this window, by server (a session lives at the server that made it). */
export class WindowSessions {
  private tokens = new Map<string, string>();
  /** Who this window acted as at each server, as last read. */
  private seen = new Map<string, SiteSession>();

  /** The token to send to `serverId`, if this window holds one. */
  get(serverId: string | null | undefined): string | null {
    return serverId ? (this.tokens.get(serverId) ?? null) : null;
  }

  /** Keeps the token an unlock or a sign-in answered (`SiteSession.session`), and who it acts as. */
  started(serverId: string, you: SiteSession): void {
    if (you.session) this.tokens.set(serverId, you.session);
    const { session: _s, ...rest } = you;
    this.seen.set(serverId, rest);
  }

  /** Forgets the session at `serverId`: this window locked or signed out (nothing to tell). */
  drop(serverId: string): void {
    this.tokens.delete(serverId);
    this.seen.delete(serverId);
  }

  /**
   * Who this window acts as at `serverId` now (`GET /site/session`, `SiteStatus.you`): a token
   * whose session ended (neither unlocked nor signed in) is dropped. Returns what to tell
   * people when that changed (`sessionChangeText`), else null.
   */
  update(serverId: string, you: SiteSession): string | null {
    const prev = this.seen.get(serverId);
    this.seen.set(serverId, you);
    if (!elevated(you)) this.tokens.delete(serverId);
    return sessionChangeText(prev, you);
  }

  /** Forgets every session (Oriel let go of its connection). */
  clear(): void {
    this.tokens.clear();
    this.seen.clear();
  }
}

/** This window's sessions (one per window: a module of the window's own JavaScript). */
export const windowSessions = new WindowSessions();
