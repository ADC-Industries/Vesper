// The web admin panel's state (Svelte 5 runes): its own connection to the server it was loaded
// from (same origin), with none of Oriel's show state. A browser on the server machine itself
// is the site's admin without pairing (a trusted local request: `ServerInfo.auth: "local"`);
// any other browser pairs like any client (a code, or waiting for an admin's approval) and then
// acts with its PC's role, unlocking admin or signing in per window (Security ▸ This window).
//
// It is the Site pages' host (site/host.ts): the Site tabs Oriel shows run here on the same
// state classes. Live updates come over the server's events-only WebSocket (`?stream=events`,
// no show state: admin/events.ts): while it is open the Site pages are read again when their
// events say so; the status pages (and every page while it is closed) are read again every few
// seconds.

import type { CodexStatus, LogTail, MachineDetails, OutputReport, ServerDetails, ServerInfo } from "$protocol";
import { PROTOCOL_VERSION } from "$protocol";
import { ServerLink, windowSessions } from "../lib/connection";
import { RestClient } from "../lib/server/rest";
import type { NoticeLevel, SiteHost } from "../lib/site/host";
import { SitePageState } from "../lib/site/sitePage.svelte";
import { UpdatesState } from "../lib/site/updatesPage.svelte";
import { setupView } from "../lib/site/setup.svelte";
import { MachineState, serverMachineSource } from "../lib/site/machine.svelte";
import { pageFromPath, pathOf, polled, startPage, type AdminPageId } from "./nav";
import { AdminEvents } from "./events";
import { LOG_DOWNLOAD, LOG_SHOWN, logFileName, statusApi, type LogChoice } from "./status";
import { errorText } from "../lib/state/errors";
import { saveBlob } from "../lib/server/exports";
import type { SocketLike } from "../lib/server/socket";

export type AdminPhase = "connecting" | "pair" | "ready" | "unreachable";

export interface AdminNotice {
  id: number;
  level: NoticeLevel;
  text: string;
  key?: string;
}

/** A question in the panel's own dialog. */
export type AdminPrompt =
  | { kind: "confirm"; title: string; message: string; confirm: string; danger: boolean; resolve: (v: boolean) => void }
  | { kind: "text"; title: string; value: string; confirm: string; label: string; resolve: (v: string | null) => void };

/** How often the page shown is read again (ms). */
export const ADMIN_POLL_MS = 5000;

export class AdminState implements SiteHost {
  phase = $state<AdminPhase>("connecting");
  server = $state.raw<ServerInfo | null>(null);
  /** This browser runs on the server machine (trusted local: admin, no pairing). */
  local = $state(false);
  page = $state<AdminPageId>("security");
  codexStatus = $state.raw<CodexStatus | null>(null);
  details = $state.raw<ServerDetails | null>(null);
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
  notices = $state<AdminNotice[]>([]);
  prompt = $state.raw<AdminPrompt | null>(null);
  /** The setup wizard was left for later in this window. */
  setupLater = $state(false);

  readonly link: ServerLink;
  readonly site: SitePageState;
  readonly updates: UpdatesState;
  /** The server machine (Maintenance ▸ Server machine), through the server's pass-through. */
  readonly machine: MachineState;
  /** Live updates (the events-only WebSocket). */
  readonly events: AdminEvents;
  private eventsOpened = false;

  private client = $state.raw<RestClient | null>(null);
  private token: string | null = null;
  private timer: ReturnType<typeof setInterval> | null = null;
  private noticeSeq = 0;
  private asked: AdminPageId | null = null;

