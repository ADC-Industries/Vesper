// Vesper Site Manager's state (Svelte 5 runes): its own connection to a Vesper server, with none
// of the show state. The desktop app connects from its connect screen (this PC's key from its
// Vesper Launcher first); the same app in a browser (`http://<server>:5555/admin/`) connects to
// the server it came from. On the server machine itself it is the site's admin without pairing
// (a trusted local request: `ServerInfo.auth: "local"`); elsewhere it pairs like any client (a
// code, or waiting for an admin's approval) and then acts with its PC's role, unlocking admin or
// signing in per window. The desktop app also signs in to a site with its admin password
// without pairing (`link.signIn`): an admin until it locks.
//
// It is the pages' host (`SiteHost`, `@vesper/client/site`). Live updates come over the server's
// events-only WebSocket (`?stream=events`, no show state: events.ts): while it is open the
// site's pages are read again when their events say so; the status pages (and every page while
// it is closed) are read again every few seconds.

import type { ServiceFacts } from "../lib/pages/overview/services";
import type { CodexStatus, LogTail, MachineDetails, OutputReport, ServerDetails, ServerInfo } from "$protocol";
import { PROTOCOL_VERSION } from "$protocol";
import { LauncherKeys, ServerLink, adminLoginAnswer, isTauri, windowSessions, RestClient, errorText, type SocketLike } from "@vesper/client";
import { MachineState, serverMachineSource, setupView, type NoticeLevel, type SiteHost } from "@vesper/client/site";
import { creds } from "../lib/creds";
import { DisplaysState } from "../lib/displays/displays.svelte";
import { CollectionsState } from "../lib/pages/collections/collections.svelte";
import { saveBlob } from "../lib/format";
import { parseLink } from "../lib/link";
import { PasswordReset } from "../lib/site/passwordReset.svelte";
import { SitePageState } from "../lib/site/sitePage.svelte";
import { UpdatesState } from "../lib/site/updatesPage.svelte";
import { hashOf, pageFromHash, polled, startPage, type NavFacts, type PageId } from "./nav";
import { SiteEvents } from "./events";
import { LOG_DOWNLOAD, LOG_SHOWN, logFileName, statusApi, type LogChoice } from "./status";

/** `connect`: the desktop app's connect screen (it pairs there too); the others: the browser's. */
export type AppPhase = "connect" | "connecting" | "pair" | "ready" | "unreachable";

export interface AppNotice {
  id: number;
  level: NoticeLevel;
  text: string;
  key?: string;
}

/** A question in the app's own dialog. */
export type AppPrompt =
  | { kind: "confirm"; title: string; message: string; confirm: string; danger: boolean; resolve: (v: boolean) => void }
  | { kind: "text"; title: string; value: string; confirm: string; label: string; resolve: (v: string | null) => void };

/** How often the page shown is read again (ms). */
export const POLL_MS = 5000;

export class AppState implements SiteHost {
  phase = $state<AppPhase>("connecting");
  server = $state.raw<ServerInfo | null>(null);
  /** This window runs on the server machine (trusted local: the site's admin, no pairing). */
  local = $state(false);
  page = $state<PageId>("overview");
  codexStatus = $state.raw<CodexStatus | null>(null);
  details = $state.raw<ServerDetails | null>(null);
  /** What the server runs, for Overview; null: not read yet. */
  services = $state.raw<ServiceFacts | null>(null);
  /** The outputs and their live status (`GET /outputs/status`); null until read. */
  outputs = $state.raw<OutputReport[] | null>(null);
  outputsProblem = $state<string | null>(null);
  /** The machine's GPU, network and volumes (`GET /server/machine`, admins). */
  machineDetails = $state.raw<MachineDetails | null>(null);
  machineProblem = $state<string | null>(null);
  /** The log the Logs page shows, and its text (this server's or the Launcher's). */
  logChoice = $state.raw<LogChoice>({ kind: "server" });
  log = $state.raw<LogTail | null>(null);
  logProblem = $state<string | null>(null);
  /** The events-only WebSocket is open. */
  eventsLive = $state(false);
  notices = $state<AppNotice[]>([]);
  prompt = $state.raw<AppPrompt | null>(null);
  readonly link: ServerLink;
  readonly site: SitePageState;
  readonly updates: UpdatesState;
  /** The display machines' upkeep (Devices): address, program, diagnostics. */
  readonly displays: DisplaysState;
  /** The Codex's collections (made, renamed, deleted, restored). */
  readonly collections: CollectionsState;
  /** A forgotten admin password's reset (on the server's own PC). */
  readonly reset: PasswordReset;
  /** The server machine (System ▸ Server Status), through the server's pass-through. */
  readonly machine: MachineState;
  /** Live updates (the events-only WebSocket). */
  readonly events: SiteEvents;
  private eventsOpened = false;

