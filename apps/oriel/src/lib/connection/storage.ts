// Remembered servers and pairing tokens (localStorage in the web build).

import { LEGACY_STORAGE_PREFIX, STORAGE_PREFIX } from "../config";
import { siteOf } from "./siteKey";

export interface KVStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

function defaultStore(): KVStore | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

export interface SavedServer {
  /** Server ID (stable across address changes). */
  id: string;
  name: string;
  /** Origin, e.g. http://booth.local:5555 */
  baseUrl: string;
}

/** Where a site key came from: this PC's Vesper Launcher, or Oriel's own pairing. */
export type KeySource = "launcher" | "paired";

export class Credentials {
  constructor(private kv: KVStore | null = defaultStore()) {}

  private get(key: string): string | null {
    try {
      const v = this.kv?.getItem(STORAGE_PREFIX + key) ?? null;
      if (v !== null || !this.kv) return v;
      // Saved before the rename: move it to the new prefix.
      const legacy = this.kv.getItem(LEGACY_STORAGE_PREFIX + key);
      if (legacy !== null) {
        this.kv.setItem(STORAGE_PREFIX + key, legacy);
        this.kv.removeItem(LEGACY_STORAGE_PREFIX + key);
      }
      return legacy;
    } catch {
      return null;
    }
  }

  private set(key: string, value: string | null): void {
    try {
      this.kv?.removeItem(LEGACY_STORAGE_PREFIX + key);
      if (value === null) this.kv?.removeItem(STORAGE_PREFIX + key);
      else this.kv?.setItem(STORAGE_PREFIX + key, value);
    } catch {
      /* storage blocked: the app still works, it just forgets */
    }
  }

  /** Token for a server ID. */
  token(serverId: string): string | null {
    return this.get(`token.${serverId}`);
  }

  /**
   * Saves (or, `null`, forgets) the key for a server. A site key is kept by its site too (a site
   * key works on every server of its site), but only when `serverSite`, the site of the server
   * that gave or took it (`ServerInfo.siteId`), is the site the key names: the key's claims are
   * read unchecked, so a server can't put a key in another site's place.
   */
  setToken(serverId: string, token: string | null, serverSite?: string | null): void {
    const old = this.token(serverId);
    this.set(`token.${serverId}`, token);
    // The server's key forgotten or replaced by another of its site: forgotten for that site
    // too. (Replaced by a key of another site, the server moved: the old site's key still
    // works on that site's servers.)
    if (old && old !== token && (token === null || siteOf(token) === siteOf(old))) this.dropSiteKey(old);
    const site = token ? siteOf(token) : null;
    if (site && site === serverSite && this.get(`siteKey.${site}`) !== token) {
      this.set(`siteKey.${site}`, token);
      // A new key for the site: paired here unless the caller says it is the Launcher's.
      this.set(`keySource.${site}`, null);
    }
  }

  /** Where this computer's key for site `siteId` came from ("paired": Oriel paired by itself). */
  keySource(siteId: string | null | undefined): KeySource {
    return siteId && this.get(`keySource.${siteId}`) === "launcher" ? "launcher" : "paired";
  }

  /** Records where the site's key came from (after `setToken`). */
  setKeySource(siteId: string, source: KeySource): void {
    this.set(`keySource.${siteId}`, source === "launcher" ? "launcher" : null);
  }

  /**
   * Forgets a key a server refused or that was revoked (`key`: the one actually sent, which
   * may have been saved for another server of the site): from this server, and from its site.
   */
  forgetKey(serverId: string, key: string): void {
    if (this.token(serverId) === key) this.set(`token.${serverId}`, null);
    this.dropSiteKey(key);
  }

  private dropSiteKey(key: string): void {
    const site = siteOf(key);
    if (site && this.get(`siteKey.${site}`) === key) {
      this.set(`siteKey.${site}`, null);
      this.set(`keySource.${site}`, null);
    }
  }

  /** This client's key for site `siteId` (`siteOf`), saved from any server of that site. */
  siteToken(siteId: string): string | null {
    return this.get(`siteKey.${siteId}`);
  }

  lastServer(): SavedServer | null {
    const raw = this.get("lastServer");
    if (!raw) return null;
    try {
      const v = JSON.parse(raw) as SavedServer;
      return typeof v.baseUrl === "string" && typeof v.id === "string" ? v : null;
    } catch {
      return null;
    }
  }

  setLastServer(s: SavedServer | null): void {
    this.set("lastServer", s ? JSON.stringify(s) : null);
  }

  /** Small UI preferences (grid size, panel choices). */
  pref(key: string): string | null {
    return this.get(`pref.${key}`);
  }

  setPref(key: string, value: string): void {
    this.set(`pref.${key}`, value);
  }
}
