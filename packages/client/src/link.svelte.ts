// The link to a server (Svelte 5 runes), without any show or library state: finding the server
// at an address, the key to use for it (this computer's site keys), pairing (a code, or a site
// admin's approval), and who the server is. A page that only manages the site (a standalone
// admin entry) uses it as Oriel's main view does: it opens its own connection in `hooks.open`.
//
// On the desktop, a PC whose Vesper Launcher is in a site gets the app's key from the Launcher
// (`launcher.ts`): asked at start (`fromLauncher`) and whenever Oriel has no working key for a
// server of that site; a Launcher's key the site refuses is re-issued once.

import type { AppKeyHandoff, ServerInfo, SiteStatus } from "$protocol";
import { PROTOCOL_VERSION } from "$protocol";
import { DEFAULT_PORT, SERVER_NAME } from "./config";
import { ApiRequestError, RestClient, normaliseBaseUrl } from "./rest";
import { isTauri } from "./tauri";
import { startAddress } from "./address";
import { cleanComputerName, defaultComputerName } from "./computerName";
import { awaitPairing, isPending, pairingEndedText, type WaitControl } from "./pairing";
import { keyForSite, siteOf } from "./siteKey";
import type { Credentials } from "./storage";
import { LauncherKeys } from "./launcher";
import { errorText } from "./errors";

/** The preference holding the name this computer pairs with. */
const COMPUTER_NAME_PREF = "computerName";

/** The connect screen's line after the site removed this computer (socket closed with 4003). */
export const REVOKED_TEXT = "This computer was removed from the site. Pair again.";

export interface PairingNeeded {
  baseUrl: string;
  server: ServerInfo;
  /** Waiting for a site admin's approval (no code, or a relayed pairing). */
  waiting?: boolean;
  /** Typed at a server of the site that isn't its server, the code was wrong or expired: the
   *  pairing waits for approval, and the code may be typed again. */
  codeWrong?: boolean;
  /** Pairing only for the site key (an Oriel on a show box itself, for the Codex box's
   *  uploads and collections): afterwards (or on Back) Oriel connects to this address again. */
  returnTo?: string;
}

/** What the link's owner does once a server is reached with a working key (or as the server
 *  machine itself), and when it lets go of it. */
export interface LinkHooks {
  /** Opens the connection: `token` is the key to send (`null`: the server machine itself). */
  open(baseUrl: string, info: ServerInfo, token: string | null): void;
  /** Closes the open connection (back to the connect screen). */
  close(): void;
}

/** How a link chooses its key. */
export interface LinkOptions {
  /**
   * On the server machine itself (the server answers `GET /server` without a key with
   * `auth: "local"`), connect as the trusted local machine, without a key, even when a key is
   * saved for the server: the web admin panel opened there is the site's admin as the server
   * machine, whatever PC role a key saved in that browser has. Oriel keeps using its key (its
   * PC's identity: its name and role in the site, its presence) and leaves this off.
   */
  preferLocal?: boolean;
}

export class ServerLink {
  /** The server connected to (refreshed by the owner's reloads). */
  server = $state.raw<ServerInfo | null>(null);
  baseUrl = $state("");

  // Connect screen
  connecting = $state(false);
  connectError = $state<string | null>(null);
  pairing = $state.raw<PairingNeeded | null>(null);
  /** The site removed this computer (its key was revoked): the connect screen says so. */
  revoked = $state(false);
  /** The site this PC's Launcher handed Oriel its key for (the connect screen lists it as
   *  Linked), or null. */
  launcherSite = $state.raw<AppKeyHandoff | null>(null);

  /** The pairing waiting for approval, if any (cancelled when the user goes back). */
  private pairingWait: WaitControl | null = null;
  /** Its id at the server, to take it back when the user goes back or types the code again. */
  private pendingPairing: { rest: RestClient; id: string } | null = null;

  constructor(
    private hooks: LinkHooks,
    /** The app's store of remembered servers and keys. */
    private readonly creds: Credentials,
    /** This PC's Launcher, asked for the app's key (`new LauncherKeys("oriel")`). */
    readonly launcher: LauncherKeys,
    private readonly opts: LinkOptions = {},
  ) {}