  private client = $state.raw<RestClient | null>(null);
  private token: string | null = null;
  private timer: ReturnType<typeof setInterval> | null = null;
  private noticeSeq = 0;
  private asked: PageId | null = null;

  constructor(
    /** The browser build: the server's origin (the page's own); null: the desktop app. */
    readonly origin: string | null,
    private readonly pollMs = POLL_MS,
    /** Opens a WebSocket (tests pass a fake). */
    openSocket: (url: string) => SocketLike = (u) => new WebSocket(u) as unknown as SocketLike,
  ) {
    // (On the server machine itself, the trusted local connection, not a key saved there.)
    this.link = new ServerLink({ open: (b, i, t) => this.opened(b, i, t), close: () => this.closed() }, creds, new LauncherKeys("site-manager"), {
      preferLocal: true,
      ...(origin === null && isTauri() ? { adminLogin: adminLoginAnswer } : {}),
    });
    this.site = new SitePageState(this);
    this.updates = new UpdatesState(this, this.site);
    this.displays = new DisplaysState(this, this.site);
    this.collections = new CollectionsState(this.site);
    const site = this.site;
    this.reset = new PasswordReset(this, (password) => site.setAdminPassword(null, password));
    this.machine = new MachineState(
      serverMachineSource({ rest: () => this.rest(), has: (c) => this.has(c), local: () => this.local, admin: () => site.status?.you.role === "admin" }),
      {
        confirm: (t, m, c, d) => this.confirm(t, m, c, d),
        notice: (l, t, k) => this.notice(l, t, k),
        guard: async (title, fn) => (await site.admin(title, fn)) ?? null,
      },
    );
    this.events = new SiteEvents(
      {
        siteChanged: (parts) => {
          site.siteChanged(parts);
          if (parts.includes("mosaic")) void this.displays.load();
        },
        siteEvent: (e) => site.siteEvent(e),
        codexChanged: (parts) => {
          site.codexChanged(parts);
          if (parts.includes("status") || parts.includes("collections")) void this.loadCodex();
          if (parts.includes("collections") || parts.includes("collectionTrash")) void this.collections.load();
        },
        revoked: () => void this.revoked(),
        live: (on) => {
          // Back after a drop: what happened meanwhile wasn't sent.
          if (on && this.eventsOpened) void site.reconnected();
          this.eventsOpened ||= on;
          this.eventsLive = on;
        },
      },
      openSocket,
    );
  }

  /** Starts: the page `hash` names, then (a browser) the server the page came from, or (the
   *  desktop app) the connect screen, listing this PC's site from its Launcher's key. */
  async boot(hash = ""): Promise<void> {
    this.asked = pageFromHash(hash);
    this.page = this.asked ?? "overview";
    if (this.origin === null) {
      this.phase = "connect";
      await this.link.fromLauncher();
      return;
    }
    this.phase = "connecting";
    await this.link.connect(this.origin, false);
    if (!this.client) this.phase = this.link.pairing ? "pair" : "unreachable";
  }

  /** Pairs with a code, or (`null`) asks an admin's approval. */
  async pair(code: string | null): Promise<void> {
    await this.link.pair(code);
    if (!this.client) this.phase = this.link.pairing ? "pair" : "unreachable";
  }

  /** Follows a `vesper-site-manager:` link: its page, connecting first if need be (to the server
   *  it names). False: not a link of this app. */
  async followLink(url: string): Promise<boolean> {
    const l = parseLink(url);
    if (!l) return false;
    if (this.client) {
      if (l.page) this.go(l.page);
      return true;
    }
    this.asked = l.page;
    if (l.server && !this.link.connecting && !this.link.pairing) await this.link.connect(l.server, true);
    return true;
  }

  /** What the navigation shows at this server. */
  facts(): NavFacts {
    return { setup: setupView(this.site.status?.setup), has: (c) => this.has(c), siteServer: !!this.site.status?.running };
  }

  private opened(baseUrl: string, info: ServerInfo, token: string | null) {
    this.server = info;
    this.local = info.auth === "local";
    this.token = token;
    this.client = new RestClient({ baseUrl, token: () => this.token, session: () => windowSessions.get(info.id) });
    this.phase = "ready";
    this.site.reset();
    this.site.open();
    void this.afterOpen();
    if (this.timer) clearInterval(this.timer);
    this.timer = setInterval(() => void this.refresh(true), this.pollMs);
    this.eventsOpened = false;
    this.events.start(this.client.wsUrl(PROTOCOL_VERSION));
  }

