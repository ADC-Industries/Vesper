// Cantor's session (Svelte 5 runes): the link to a server (finding it, keys, pairing: the shared
// `ServerLink`, with this PC's Cantor key from its Launcher first: `LauncherKeys`), the
// connection once reached, who this window acts as (`GET /site/session`, a sign-in), Cantor's
// status and the desk's state (`GET /api/v1/cantor`; `cantorChanged` keeps the status current
// and, when the desk's state version moves, the state is read again) and the page shown.

import type { CantorCommand, CantorState, CantorStatus, PatchCantor, ServerInfo, SiteSession, SiteSignIn } from "$protocol";
import { ApiRequestError, Connection, LauncherKeys, ServerLink, changeService, errorText, serviceAnswer, windowSessions, type ServiceQuestion, type SocketPhase } from "@vesper/client";
import { APP_NAME, CLIENT_NAME } from "./config";
import { creds } from "./creds";
import { putBlock, readCantor } from "./cantorApi";
import { deskInfo, effectiveRole, newerState, pageFromHash, type DeskInfo, type PageId, type StateMark } from "./logic";
import { readDesk, type DeskView } from "./console/desk";

export type View = "connect" | "main";

class Session {
  view = $state<View>("connect");
  conn = $state.raw<Connection | null>(null);
  /** How the connection stands (the badge, the Reconnecting banner). */
  phase = $state<SocketPhase>("idle");
  /** Who this window acts as at the server; null until read (or when it can't be). */
  you = $state.raw<SiteSession | null>(null);
  /** Cantor's status; null until read. */
  cantor = $state.raw<CantorStatus | null>(null);
  /** The desk's state (the engine's own JSON); null while it doesn't run or until read. */
  desk = $state.raw<unknown>(null);
  /** The desk as the Console draws it (null while it doesn't run). Custom layers: Vesper's
   *  (`CantorStatus.layers`, Config's) when it keeps them, else the desk's own. */
  deskView = $derived<DeskView | null>(
    this.cantor?.running ? readDesk(this.desk, this.cantor.layers?.length ? this.cantor.layers : undefined) : null,
  );
  /** Each desk bus's sources in the output patch (`CantorState.busSources`; Routing). */
  busSources = $state.raw<Record<string, string[]>>({});
  /** What the shell reads from the desk's state. */
  get deskInfo(): DeskInfo | null {
    return this.cantor?.running ? deskInfo(this.desk) : null;
  }
  /** When `desk` was last taken (ms, `Date.now()`): running clocks (the recording's time, the
   *  soundcheck's place) count on from it. */
  deskReadAt = $state(0);
  /** Where `desk` was read from (null: none yet): an older read never replaces it. */
  private deskMark: StateMark | null = null;
  /** An action's failure, shown where it was asked (Turn on, Sign in). */
  actionError = $state<string | null>(null);
  busy = $state(false);
  page = $state<PageId>(typeof location !== "undefined" ? pageFromHash(location.hash) : "console");

  readonly link = new ServerLink(
    {
      open: (baseUrl, info, token) => this.begin(baseUrl, info, token),
      close: () => this.disconnect(),
    },
    creds,
    new LauncherKeys("cantor"),
  );

  private unsubs: (() => void)[] = [];

  get server(): ServerInfo | null {
    return this.link.server;
  }

  /** The role this window acts with. */
  get role() {
    return effectiveRole(this.you, this.server?.auth);
  }

  /** Goes to a page (kept in the URL hash, so a reload stays there). */
  go(page: PageId) {
    this.page = page;
    if (typeof location !== "undefined" && location.hash !== `#${page}`) history.replaceState(null, "", `#${page}`);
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
    this.cantor = null;
    this.desk = null;
    this.deskMark = null;
    this.actionError = null;
    windowSessions.clear();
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
      conn.onCantorChanged((c) => {
        if (this.conn !== conn) return;
        const moved = c.version !== this.cantor?.version || c.running !== this.cantor?.running;
        // The desk restarted (stopped, or its version counting from its start again): the
        // next read is taken whatever its version.
        if (this.deskMark && !newerState(this.deskMark, c)) this.deskMark = null;
        this.cantor = c;
        if (moved) void this.readCantor(conn);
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

  /** Reads who this window is and Cantor's status. */
  async refresh(conn = this.conn) {
    if (!conn) return;
    await Promise.all([this.readSession(conn), this.readCantor(conn)]);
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

  private async readCantor(conn: Connection) {
    try {
      const c = await readCantor(conn);
      if (this.conn === conn) this.take(c);
    } catch {
      /* offline, or no Cantor on this server (the capability says so) */
    }
  }

  /** Reads the desk's state again (the recording's and the soundcheck's place change without
   *  the desk's version moving: the Recordings page and the record button poll while they run). */
  async reread(): Promise<void> {
    if (this.conn) await this.readCantor(this.conn);
  }

  /** Turns Cantor on in this server (admins: its Cantor service). */
  async turnOn(): Promise<void> {
    await this.act(async (conn) => {
      await conn.rest.setServerService("cantor", { enabled: true });
      await this.readCantor(conn);
    });
  }

  /** Turns Cantor off in this server (admins), after `ask`'s questions as in Vesper Site
   *  Manager: the desk stops, its settings are kept. Throws the server's refusal. */
  async turnOff(ask: (q: ServiceQuestion) => Promise<boolean>): Promise<void> {
    const conn = this.conn;
    if (!conn) throw new Error("Not connected");
    const now = await conn.rest.serverServices();
    const cantor = now.services.find((s) => s.id === "cantor");
    if (!cantor) throw new Error("This server doesn't say how Cantor is");
    const send = (confirm: boolean) => serviceAnswer(conn.rest.setServerService("cantor", { enabled: false, confirm }));
    if (await changeService(cantor, "off", now.server, { ask, send })) await this.readCantor(conn);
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
      await this.readCantor(conn);
    });
  }

  /**
   * Runs desk commands (`PATCH /api/v1/cantor`) and takes the state it answers, unless a newer
   * one was read meanwhile. Throws the server's refusal (the caller shows it).
   */
  async command(commands: CantorCommand[]): Promise<void> {
    const conn = this.conn;
    if (!conn) throw new Error("Not connected");
    const c = await conn.rest.request<CantorState>("PATCH", "/cantor", { commands } satisfies PatchCantor);
    if (this.conn === conn) this.take(c);
  }

  /** The desk's block size (admins, Config ▸ Engine): saved, a running desk restarted with it.
   *  Throws the server's refusal. */
  async setBlock(block: number): Promise<void> {
    const conn = this.conn;
    if (!conn) throw new Error("Not connected");
    const c = await putBlock(conn, block);
    if (this.conn === conn) this.take(c);
  }

  /** Takes a state read (`GET`, `PUT` or `PATCH`'s answer) unless a newer one is shown. */
  private take(c: CantorState) {
    if (!newerState(this.deskMark, c.status)) return;
    this.deskMark = { version: c.status.version, running: c.status.running, configVersion: c.status.configVersion };
    // The status: the newest seen (an event may have brought a newer one than this read).
    if (newerState(this.cantor, c.status)) this.cantor = c.status;
    this.desk = c.desk ?? null;
    this.deskReadAt = Date.now();
    if (c.busSources) this.busSources = c.busSources;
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
