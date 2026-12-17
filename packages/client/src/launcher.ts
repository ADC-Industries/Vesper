// The PC's app key from this machine's Vesper Launcher (README "Site access and pairing"):
// a PC whose Launcher paired with the site holds one key per app (Oriel, Transept, Cantor: `PcApp`),
// and hands each to its app on the same PC. The Launcher's local API refuses web pages, so the
// desktop shell asks it (the Tauri commands `launcher_app_key` and `launcher_app_key_reissue`,
// both taking `{ app }`); in a browser there is no Launcher to ask.
//
// Keys are kept with where they came from (`KeySource`): "launcher" (this PC's Launcher) or
// "paired" (Oriel paired by itself). A Launcher's key the site refuses (`401`) is re-issued once
// through the Launcher. When the Launcher's key arrives while the app holds a key it paired by
// itself for the same site, that older row (an app-only PC row) is removed with its own key
// (`DELETE /api/v1/site/pcs/me`) and the key forgotten: one row per PC.
//
// The site's server is reached through the Launcher's link (owner: all app traffic goes through
// IDN's link, the LAN included): the Launcher keeps one link per PC and a local proxy on loopback
// (`GET /launcher/v1/link`, the shell command `launcher_link`); `ServerLink` sends everything for
// the Launcher's site server to that proxy (`link.svelte.ts`).

import type { AppKeyHandoff, LauncherLink, PcApp } from "$protocol";
import { RestClient } from "./rest";
import type { Credentials } from "./storage";

/** Calls a desktop shell command (Tauri's `invoke`). */
export type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** The desktop shell's `invoke`, or null in a browser. */
export async function shellInvoke(): Promise<Invoke | null> {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke as Invoke;
}

/** Removes the PC row that `oldKey` belongs to, at the site's server `baseUrl`. */
export type RemoveOwnRow = (baseUrl: string, oldKey: string) => Promise<void>;

/** `DELETE /api/v1/site/pcs/me` with the old key (`409`: that row has a Launcher key: kept). */
export const removeOwnRow: RemoveOwnRow = async (baseUrl, oldKey) => {
  await new RestClient({ baseUrl, token: () => oldKey, timeoutMs: 4000 }).request<void>("DELETE", "/site/pcs/me");
};

/** The desktop shell's commands that ask this PC's Launcher (`src-tauri/src/launcher.rs`). */
export const LAUNCHER_APP_KEY = "launcher_app_key";
export const LAUNCHER_APP_KEY_REISSUE = "launcher_app_key_reissue";
export const LAUNCHER_LINK = "launcher_link";

/** The apps' words while the Launcher's link to site `site` isn't up. */
export const linkWaitText = (site: string): string => `Waiting for the Launcher's connection to ${site || "the site"}…`;

/** The apps' words for a PC paired before the site's link existed (`LauncherLink.pairAgain`). */
export const pairAgainText = (site: string): string =>
  `Pair this PC again to connect. It was paired with ${site || "the site"} before the site's link existed, so its apps can't reach the server. In the Vesper Launcher (This PC), leave the site, then join it again.`;

/** This PC's Launcher, asked for the PC's key for one app (`app`: "oriel", "transept", "cantor"). */
export class LauncherKeys {
  /** The handoff last received (the connect screen lists its site as Linked). */
  last: AppKeyHandoff | null = null;

  constructor(
    readonly app: PcApp,
    private invoke: () => Promise<Invoke | null> = shellInvoke,
    private removeRow: RemoveOwnRow = removeOwnRow,
  ) {}

  /** The PC's key for the app as the Launcher holds it; null when there is none (not in a
   *  site, a display box, no Launcher, or a browser). */
  handoff(): Promise<AppKeyHandoff | null> {
    return this.ask(LAUNCHER_APP_KEY);
  }

  /** The PC's link to its site and the apps' proxy; null when no Launcher answers (or a
   *  browser). */
  async link(): Promise<LauncherLink | null> {
    const invoke = await this.invoke().catch(() => null);
    if (!invoke) return null;
    try {
      return (await invoke<LauncherLink>(LAUNCHER_LINK)) ?? null;
    } catch {
      return null;
    }
  }

  /** A fresh key for the app on the PC (the site refused the one before); null when it can't. */
  reissue(): Promise<AppKeyHandoff | null> {
    return this.ask(LAUNCHER_APP_KEY_REISSUE);
  }

  private async ask(cmd: string): Promise<AppKeyHandoff | null> {
    const invoke = await this.invoke().catch(() => null);
    if (!invoke) return null;
    try {
      const h = await invoke<AppKeyHandoff | null>(cmd, { app: this.app });
      const good = !!h?.key?.token && !!h.siteId && h.app === this.app;
      if (good) this.last = h;
      return good ? h : null;
    } catch {
      // No Launcher answered (or it refused): the app pairs by itself as before.
      return null;
    }
  }

  /**
   * Keeps the handoff's key as this computer's key for its site and its server, marked as the
   * Launcher's. A different key the app paired by itself for that site is an older app-only row:
   * it is removed at the site's server with that old key (best effort), then forgotten. The
   * removal goes through the Launcher's link (its proxy) while that is up, as all the apps'
   * traffic to the site's server does (it works off-site too); else to the server's address.
   */
  async adopt(h: AppKeyHandoff, store: Credentials): Promise<void> {
    const old = store.siteToken(h.siteId) ?? store.token(h.serverId);
    if (old && old !== h.key.token) {
      if (store.keySource(h.siteId) !== "launcher") {
        const l = await this.link();
        const viaLink = l?.proxy && l.connected && (!l.serverId || l.serverId === h.serverId) ? l.proxy : null;
        await this.removeRow(viaLink ?? h.baseUrl, old).catch(() => {});
      }
      store.forgetKey(h.serverId, old);
    }
    store.setToken(h.serverId, h.key.token, h.siteId);
    store.setKeySource(h.siteId, "launcher");
    this.last = h;
  }
}
