// Transept's session (Svelte 5 runes): the link to a server (finding it, keys, pairing: the shared
// `ServerLink`, with this PC's Transept key from its Launcher first: `LauncherKeys`), the connection once reached, who this window acts as (`GET /site/session`, a
// sign-in), Transept's status (`GET /api/v1/transept`, kept current by `transeptChanged`) and the
// page shown. The pages read their own state on top of this.

import type { ServerInfo, SiteSession, SiteSignIn, TranseptStatus } from "$protocol";
import { ApiRequestError, Connection, LauncherKeys, ServerLink, errorText, windowSessions, type SocketPhase } from "@vesper/client";
import { APP_NAME, CLIENT_NAME } from "./config";
import { creds } from "./creds";
import { unsaved } from "./unsaved.svelte";
import { effectiveRole, pageFromHash, type ConfigSection, type PageId } from "./logic";

export type View = "connect" | "main";

class Session {
  view = $state<View>("connect");
  conn = $state.raw<Connection | null>(null);
  /** How the connection stands (the badge, the Reconnecting banner). */
  phase = $state<SocketPhase>("idle");
  /** Who this window acts as at the server; null until read (or when it can't be). */
  you = $state.raw<SiteSession | null>(null);
  /** Transept's status; null until read. */
  transept = $state.raw<TranseptStatus | null>(null);
  /** An action's failure, shown where it was asked (Turn on, Sign in). */
  actionError = $state<string | null>(null);
  busy = $state(false);
  page = $state<PageId>(typeof location !== "undefined" ? pageFromHash(location.hash) : "switcher");
  /** The Config page's section. */
  configSection = $state<ConfigSection>("cameras");
  /** The Library's tab and scene picked (kept while on other pages). */
  libraryTab = $state<"rundowns" | "inputs" | "scenes">("scenes");
  libraryScene = $state<string | null>(null);
  /** The camera Config ▸ Cameras shows (null: the first). */
  configCamera = $state<string | null>(null);

  readonly link = new ServerLink(
    {
      open: (baseUrl, info, token) => this.begin(baseUrl, info, token),
      close: () => this.disconnect(),
    },
    creds,
    new LauncherKeys("transept"),
  );

  private unsubs: (() => void)[] = [];

  get server(): ServerInfo | null {
    return this.link.server;
  }

  /** The role this window acts with. */
  get role() {
    return effectiveRole(this.you, this.server?.auth);
  }

  /** Goes to a page (kept in the URL hash, so a reload stays there); unsaved changes are asked about first. */
  go(page: PageId) {
    if (page === this.page) return this.show(page);
    unsaved.leave(() => this.show(page));
  }

  private show(page: PageId) {
    this.page = page;
    if (typeof location !== "undefined" && location.hash !== `#${page}`) history.replaceState(null, "", `#${page}`);
  }

  /** Opens Config at a section (Cameras: with that camera shown, e.g. from the Switcher's camera settings button). */
  openConfig(section: ConfigSection, camera?: string | null) {
    const open = () => {
      this.configSection = section;
      if (camera !== undefined) this.configCamera = camera;
      this.show("config");
    };
    if (this.page === "config" && this.configSection === section) open();
    else unsaved.leave(open);
  }

  /** Tries the default address once at startup (the browser build); stays on the connect screen if it fails. */
  autoConnect(): Promise<void> {
    return this.link.connect(this.link.defaultAddress(), true);
  }

  disconnect() {
    for (const u of this.unsubs.splice(0)) u();
    this.conn?.stop();
    this.conn = null;
    this.view = "connect";
    this.phase = "idle";
    this.you = null;
    this.transept = null;
    this.actionError = null;
    windowSessions.clear();
  }

  /** Forgets this server's key and goes back to the connect screen. */
  forgetServer() {
    this.link.forgetServer();
  }

  /** Opens the connection (the link reached a server with a working key). */
  private begin(baseUrl: string, info: ServerInfo, token: string | null) {
    this.disconnect();
    const conn = new Connection({ baseUrl, clientName: CLIENT_NAME, appName: APP_NAME, token, session: () => windowSessions.get(info.id) });
    this.conn = conn;
    this.unsubs.push(
      conn.status.subscribe((s) => {
        this.phase = s.phase;
        // The site removed this computer (its key revoked; the socket closed with 4003).
        if (s.phase === "revoked") queueMicrotask(() => this.conn === conn && void this.link.keyRevoked());
        // A key revoked while offline: the socket can never come back.
        if (s.phase === "reconnecting" && s.attempt > 0 && s.attempt % 4 === 0) void this.checkAuth(conn);
      }),
      // Every (re)connect, and events the server dropped for this client: read again.
      conn.onSynced(() => void this.refresh(conn)),
      conn.onTranseptChanged((t) => {
        if (this.conn === conn) this.transept = t;
      }),
      conn.onSiteChanged((m) => {
        if (m.parts.includes("session") || m.parts.includes("status")) void this.readSession(conn);
      }),
    );
    this.view = "main";
    conn.start();
    void this.refresh(conn);
  }

  private async checkAuth(conn: Connection) {
    try {
      const info = await conn.rest.serverInfo();
      if (info.auth === "unpaired" && this.conn === conn) await this.link.unpaired(info);
    } catch {
      /* still offline */
    }
  }

  /** Reads who this window is and Transept's status. */
  async refresh(conn = this.conn) {
    if (!conn) return;
    await Promise.all([this.readSession(conn), this.readTransept(conn)]);
  }

  private async readSession(conn: Connection) {
    const id = this.server?.id;
    try {
      const you = await conn.rest.get<SiteSession>("/site/session");
      if (this.conn !== conn) return;
      if (id) windowSessions.update(id, you);
      this.you = you;
    } catch {
      /* an older server, or offline: the role falls back (effectiveRole) */
    }
  }

  private async readTransept(conn: Connection) {
    try {
      const t = await conn.rest.get<TranseptStatus>("/transept");
      if (this.conn === conn) this.transept = t;
    } catch {
      /* offline, or no Transept on this server (the capability says so) */
    }
  }

  /** Turns Transept on in this server (admins: `PUT /api/v1/transept`). */
  async turnOn(): Promise<void> {
    await this.act(async (conn) => {
      const t = await conn.rest.request<TranseptStatus>("PUT", "/transept", { enabled: true });
      if (this.conn === conn) this.transept = t;
    });
  }

  /** Signs this window in as a site user (access `users`). */
  async signIn(body: SiteSignIn): Promise<void> {
    await this.act(async (conn) => {
      const id = this.server?.id;
      try {
        const you = await conn.rest.request<SiteSession>("POST", "/site/session", body);
        if (id) windowSessions.started(id, you);
        if (this.conn === conn) this.you = you;
      } catch (e) {
        if (e instanceof ApiRequestError && e.status === 401) throw new Error("Wrong user name or password");
        throw e;
      }
      await this.readTransept(conn);
    });
  }

  private async act(fn: (conn: Connection) => Promise<void>) {
    const conn = this.conn;
    if (!conn || this.busy) return;
    this.busy = true;
    this.actionError = null;
    try {
      await fn(conn);
    } catch (e) {
      if (this.conn === conn) this.actionError = errorText(e);
    } finally {
      this.busy = false;
    }
  }
}

export const session = new Session();