  constructor(
    /** The server's origin: the page's own (`location.origin`). */
    readonly origin: string,
    private readonly pollMs = ADMIN_POLL_MS,
    /** Opens a WebSocket (tests pass a fake). */
    openSocket: (url: string) => SocketLike = (u) => new WebSocket(u) as unknown as SocketLike,
  ) {
    // (On the server machine itself, the trusted local connection, not a key saved there.)
    this.link = new ServerLink({ open: (b, i, t) => this.opened(b, i, t), close: () => this.closed() }, undefined, { preferLocal: true });
    this.site = new SitePageState(this);
    this.updates = new UpdatesState(this, this.site);
    const site = this.site;
    this.machine = new MachineState(
      serverMachineSource({ rest: () => this.rest(), has: (c) => this.has(c), local: () => this.local, admin: () => site.status?.you.role === "admin" }),
      {
        confirm: (t, m, c, d) => this.confirm(t, m, c, d),
        notice: (l, t, k) => this.notice(l, t, k),
        guard: async (title, fn) => (await site.admin(title, fn)) ?? null,
      },
    );
    this.events = new AdminEvents(
      {
        siteChanged: (parts) => site.siteChanged(parts),
        codexChanged: (parts) => site.codexChanged(parts),
        live: (on) => {
          // Back after a drop: what happened meanwhile wasn't sent.
          if (on && this.eventsOpened) site.reconnected();
          this.eventsOpened ||= on;
          this.eventsLive = on;
        },
      },
      openSocket,
    );
  }

  /** Connects to the server the page came from; `path` names the page asked for. */
  async boot(path: string): Promise<void> {
    this.asked = pageFromPath(path);
    this.page = this.asked ?? "security";
    this.phase = "connecting";
    await this.link.connect(this.origin, false);
    if (this.client) return;
    this.phase = this.link.pairing ? "pair" : "unreachable";
  }

  /** Pairs with a code, or (`null`) asks an admin's approval. */
  async pair(code: string | null): Promise<void> {
    await this.link.pair(code);
    if (!this.client) this.phase = this.link.pairing ? "pair" : "unreachable";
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
    // The page asked for, else Setup while the site isn't set up.
    const go = startPage(this.asked, setupView(this.site.status?.setup));
    if (go !== this.page) this.go(go, true);
  }

  private closed() {
    this.events.stop();
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.client = null;
    this.token = null;
    this.site.close();
    windowSessions.clear();
    this.phase = this.link.pairing ? "pair" : "connecting";
  }

  /** Stops polling (the page is going away). */
  stop() {
    this.events.stop();
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  /** Opens a page (and its address, `/admin/<page>`). */
  go(page: AdminPageId, replace = false) {
    this.page = page;
    if (typeof history !== "undefined" && typeof location !== "undefined" && location.pathname !== pathOf(page)) {
      if (replace) history.replaceState(null, "", pathOf(page));
      else history.pushState(null, "", pathOf(page));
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
      case "setup":
      case "security":
        jobs.push(s.loadSettings(), s.loadSecurity(), s.loadPcs());
        break;
      case "pcs":
        jobs.push(s.loadPcs(), s.loadJoin());
        break;
      case "codes":
        jobs.push(s.loadPairingCodes());
        break;
      case "users":
        jobs.push(s.loadSecurity());
        break;
      case "codex":
        jobs.push(this.loadCodex(), s.loadBackups(), s.loadExport(), s.loadStorage());
        break;
      case "machine":
        jobs.push(this.machine.load());
        break;
      case "outputs":
        jobs.push(this.loadOutputs());
        break;
      case "status":
        jobs.push(this.loadDetails(), s.loadStorage(), this.loadMachineDetails(), this.machine.load());
        break;
      case "machines":
        jobs.push(s.loadDevices(), this.loadDetails());
        break;
      case "logs":
        jobs.push(s.loadDevices(), this.loadLog());
        break;
      case "updates":
        // (The Updates tab reads its own, every few seconds while it is shown.)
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

  /** Forgets this browser's key for the server and goes back to pairing. */
  forget() {
    this.link.forgetServer();
    void this.boot(typeof location !== "undefined" ? location.pathname : "/admin");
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
  siteKey(): string | null {
    return this.token;
  }
  clientId(): string | null {
    return null;
  }
  notice(level: NoticeLevel, text: string, key?: string): void {
    const n: AdminNotice = { id: ++this.noticeSeq, level, text, ...(key ? { key } : {}) };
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
  /** The panel's dialog was answered (false / null: cancelled). */
  answer(v: boolean | string | null) {
    const p = this.prompt;
    this.prompt = null;
    if (!p) return;
    if (p.kind === "confirm") p.resolve(v === true || typeof v === "string");
    else p.resolve(typeof v === "string" && v.trim() ? v.trim() : null);
  }
}