  /**
   * Asks this PC's Launcher for the PC's key for the app (desktop start) and keeps it as the key for
   * its site. Returns the handoff, or null (no Launcher, not in a site, a browser).
   */
  async fromLauncher(): Promise<AppKeyHandoff | null> {
    const h = await this.launcher.handoff();
    if (!h) return null;
    await this.launcher.adopt(h, this.creds);
    this.launcherSite = h;
    return h;
  }

  /**
   * The Launcher's key for site `siteId`, when this computer has no working one there: the
   * key it hands over, or, when that is the key just refused (`refused`), a re-issued one
   * (once). Kept as the site's key. Null when the Launcher has none for that site.
   */
  private async launcherKey(siteId: string, refused: string | null): Promise<string | null> {
    let h = await this.launcher.handoff();
    if (!h || h.siteId !== siteId) return null;
    if (refused && h.key.token === refused) h = await this.launcher.reissue();
    if (!h || h.siteId !== siteId || h.key.token === refused) return null;
    await this.launcher.adopt(h, this.creds);
    this.launcherSite = h;
    return h.key.token;
  }

  /** Where to connect first: the last server, else this page's own origin (browser build),
   *  else the server on this PC (`startAddress`). */
  defaultAddress(): string {
    return startAddress(this.creds.lastServer()?.baseUrl ?? null, typeof location !== "undefined" ? location : null, isTauri());
  }

