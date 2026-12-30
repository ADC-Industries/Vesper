// The link to a server (Svelte 5 runes), without any show or library state: finding the server
// at an address, the key to use for it (this computer's site keys), pairing (a code, or a site
// admin's approval), and who the server is. A page that only manages the site (a standalone
// admin entry) uses it as Oriel's main view does: it opens its own connection in `hooks.open`.
//
// On the desktop, a PC whose Vesper Launcher is in a site gets the app's key from the Launcher
// (`launcher.ts`): asked at start (`fromLauncher`) and whenever Oriel has no working key for a
// server of that site; a Launcher's key the site refuses is re-issued once.
//
// The site's server the Launcher is linked to is reached THROUGH the Launcher's link (owner:
// all app traffic goes through IDN's link, the LAN included): requests and sockets go to the
// Launcher's local proxy (`LauncherLink.proxy`, loopback), never to the server's address.
// `address` stays the server's own address (shown, remembered); `baseUrl` is where requests go.
// While the link isn't up the connect screen shows one state, "Waiting for the Launcher's
// connection to <site>" (`linkWait`), and connects by itself once it is; a PC paired before the
// link existed is asked to pair again. Other servers (a browser build, a dev stub server, a
// server of another site) are reached at their address.

import type { AdminLoginDone, AdminLoginOffer, AppKeyHandoff, ServerInfo, SiteStatus } from "$protocol";
import { PROTOCOL_VERSION } from "$protocol";
import { DEFAULT_PORT, SERVER_NAME } from "./config";
import { ApiRequestError, RestClient, normaliseBaseUrl } from "./rest";
import { adminLoginAnswer, isTauri } from "./tauri";
import { startAddress } from "./address";
import { cleanComputerName, defaultComputerName } from "./computerName";
import { awaitPairing, isPending, pairingEndedText, type WaitControl } from "./pairing";
import { keyForSite, siteOf } from "./siteKey";
import type { Credentials } from "./storage";
import { LauncherKeys, linkWaitText, pairAgainText } from "./launcher";
import { errorText } from "./errors";

/** The preference holding the name this computer pairs with. */
const COMPUTER_NAME_PREF = "computerName";

/** The connect screen's line after the site removed this computer (socket closed with 4003). */
export const REVOKED_TEXT = "This computer was removed from the site. Pair again.";

/** The connect screen's line after a sign-in with the admin password ended (30 minutes without
 *  a change, a new password, the server restarted). */
export const LOGIN_ENDED_TEXT = "Your admin sign-in ended. Type the admin password again.";

export interface PairingNeeded {
  /** Where the pairing's requests go (the Launcher's proxy for its site's server). */
  baseUrl: string;
  /** The server's own address (remembered; `baseUrl` when not through the link). */
  address?: string;
  server: ServerInfo;
  /** Waiting for a site admin's approval (no code, or a relayed pairing). */
  waiting?: boolean;
  /** Typed at a server of the site that isn't its server, the code was wrong or expired: the
   *  pairing waits for approval, and the code may be typed again. */
  codeWrong?: boolean;
  /** Pairing only for the site key (an Oriel on a show box itself, for the Codex box's
   *  uploads and collections): afterwards (or on Back) Oriel connects to this address again. */
  returnTo?: string;
  /** Asked for the admin password again (a sign-in with it ended), not to pair. */
  signIn?: boolean;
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
   * saved for the server: Vesper Site Manager opened there is the site's admin as the server
   * machine, whatever PC role a key saved in that browser has. Oriel keeps using its key (its
   * PC's identity: its name and role in the site, its presence) and leaves this off.
   */
  preferLocal?: boolean;
  /**
   * The app signs in to a site with its admin password on a computer that isn't paired (Vesper
   * Site Manager's desktop app): the answer to the server's offer. Tests pass their own.
   */
  adminLogin?: typeof adminLoginAnswer;
}

/** The connect screen waiting for the Launcher's link to the site's server. */
export interface LinkWait {
  /** The site's name. */
  site: string;
  /** The server's address being connected to (tried again by itself). */
  address: string;
  /** The PC was paired before the site's link existed: it has to pair again (no retry
   *  helps until it has). */
  pairAgain: boolean;
  /** The words to show. */
  text: string;
  /** Why, as the Launcher says (or null). */
  error: string | null;
}

/** How often a connect waiting for the Launcher's link tries again, and how often an open
 *  connection through it looks whether the link is up. */
export const LINK_RETRY_MS = 2000;

/** The same server address (scheme, host and port; `http://h` is `http://h:5555`). */
export function sameAddress(a: string, b: string): boolean {
  try {
    return normaliseBaseUrl(a, DEFAULT_PORT) === normaliseBaseUrl(b, DEFAULT_PORT);
  } catch {
    return false;
  }
}

export class ServerLink {
  /** The server connected to (refreshed by the owner's reloads). */
  server = $state.raw<ServerInfo | null>(null);
  /** Where requests and sockets go: the server's address, or the Launcher's proxy. */
  baseUrl = $state("");
  /** The server's own address (shown and remembered; `baseUrl` unless through the link). */
  address = $state("");
  /** Connected through this PC's Launcher's link (its local proxy). */
  viaLink = $state(false);
  /** Waiting for the Launcher's link before connecting (the connect screen's state). */
  linkWait = $state.raw<LinkWait | null>(null);
  /** Connected through the link while it is down: the app says it waits for the Launcher's
   *  connection (its words), else null. */
  linkDown = $state<string | null>(null);