  private async afterOpen() {
    await Promise.all([this.loadCodex(), this.site.loadStatus()]);
    // (What waits in Updates, for its badge.)
    if (this.has("updates")) void this.updates.load();
    // The page asked for, else Setup while the site isn't set up, else Overview.
    const go = startPage(this.asked, this.facts());
    this.asked = null;
    this.go(go, true);
  }

  private closed() {
    this.events.stop();
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.client = null;
    this.token = null;
    this.site.close();
    this.codexStatus = null;
    this.details = null;
    this.services = null;
    this.outputs = null;
    this.machineDetails = null;
    this.log = null;
    this.displays.reset();
    this.collections.reset();
    windowSessions.clear();
    this.answer(null);
    this.phase = this.origin === null ? "connect" : this.link.pairing ? "pair" : "connecting";
  }

  /** Stops polling (the page is going away). */
  stop() {
    this.events.stop();
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  /** Opens a page (kept in the URL hash, so a reload stays there). */
  go(page: PageId, replace = false) {
    this.page = page;
    if (typeof history !== "undefined" && typeof location !== "undefined" && location.hash !== hashOf(page)) {
      if (replace) history.replaceState(null, "", hashOf(page));
      else history.pushState(null, "", hashOf(page));
    }
    void this.refresh();
  }

  /** Reads what the page shown needs again (and the status, for the session and the setup).
   *  `timer`: the poll's turn, skipped for the pages the open events socket keeps current. */
  async refresh(timer = false): Promise<void> {
    if (this.phase !== "ready") return;
    if (timer && !polled(this.page, this.eventsLive)) return;
    const s = this.site;
    const jobs: Promise<unknown>[] = [s.loadStatus()];
    switch (this.page) {
      case "overview":
        jobs.push(s.loadDevices(), s.loadPcs(), s.loadJoin(), s.loadEvents(), s.loadBackups(), s.loadCloudBackup(), this.loadDetails(), this.loadServices());
        if (this.has("updates")) jobs.push(this.updates.load());
        break;
      case "setup":
      case "security":
        jobs.push(s.loadSettings(), s.loadSecurity(), s.loadPcs());
        break;
      case "devices":
        // (The updates are read by the page, every few seconds while it is shown.)
        jobs.push(s.loadDevices(), s.loadPcs(), s.loadJoin(), s.loadPairingCodes(), s.loadJoinCode(), s.loadEvents(), this.loadDetails(), this.displays.load());
        break;
      case "users":
        jobs.push(s.loadSecurity());
        break;
      case "codex":
        jobs.push(this.loadCodex(), s.loadExport(), s.loadStorage(), this.collections.load());
        break;
      case "collections":
        jobs.push(this.loadCodex(), s.loadStorage(), this.collections.load());
        break;
      case "backups":
        jobs.push(s.loadBackups());
        break;
      case "cloud":
        jobs.push(s.loadCloudBackup(), s.loadLocations(), s.loadCloudLibrary());
        break;
      case "remote":
        jobs.push(s.loadRemoteAccess());
        break;
      case "machine":
        jobs.push(this.loadDetails(), s.loadStorage(), this.loadMachineDetails(), this.machine.load());
        break;
      case "outputs":
        jobs.push(this.loadOutputs());
        break;
      case "logs":
        jobs.push(s.loadDevices(), this.loadLog());
        break;
    }
    await Promise.all(jobs);
  }

  async loadCodex() {
    const r = this.client;
    if (!r || !this.has("codex")) return;
    try {
      const c = await r.codex();
      if (this.client === r) this.codexStatus = c;
    } catch {
      /* unknown */
    }
  }

  async loadDetails() {
    const r = this.client;
    if (!r) return;
    try {
      const d = await r.serverDetails();
      if (this.client === r) this.details = d;
    } catch {
      /* an older server */
    }
  }

  async loadServices() {
    const r = this.client;
    if (!r) return;
    try {
      // (A server without Cantor or Transept has no such route.)
      const [programs, cantor, transept] = await Promise.all([statusApi.programs(r), this.has("cantor") ? statusApi.cantor(r) : null, this.has("transept") ? statusApi.transept(r) : null]);
      if (this.client === r) this.services = { programs, cantor, transept, codex: this.has("codex") };
    } catch {
      /* the last read stays; the page says when the server doesn't answer */
    }
  }

  async loadOutputs() {
    const r = this.client;
    if (!r) return;
    try {
      const o = await statusApi.outputs(r);
      if (this.client !== r) return;
      this.outputs = o;
      this.outputsProblem = null;
    } catch (e) {
      if (this.client === r) this.outputsProblem = errorText(e);
    }
  }

  async loadMachineDetails() {
    const r = this.client;
    if (!r) return;
    try {
      const m = await statusApi.machine(r);
      if (this.client !== r) return;
      this.machineDetails = m;
      this.machineProblem = null;
    } catch (e) {
      if (this.client === r) this.machineProblem = errorText(e);
    }
  }

  /** Shows another log (this server's, the Launcher's, or a machine's IDN Node snapshots). */
  chooseLog(c: LogChoice) {
    this.logChoice = c;
    this.log = null;
    this.logProblem = null;
    void this.loadLog();
  }

  /** Reads the chosen log's end again (this server's or the Launcher's). */
  async loadLog() {
    const r = this.client;
    const c = this.logChoice;
    if (!r || c.kind === "node") return;
    try {
      const t = c.kind === "server" ? await statusApi.serverLog(r, LOG_SHOWN) : await statusApi.launcherLog(r, LOG_SHOWN);
      if (this.client !== r || this.logChoice !== c) return;
      this.log = t;
      this.logProblem = null;
    } catch (e) {
      if (this.client === r && this.logChoice === c) this.logProblem = errorText(e);
    }
  }

  /** Saves the chosen log (as much as the server keeps) as a file. */
  async downloadLog() {
    const r = this.client;
    const c = this.logChoice;
    if (!r || c.kind === "node") return;
    try {
      const t = c.kind === "server" ? await statusApi.serverLog(r, LOG_DOWNLOAD) : await statusApi.launcherLog(r, LOG_DOWNLOAD);
      saveBlob(new Blob([t.text], { type: "text/plain" }), logFileName(c.kind, new Date()));
    } catch (e) {
      this.notice("error", `Couldn't download the log: ${errorText(e)}`);
    }
  }

  /** The site removed this computer: pair again (a key the Launcher holds is asked for afresh). */
  private async revoked() {
    await this.link.keyRevoked();
    if (this.origin !== null && !this.client) this.phase = this.link.pairing ? "pair" : "unreachable";
  }

  /** Lets go of the server: back to the connect screen (the desktop app). A sign-in with the
   *  admin password ends at the server too. */
  disconnect() {
    this.endSignIn();
    this.closed();
  }

  /** Locks a sign-in with the admin password: it ends, and the password is asked for again. */
  signOut() {
    this.endSignIn();
    this.link.signedOut(false);
  }

  private endSignIn() {
    // (Best effort: it ends by itself, and its token is in this window's memory only.)
    if (this.link.signedIn) void this.client?.request<void>("DELETE", "/site/unlock").catch(() => {});
  }

  /** Forgets this computer's key for the server and goes back to pairing. */
  forget() {
    this.link.forgetServer();
    if (this.origin !== null) void this.boot(typeof location !== "undefined" ? location.hash : "");
  }

  /** The address this window reaches the server at, for people ("192.0.2.5:5555"). */
  get address(): string {
    return (this.client?.baseUrl ?? this.origin ?? "").replace(/^https?:\/\//, "");
  }

  // ------------------------------------------------------------ SiteHost

  rest(): RestClient | null {
    return this.client;
  }
  serverId(): string | null {
    return this.server?.id ?? null;
  }
  serverName(): string | null {
    return this.server?.name ?? null;
  }
  has(cap: string): boolean {
    return !!this.server?.capabilities.includes(cap);
  }
  codex(): CodexStatus | null {
    return this.codexStatus;
  }
  siteKey(serverId?: string | null): string | null {
    // A sign-in with the admin password is good at this server only: no other gets its token.
    if (this.link.signedIn && serverId && serverId !== this.server?.id) return null;
    return this.token;
  }
  clientId(): string | null {
    return null;
  }
  notice(level: NoticeLevel, text: string, key?: string): void {
    const n: AppNotice = { id: ++this.noticeSeq, level, text, ...(key ? { key } : {}) };
    const rest = key ? this.notices.filter((x) => x.key !== key) : this.notices;
    this.notices = [...rest, n].slice(-4);
    setTimeout(() => this.dismiss(n.id), level === "error" ? 12_000 : 6_000);
  }
  dismiss(id: number) {
    this.notices = this.notices.filter((n) => n.id !== id);
  }
  confirm(title: string, message: string, confirm = "Delete", danger = true): Promise<boolean> {
    this.answer(null);
    return new Promise((resolve) => (this.prompt = { kind: "confirm", title, message, confirm, danger, resolve }));
  }
  askText(title: string, value = "", confirm = "OK", label = "Name"): Promise<string | null> {
    this.answer(null);
    return new Promise((resolve) => (this.prompt = { kind: "text", title, value, confirm, label, resolve }));
  }
  /** The dialog was answered (false / null: cancelled). */
  answer(v: boolean | string | null) {
    const p = this.prompt;
    this.prompt = null;
    if (!p) return;
    if (p.kind === "confirm") p.resolve(v === true || typeof v === "string");
    else p.resolve(typeof v === "string" && v.trim() ? v.trim() : null);
  }
}