  /**
   * Connects to a server (the connect screen). `site`: the site's Codex box and this client's
   * site key, tried there when this computer has no key saved for it (a site key works on
   * every server of the site).
   */
  async connect(address: string, quiet = false, site?: { serverId: string; token: string | null }): Promise<void> {
    this.connectError = null;
    this.pairing = null;
    let baseUrl: string;
    try {
      baseUrl = normaliseBaseUrl(address, DEFAULT_PORT);
    } catch (e) {
      this.connectError = errorText(e);
      return;
    }
    this.connecting = true;
    try {
      const anon = new RestClient({ baseUrl, token: () => null, timeoutMs: 4000 });
      const first = await anon.serverInfo();
      if (first.protocolVersion !== PROTOCOL_VERSION) {
        throw new Error(
          `This server speaks protocol version ${first.protocolVersion}; this app needs version ${PROTOCOL_VERSION}. Update the app or the server.`,
        );
      }
      // The server machine itself, when the owner prefers it: no key.
      if (this.opts.preferLocal && first.auth === "local") {
        this.begin(baseUrl, first, null);
        return;
      }
      // The key for this server's site (`siteOf`): its own, else one saved at another server of
      // its site, else the Codex box's key the caller passed.
      // (A key from this PC's Launcher first: one Oriel paired with before is an older row.)
      const fromLauncher = this.creds.keySource(first.siteId) === "launcher" && first.siteId ? this.creds.siteToken(first.siteId) : null;
      const saved = keyForSite(first.siteId, [
        fromLauncher,
        this.creds.token(first.id),
        first.siteId ? this.creds.siteToken(first.siteId) : null,
        site?.token && (first.id === site.serverId || (first.siteId && siteOf(site.token) === first.siteId)) ? site.token : null,
      ]);
      const shown = saved ? await new RestClient({ baseUrl, token: () => saved }).serverInfo() : first;
      if (shown.auth === "unpaired") {
        const wasLauncher = !!saved && saved === fromLauncher;
        // Forget the key that was refused (maybe one saved at another server of the site).
        if (saved) this.creds.forgetKey(shown.id, saved);
        // No working key: this PC's Launcher may hold one for the site (re-issued once when
        // the refused key was the Launcher's).
        const fresh = first.siteId ? await this.launcherKey(first.siteId, wasLauncher ? saved : null) : null;
        const again = fresh ? await new RestClient({ baseUrl, token: () => fresh }).serverInfo() : null;
        if (fresh && again && again.auth !== "unpaired") {
          if (again.auth === "paired" && this.creds.token(again.id) !== fresh) this.creds.setToken(again.id, fresh, again.siteId);
          this.begin(baseUrl, again, again.auth === "local" ? null : fresh);
          return;
        }
        if (fresh && again) this.creds.forgetKey(again.id, fresh);
        this.pairing = { baseUrl, server: shown };
        return;
      }
      // A key saved at another server of the site (or the Codex box's) works here: save it for
      // this server too, so siteKey() finds it for uploads, and Forget forgets it.
      if (saved && shown.auth === "paired" && this.creds.token(shown.id) !== saved) this.creds.setToken(shown.id, saved, shown.siteId);
      this.begin(baseUrl, shown, shown.auth === "local" ? null : saved);
    } catch (e) {
      const host = baseUrl.replace(/^https?:\/\//, "");
      const msg =
        e instanceof ApiRequestError && (e.code === "network" || e.code === "timeout")
          ? `Could not reach a server at ${host}. Check that the server is running and the address is right.`
          : e instanceof ApiRequestError && e.status === 404
            ? `${host} answered, but it is not a ${SERVER_NAME} server.`
            : errorText(e);
      if (!quiet || !(e instanceof ApiRequestError)) this.connectError = msg;
    } finally {
      this.connecting = false;
    }
  }

  /** Takes the waiting pairing back at the server (best effort: a failure is ignored; it
   *  ends unanswered there anyway). */
  private withdrawPairing() {
    const p = this.pendingPairing;
    this.pendingPairing = null;
    if (p) void p.rest.withdrawPairing(p.id).catch(() => {});
  }

  /** The name this computer pairs with (the operator's, else the platform and browser). */
  computerName(): string {
    return cleanComputerName(this.creds.pref(COMPUTER_NAME_PREF) ?? "") || defaultComputerName(globalThis.navigator?.userAgent ?? "", isTauri());
  }

  /** Remembers the name this computer pairs with (empty: the default again). */
  setComputerName(name: string): void {
    this.creds.setPref(COMPUTER_NAME_PREF, cleanComputerName(name));
  }

  /** Pairs with the code shown on the server, or (`null`) asks a site admin's approval. */
  async pair(code: string | null): Promise<void> {
    const p = this.pairing;
    if (!p) return;
    this.connectError = null;
    this.connecting = true;
    if (this.pairingWait) this.pairingWait.cancelled = true;
    const ctl: WaitControl = { cancelled: false };
    this.pairingWait = ctl;
    try {
      const rest = new RestClient({ baseUrl: p.baseUrl, token: () => null });
      const first = await rest.pair(code?.trim() || null, this.computerName(), !isTauri());
      let res = first;
      if (isPending(first)) {
        this.pendingPairing = { rest, id: first.pairingId };
        this.pairing = { ...p, waiting: true, codeWrong: !!first.codeWrong };
        this.connecting = false;
        const got = await awaitPairing(rest, first, ctl);
        if (!got || ctl.cancelled) return;
        if (this.pendingPairing?.id === first.pairingId) this.pendingPairing = null;
        res = got;
      }
      if (isPending(res)) return;
      // The key is made: keep it even if the operator went back meanwhile (the next connect
      // to this server uses it), but go on to the server only if they are still here.
      this.creds.setToken(p.server.id, res.token, p.server.siteId);
      if (ctl.cancelled) return;
      if (p.returnTo) {
        // Paired for the key only: back to the box Oriel came from.
        this.pairing = null;
        await this.connect(p.returnTo);
        return;
      }
      const info = await new RestClient({ baseUrl: p.baseUrl, token: () => res.token }).serverInfo();
      if (ctl.cancelled) return;
      this.pairing = null;
      this.begin(p.baseUrl, info, res.token);
    } catch (e) {
      if (ctl.cancelled) return;
      // (Answered: refused, or ended unanswered: nothing to take back.)
      if (this.pairingWait === ctl) this.pendingPairing = null;
      if (this.pairing?.waiting) this.pairing = { ...this.pairing, waiting: false, codeWrong: false };
      this.connectError =
        e instanceof ApiRequestError && e.code === "unauthorized"
          ? "That code is not right. Check the code shown on the server and try again."
          : (pairingEndedText(e) ?? errorText(e));
    } finally {
      if (this.pairingWait === ctl) this.pairingWait = null;
      this.connecting = false;
    }
  }

  /** Stops waiting for approval and goes back to typing the code (after a wrong one). */
  retryCode() {
    if (this.pairingWait) this.pairingWait.cancelled = true;
    this.pairingWait = null;
    this.withdrawPairing();
    if (this.pairing) this.pairing = { ...this.pairing, waiting: false, codeWrong: false };
    this.connectError = null;
  }

  cancelPairing() {
    const back = this.pairing?.returnTo;
    this.revoked = false;
    if (this.pairingWait) this.pairingWait.cancelled = true;
    this.pairingWait = null;
    this.withdrawPairing();
    this.pairing = null;
    this.connectError = null;
    // Pairing only for the key: back to the box Oriel came from.
    if (back) void this.connect(back);
  }

  /** Forgets this server's key (and the last server) and closes the connection. */
  forgetServer() {
    // (The key this connection used is saved for this server at connect, even one saved at
    // another server of the site: forgetting it here forgets it for the site too.)
    if (this.server) this.creds.setToken(this.server.id, null);
    this.creds.setLastServer(null);
    this.hooks.close();
  }

  /** The server is reached with a working key: remember it and open the connection. */
  private begin(baseUrl: string, info: ServerInfo, token: string | null) {
    this.revoked = false;
    this.baseUrl = baseUrl;
    this.server = info;
    this.creds.setLastServer({ id: info.id, name: info.name, baseUrl });
    this.hooks.open(baseUrl, info, token);
    void this.refreshLauncherSiteName(baseUrl, info, token);
  }

  /** The Launcher's site name is its best guess (a Launcher key can't read the site): once
   *  connected to a server of that site, it is the site's own (`GET /site`). */
  private async refreshLauncherSiteName(baseUrl: string, info: ServerInfo, token: string | null) {
    const h = this.launcherSite;
    if (!h || !info.siteId || info.siteId !== h.siteId) return;
    try {
      const site = await new RestClient({ baseUrl, token: () => token, timeoutMs: 4000 }).get<SiteStatus>("/site");
      if (this.launcherSite === h && site.name) this.launcherSite = { ...h, siteName: site.name };
    } catch {
      /* keep the Launcher's */
    }
  }

  /**
   * The site refused the key of the open connection: a Launcher's key is re-issued once
   * through the Launcher and Oriel connects again with it. True when it did.
   */
  private async reissued(server: ServerInfo, baseUrl: string): Promise<boolean> {
    const key = this.creds.token(server.id);
    const siteId = server.siteId;
    if (!key || !siteId || this.creds.keySource(siteId) !== "launcher" || this.creds.siteToken(siteId) !== key) return false;
    this.creds.forgetKey(server.id, key);
    const fresh = await this.launcherKey(siteId, key);
    if (!fresh) return false;
    await this.connect(baseUrl, true);
    return !this.pairing;
  }

  /** The key was revoked (the socket closed with 4003): a Launcher's key is re-issued once;
   *  else it is forgotten and the connect screen asks to pair again. */
  async keyRevoked(): Promise<void> {
    const server = this.server;
    const baseUrl = this.baseUrl;
    this.hooks.close();
    if (server && (await this.reissued(server, baseUrl))) return;
    if (server) this.creds.setToken(server.id, null);
    if (server) this.pairing = { baseUrl, server: { ...server, auth: "unpaired" } };
    this.revoked = true;
  }

  /** The server says this computer isn't paired any more (`info.auth: unpaired`): a
   *  Launcher's key is re-issued once; else back to the connect screen to pair again. */
  async unpaired(info: ServerInfo): Promise<void> {
    const baseUrl = this.baseUrl;
    const server = this.server;
    this.hooks.close();
    if (server && (await this.reissued(server, baseUrl))) return;
    this.pairing = { baseUrl, server: info };
    this.connectError = "This computer is no longer paired with the server. Enter the code shown on the server.";
  }
}