  // Connect screen
  connecting = $state(false);
  connectError = $state<string | null>(null);
  pairing = $state.raw<PairingNeeded | null>(null);
  /** The site removed this computer (its key was revoked): the connect screen says so. */
  revoked = $state(false);
  /** The open connection is a sign-in with the admin password: this computer isn't paired, and
   *  nothing of it is kept. */
  signedIn = $state(false);
  /** The site this PC's Launcher handed Oriel its key for (the connect screen lists it as
   *  Linked), or null. */
  launcherSite = $state.raw<AppKeyHandoff | null>(null);

  /** The pairing waiting for approval, if any (cancelled when the user goes back). */
  private pairingWait: WaitControl | null = null;
  /** Its id at the server, to take it back when the user goes back or types the code again. */
  private pendingPairing: { rest: RestClient; id: string } | null = null;
  /** The connect tried again while waiting for the link. */
  private waitTimer: ReturnType<typeof setTimeout> | null = null;
  /** Looks at the link while connected through it. */
  private watchTimer: ReturnType<typeof setInterval> | null = null;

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
    this.clearWait();
    let direct: string;
    try {
      direct = normaliseBaseUrl(address, DEFAULT_PORT);
    } catch (e) {
      this.connectError = errorText(e);
      return;
    }
    let baseUrl = direct;
    this.connecting = true;
    try {
      // The Launcher's site server: through its link (no request to its address at all).
      const launcherServer = this.launcherHandoff();
      if (launcherServer && sameAddress(direct, launcherServer.baseUrl)) {
        const via = await this.throughLink(direct, quiet, site);
        if (!via) return;
        baseUrl = via;
      }
      const anon = new RestClient({ baseUrl, token: () => null, timeoutMs: 4000 });
      let first = await anon.serverInfo();
      // Found at another address of the Launcher's site server (the network search's): through
      // the link from here on.
      if (baseUrl === direct && launcherServer && first.id === launcherServer.serverId) {
        const via = await this.throughLink(direct, quiet, site);
        if (!via) return;
        baseUrl = via;
        first = await new RestClient({ baseUrl, token: () => null, timeoutMs: 4000 }).serverInfo();
      }
      if (first.protocolVersion !== PROTOCOL_VERSION) {
        throw new Error(
          `This server speaks protocol version ${first.protocolVersion}; this app needs version ${PROTOCOL_VERSION}. Update the app or the server.`,
        );
      }
      // The server machine itself, when the owner prefers it: no key.
      if (this.opts.preferLocal && first.auth === "local") {
        this.begin(baseUrl, first, null, direct);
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
      // (`unchecked`: the site's Site Manager isn't running yet, so the key can't be checked:
      // it is kept and used, and the connection retries until the server takes it.)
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
          this.begin(baseUrl, again, again.auth === "local" ? null : fresh, direct);
          return;
        }
        if (fresh && again) this.creds.forgetKey(again.id, fresh);
        this.pairing = { baseUrl, address: direct, server: shown };
        return;
      }
      // A key saved at another server of the site (or the Codex box's) works here: save it for
      // this server too, so siteKey() finds it for uploads, and Forget forgets it.
      if (saved && shown.auth === "paired" && this.creds.token(shown.id) !== saved) this.creds.setToken(shown.id, saved, shown.siteId);
      this.begin(baseUrl, shown, shown.auth === "local" ? null : saved, direct);
    } catch (e) {
      const host = direct.replace(/^https?:\/\//, "");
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

  /** The Launcher's handoff naming its site's server, if any. */
  private launcherHandoff(): AppKeyHandoff | null {
    return this.launcherSite ?? this.launcher.last;
  }

  /**
   * The Launcher's proxy to its site's server, when its link is up. Otherwise the connect
   * screen waits (`linkWait`) and this connect is tried again by itself every
   * `LINK_RETRY_MS`; null then.
   */
  private async throughLink(address: string, quiet: boolean, site?: { serverId: string; token: string | null }): Promise<string | null> {
    const l = await this.launcher.link();
    if (l?.proxy && l.connected) return l.proxy;
    const name = l?.site || this.launcherHandoff()?.siteName || "the site";
    const pairAgain = !!l?.pairAgain;
    this.linkWait = {
      site: name,
      address,
      pairAgain,
      text: pairAgain ? pairAgainText(name) : linkWaitText(name),
      error: l ? (l.error ?? null) : "The Vesper Launcher on this PC doesn't answer.",
    };
    this.waitTimer = setTimeout(() => {
      this.waitTimer = null;
      if (this.linkWait?.address === address) void this.connect(address, quiet, site);
    }, LINK_RETRY_MS);
    return null;
  }

  /** Stops waiting for the Launcher's link (the connect screen's Back). */
  cancelLinkWait() {
    this.clearWait();
  }

  private clearWait() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    this.waitTimer = null;
    this.linkWait = null;
  }

  /** While connected through the link: looks whether it is up (`linkDown`). */
  private watchLink() {
    this.stopWatch();
    if (!this.viaLink) return;
    this.watchTimer = setInterval(() => {
      void this.launcher.link().then((l) => {
        if (!this.viaLink) return;
        // The Launcher's proxy moved (restarted on another port, its usual one taken): connect
        // again through the new one. Whatever answers at the old port isn't the Launcher's
        // proxy any more, and gets no requests (nor keys) from here.
        if (l?.proxy && l.connected && !sameAddress(l.proxy, this.baseUrl)) {
          const address = this.address;
          this.stopWatch();
          this.hooks.close();
          void this.connect(address, true);
          return;
        }
        const name = l?.site || this.launcherHandoff()?.siteName || "the site";
        this.linkDown = l?.connected ? null : l?.pairAgain ? pairAgainText(name) : linkWaitText(name);
      });
    }, LINK_RETRY_MS);
  }

  private stopWatch() {
    if (this.watchTimer) clearInterval(this.watchTimer);
    this.watchTimer = null;
    this.linkDown = null;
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
      this.begin(p.baseUrl, info, res.token, p.address ?? p.baseUrl);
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

  /** Whether the server asked to pair with can be signed in to with the admin password: the app
   *  does that, and the server is reached itself (not through the Launcher's link). */
  get canSignIn(): boolean {
    const p = this.pairing;
    return !!this.opts.adminLogin && !!p && !p.returnTo && (!p.address || sameAddress(p.address, p.baseUrl));
  }

  /** Signs in to the server with the site's admin password, without pairing: the password isn't
   *  sent, and the session is kept in this window's memory only. */
  async signIn(password: string): Promise<void> {
    const p = this.pairing;
    const answer = this.opts.adminLogin;
    if (!p || !answer || !password || this.connecting) return;
    this.connectError = null;
    this.connecting = true;
    try {
      const rest = new RestClient({ baseUrl: p.baseUrl, token: () => null });
      const offer = await rest.request<AdminLoginOffer>("POST", "/site/admin-login");
      const a = await answer(password, p.server.id, offer);
      const done = await rest.request<AdminLoginDone>("POST", `/site/admin-login/${encodeURIComponent(offer.loginId)}`, {
        message: a.message,
        proof: a.proof,
        clientName: this.computerName(),
      });
      if (done.proof !== a.serverProof) throw new Error("That server doesn't know the site's admin password: it isn't the server it says it is.");
      const info = await new RestClient({ baseUrl: p.baseUrl, token: () => a.token }).serverInfo();
      if (this.pairing !== p) return;
      this.pairing = null;
      this.begin(p.baseUrl, info, a.token, p.address ?? p.baseUrl, true);
    } catch (e) {
      if (this.pairing === p) this.connectError = errorText(e).replace(/^./, (c) => c.toUpperCase());
    } finally {
      this.connecting = false;
    }
  }

  /** The sign-in with the admin password is over: asks for the password again (`ended`: it
   *  ended by itself, so it says why). */
  signedOut(ended: boolean): void {
    const { server, baseUrl, address } = this;
    this.stopWatch();
    this.signedIn = false;
    this.pairing = server ? { baseUrl, address: address || baseUrl, server: { ...server, auth: "unpaired" }, signIn: true } : null;
    this.hooks.close();
    this.connectError = ended ? LOGIN_ENDED_TEXT : null;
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
    this.stopWatch();
    this.hooks.close();
  }

  /** The server is reached with a working key: remember it and open the connection. */
  private begin(baseUrl: string, info: ServerInfo, token: string | null, address: string = baseUrl, signedIn = false) {
    this.revoked = false;
    this.signedIn = signedIn;
    this.clearWait();
    this.baseUrl = baseUrl;
    this.address = address;
    this.viaLink = baseUrl !== address;
    this.server = info;
    // The server's own address is remembered, never the proxy's.
    this.creds.setLastServer({ id: info.id, name: info.name, baseUrl: address });
    this.watchLink();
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
  private async reissued(server: ServerInfo, address: string): Promise<boolean> {
    const key = this.creds.token(server.id);
    const siteId = server.siteId;
    if (!key || !siteId || this.creds.keySource(siteId) !== "launcher" || this.creds.siteToken(siteId) !== key) return false;
    this.creds.forgetKey(server.id, key);
    const fresh = await this.launcherKey(siteId, key);
    if (!fresh) return false;
    await this.connect(address, true);
    return !this.pairing;
  }

  /** The key was revoked (the socket closed with 4003): a Launcher's key is re-issued once;
   *  else it is forgotten and the connect screen asks to pair again. */
  async keyRevoked(): Promise<void> {
    if (this.signedIn) return this.signedOut(true);
    const server = this.server;
    const baseUrl = this.baseUrl;
    const address = this.address || baseUrl;
    this.stopWatch();
    this.hooks.close();
    if (server && (await this.reissued(server, address))) return;
    if (server) this.creds.setToken(server.id, null);
    if (server) this.pairing = { baseUrl, address, server: { ...server, auth: "unpaired" } };
    this.revoked = true;
  }

  /** The server says this computer isn't paired any more (`info.auth: unpaired`): a
   *  Launcher's key is re-issued once; else back to the connect screen to pair again. */
  async unpaired(info: ServerInfo): Promise<void> {
    if (this.signedIn) return this.signedOut(true);
    const baseUrl = this.baseUrl;
    const address = this.address || baseUrl;
    const server = this.server;
    this.stopWatch();
    this.hooks.close();
    if (server && (await this.reissued(server, address))) return;
    this.pairing = { baseUrl, address, server: info };
    this.connectError = "This computer is no longer paired with the server. Enter the code shown on the server.";
  }
}
