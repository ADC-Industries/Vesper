// The Site pages' state (Svelte 5 runes), shared by Oriel's Site page and the web admin panel:
// the site's status and settings, its PCs and the PCs waiting for approval, pairing codes,
// devices, join requests, the site code, events, keys, users, audit and membership (refetched
// on `siteChanged`, or as the owner polls), and the Codex's protection: settings backups and
// restores, nightly exports and imports (refetched on `codexChanged`). On a show box the
// Codex's routes answer `409 codexElsewhere`: they go through a side connection to the Codex
// box (plan 2.5). Admin actions refused with 403 ask to unlock admin with the site's admin
// password (or to sign in) in this window, and run again. The setup (`POST /site/setup`, take
// over) is here too, for the setup wizard.
//
// It reaches its connection only through a `SiteHost` (site/host.ts): Oriel's main connection
// (state/site.svelte.ts) or the admin panel's own (admin/).

import type {
  BackupSetSummary,
  CodexBox,
  CodexExportStatus,
  CodexStatus,
  CodexStorage,
  FinishSetup,
  JoinCodeInfo,
  JoinRequestInfo,
  PairingRequest,
  PcRole,
  PutPc,
  SitePairingCode,
  SitePc,
  SiteSettings,
  QueuedRestore,
  RemoteAccess,
  RemoteAccessSettings,
  ScheduledExport,
  SiteApiKey,
  SiteAuditEntry,
  SiteDevice,
  SiteEvent,
  SiteMembership,
  SiteSession,
  SiteStatus,
  SiteUser,
} from "$protocol";
import { windowSessions, errorText, ApiRequestError, type RestClient } from "@vesper/client";
import { SiteClient } from "../server/site";
import { CodexBackupsClient } from "../server/codexBackups";
import { CodexClient } from "../server/codex";
import { CodexBoxError, CodexBoxLink, boxName, type CodexBoxPrompts } from "../server/codexBox";
import { RECENT_EVENTS, withSiteEvent, type SiteTab } from "../pages/site/logic";
import { afterRestartRead, type LinkRestart } from "../pages/site/remoteAccess";
import type { NoticeLevel, SiteHost } from "./host";
import type { SetupActions } from "./setup.svelte";

/** A question the Site page asks in its own dialog (the admin password, or a sign-in). */
export interface SiteAsk {
  kind: "unlock" | "signIn";
  error: string | null;
}
export interface SiteAnswer {
  /** The admin password (unlock), or the user's password (sign-in). */
  user?: string;
  password?: string;
}

export class SitePageState {
  tab = $state<SiteTab>("devices");
  status = $state.raw<SiteStatus | null>(null);
  devices = $state.raw<SiteDevice[]>([]);
  joinRequests = $state.raw<JoinRequestInfo[]>([]);
  pairings = $state.raw<PairingRequest[]>([]);
  joinCode = $state.raw<JoinCodeInfo | null>(null);
  /** When `joinCode` was read (its `expiresInSeconds` counts from then). */
  joinCodeAt = $state(0);
  events = $state.raw<SiteEvent[]>([]);
  apiKeys = $state.raw<SiteApiKey[]>([]);
  users = $state.raw<SiteUser[]>([]);
  audit = $state.raw<SiteAuditEntry[]>([]);
  membership = $state.raw<SiteMembership | null>(null);
  /** The site settings (admins only: null when this window may not read them). */
  settings = $state.raw<SiteSettings | null>(null);
  /** The site's PCs, one row each. */
  pcs = $state.raw<SitePc[]>([]);
  /** The server's rolling pairing code (admins), and the one-time codes waiting. */
  pairingCode = $state.raw<SitePairingCode | null>(null);
  mintedCodes = $state.raw<SitePairingCode[]>([]);
  /** When the codes were read (their `expiresInSeconds` count from then). */
  codesAt = $state(0);
  /** The one-time code made last in this window (shown large until it is used or ends). */
  newCodeId = $state<number | null>(null);
  backups = $state.raw<BackupSetSummary[]>([]);
  restores = $state.raw<QueuedRestore[]>([]);
  exportStatus = $state.raw<CodexExportStatus | null>(null);
  scheduled = $state.raw<ScheduledExport[]>([]);
  storage = $state.raw<CodexStorage | null>(null);
  /** Remote access (the site's server only; read by every PC, changed by admins). */
  remoteAccess = $state.raw<RemoteAccess | null>(null);
  /** Why a list couldn't be read (by list), shown in its place. */
  problems = $state<Record<string, string>>({});
  /** The Codex box the Codex's routes go to (a show box's side connection), or null. */
  managedOn = $state.raw<CodexBox | null>(null);
  /** The admin password or sign-in question, while open. */
  ask = $state.raw<SiteAsk | null>(null);
  private answer: ((v: SiteAnswer | null) => void) | null = null;
  private link: CodexBoxLink | null = null;
  private linkFor: unknown = null;
  private shown = false;

  constructor(readonly host: SiteHost) {}

  // ------------------------------------------------------------ the host, for the tabs

  /** The REST client of the open connection, or null. */
  rest = () => this.host.rest();
  get serverId(): string | null {
    return this.host.serverId();
  }
  get serverName(): string | null {
    return this.host.serverName();
  }
  /** True when the server announces `cap` (`GET /server`'s capabilities). */
  has = (cap: string) => this.host.has(cap);
  /** The site's Codex as this server has it (null: unknown). */
  get codex(): CodexStatus | null {
    return this.host.codex();
  }
  notice = (level: NoticeLevel, text: string, key?: string) => this.host.notice(level, text, key);
  confirm = (title: string, message: string, confirm = "Delete", danger = true) => this.host.confirm(title, message, confirm, danger);
  askText = (title: string, value = "", confirm = "OK", label = "Name") => this.host.askText(title, value, confirm, label);

  /** The site client of the main connection. */
  client(): SiteClient | null {
    const r = this.host.rest();
    return r ? new SiteClient(r) : null;
  }

  /** The site key and client ID, for requests that aren't JSON. */
  auth() {
    return { token: () => this.host.siteKey(this.managedOn?.serverId), clientId: this.host.clientId() };
  }

  reset() {
    this.status = null;
    this.devices = [];
    this.joinRequests = [];
    this.pairings = [];
    this.joinCode = null;
    this.events = [];
    this.apiKeys = [];
    this.users = [];
    this.audit = [];
    this.membership = null;
    this.settings = null;
    this.pcs = [];
    this.pairingCode = null;
    this.mintedCodes = [];
    this.codesAt = 0;
    this.newCodeId = null;
    this.backups = [];
    this.restores = [];
    this.exportStatus = null;
    this.scheduled = [];
    this.storage = null;
    this.remoteAccess = null;
    this.linkRestart = null;
    this.problems = {};
    this.link?.reset();
    this.link = null;
    this.managedOn = null;
    if (this.shown) void this.loadAll();
  }

  /** The page opened: load everything it shows. */
  open() {
    this.shown = true;
    void this.loadAll();
  }
  close() {
    this.shown = false;
  }

  async loadAll() {
    await Promise.all([
      this.loadStatus(),
      this.loadSettings(),
      this.loadPcs(),
      this.loadPairingCodes(),
      this.loadDevices(),
      this.loadJoin(),
      this.loadJoinCode(),
      this.loadEvents(),
      this.loadSecurity(),
      this.loadBackups(),
      this.loadExport(),
      this.loadStorage(),
      this.loadRemoteAccess(),
    ]);
  }

  /** Reads one list; a failure is kept (shown in its place), never thrown. */
  private async read<T>(key: string, p: Promise<T> | undefined, set: (v: T) => void): Promise<void> {
    if (!p) return;
    const conn = this.host.rest();
    try {
      const v = await p;
      if (this.host.rest() !== conn) return;
      set(v);
      if (this.problems[key]) {
        const next = { ...this.problems };
        delete next[key];
        this.problems = next;
      }
    } catch (e) {
      if (this.host.rest() !== conn) return;
      this.problems = { ...this.problems, [key]: errorText(e) };
    }
  }

  loadStatus = () =>
    this.read("status", this.client()?.status(), (v) => {
      this.status = v;
      this.membership = v.membership;
      this.noteSession(v.you);
    });

  /** Who this window acts as, as the server says now: an ended session's token is dropped and
   *  the change is told (`WindowSessions.update`). */
  private noteSession(you: SiteSession) {
    const id = this.host.serverId();
    if (!id) return;
    const text = windowSessions.update(id, you);
    if (text) this.host.notice("info", text, "site:session");
  }

  /** Reads who this window acts as (`GET /site/session`), also while the Site page is closed. */
  async loadSession() {
    const s = this.client();
    const conn = this.host.rest();
    if (!s) return;
    try {
      const you = await s.session();
      if (this.host.rest() !== conn) return;
      if (this.status) this.status = { ...this.status, you };
      this.noteSession(you);
    } catch {
      /* read again with the next change */
    }
  }
  /** The settings (admins): quietly null for a window that may not read them. */
  async loadSettings() {
    const s = this.client();
    const conn = this.host.rest();
    if (!s) return;
    try {
      const v = await s.settings();
      if (this.host.rest() === conn) this.settings = v;
    } catch {
      if (this.host.rest() === conn) this.settings = null;
    }
  }
  loadPcs = () => this.read("pcs", this.client()?.pcs(), (v) => (this.pcs = v));
  /** The rolling code and the one-time codes (admins; a refusal is kept in `problems.codes`). */
  async loadPairingCodes() {
    const s = this.client();
    if (!s) return;
    await Promise.all([
      this.read("codes", s.pairingCode(), (v) => (this.pairingCode = v)),
      this.read("mintedCodes", s.pairingCodes(), (v) => {
        this.mintedCodes = v;
        if (this.newCodeId !== null && !v.some((c) => c.id === this.newCodeId)) this.newCodeId = null;
      }),
    ]);
    this.codesAt = Date.now();
  }
  loadDevices = () => this.read("devices", this.client()?.devices(), (v) => (this.devices = v));
  loadJoin = () =>
    Promise.all([
      this.read("joinRequests", this.client()?.joinRequests(), (v) => (this.joinRequests = v)),
      this.read("pairings", this.client()?.pairings(), (v) => (this.pairings = v)),
    ]);
  async loadJoinCode() {
    const s = this.client();
    if (!s) return;
    try {
      const c = await s.joinCode();
      this.joinCode = c;
      this.joinCodeAt = Date.now();
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 404) this.joinCode = null;
    }
  }
  loadEvents = () => this.read("events", this.client()?.events(RECENT_EVENTS), (v) => (this.events = v));
  loadSecurity = () =>
    Promise.all([
      this.read("apiKeys", this.client()?.apiKeys(), (v) => (this.apiKeys = v)),
      this.read("users", this.client()?.users(), (v) => (this.users = v)),
      this.read("audit", this.client()?.audit(100), (v) => (this.audit = v)),
    ]);
  loadBackups = () =>
    Promise.all([
      this.read("backups", this.codexBoxQuiet((c) => c.sets()), (v) => (this.backups = v)),
      this.read("restores", this.codexBoxQuiet((c) => c.restores()), (v) => (this.restores = v)),
    ]);
  loadExport = () =>
    Promise.all([
      this.read("export", this.codexBoxQuiet((c) => c.exportStatus()), (v) => (this.exportStatus = v)),
      this.read("scheduled", this.codexBoxQuiet((c) => c.scheduled()), (v) => (this.scheduled = v)),
    ]);
  loadStorage = () => {
    const r = this.host.rest();
    return this.read("storage", r ? new CodexClient(r).storage() : undefined, (v) => (this.storage = v));
  };

  /** Remote access: only the site's server has it (elsewhere nothing is read). */
  loadRemoteAccess = async () => {
    if (this.status && !this.status.running) return;
    const p = this.client()?.remoteAccess();
    const restart = this.linkRestart;
    if (!restart || !p) return this.read("remoteAccess", p, (v) => (this.remoteAccess = v));
    // The site's link restarting (a change of the public addresses or the router): a read that
    // fails is the restart itself, shown as "Restarting…", never as a problem.
    const conn = this.host.rest();
    let ok = false;
    try {
      const v = await p;
      if (this.host.rest() !== conn) return;
      this.remoteAccess = v;
      ok = true;
    } catch {
      if (this.host.rest() !== conn) return;
    }
    if (this.linkRestart !== restart) return;
    this.linkRestart = afterRestartRead(restart, ok, Date.now());
    if (ok && this.problems.remoteAccess) {
      const next = { ...this.problems };
      delete next.remoteAccess;
      this.problems = next;
    }
    // Over without a working read (it didn't come back): read again, showing why.
    if (!ok && !this.linkRestart) void this.loadRemoteAccess();
  };

  /** A restart of the site's link that the last remote access change started, until a read
   *  shows it back (`RemoteAccess.restarting`; [`afterRestartRead`]). */
  linkRestart = $state.raw<LinkRestart | null>(null);

  /**
   * Applies remote access (admins): the Site Manager's setting at once (the site's link
   * starts again only when the public addresses or the router's address changed). True when
   * applied; otherwise the notice says why and the settings are read again (another admin's
   * change shows).
   */
  async saveRemoteAccess(body: RemoteAccessSettings): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const rev = this.remoteAccess?.settings.revision ?? null;
    const r = await this.admin("Applying remote access", () => s.putRemoteAccess(body, rev));
    if (r) {
      this.remoteAccess = r;
      this.linkRestart = r.restarting ? { since: Date.now(), failed: false } : null;
      return true;
    }
    void this.loadRemoteAccess();
    return false;
  }

  siteChanged(parts: string[]) {
    // The session ended (idle, a restart, the access setup changed): this window acts with the
    // PC's role again, wherever it is.
    if (parts.includes("session") && !this.shown) void this.loadSession();
    // The setup (`status.setup`) is watched while the page is closed too: the setup wizard.
    if (parts.includes("status") && !this.shown) void this.loadStatus();
    if (!this.shown) return;
    if (parts.includes("status") || parts.includes("membership") || parts.includes("session")) {
      void this.loadStatus();
      void this.loadSettings();
    }
    if (parts.includes("pcs")) void this.loadPcs();
    if (parts.includes("pairingCodes")) void this.loadPairingCodes();
    if (parts.includes("devices")) void this.loadDevices();
    if (parts.includes("joinRequests") || parts.includes("pairings")) void this.loadJoin();
    if (parts.includes("pairings")) void this.loadPcs();
    if (parts.includes("joinCodes")) void this.loadJoinCode();
    if (parts.includes("apiKeys") || parts.includes("users")) void this.loadSecurity();
    if (parts.includes("remoteAccess")) void this.loadRemoteAccess();
  }

  /** A `siteEvent`: "Recently" gets it at once (no refetch). */
  siteEvent(e: SiteEvent) {
    if (this.shown) this.events = withSiteEvent(this.events, e);
  }

  /** The socket came back: what happened meanwhile wasn't sent, so read the lists again. */
  reconnected() {
    if (this.shown) void this.loadAll();
  }

  codexChanged(parts: string[]) {
    if (!this.shown) return;
    if (parts.includes("backups") || parts.includes("restores")) void this.loadBackups();
    if (parts.includes("collections") || parts.includes("status")) void this.loadStorage();
    if (parts.includes("exports")) void this.loadExport();
  }

  // ------------------------------------------------------------ the side connection

  private sideLink(): CodexBoxLink {
    if (this.link && this.linkFor === this.host.rest()) return this.link;
    this.link?.reset();
    const link = new CodexBoxLink({
      token: (box) => this.host.siteKey(box?.serverId),
      clientId: () => this.host.clientId(),
      prompts: this.host.codexBoxPrompts?.() ?? this.plainPrompts(),
    });
    link.subscribe((b) => (this.managedOn = b));
    this.link = link;
    this.linkFor = this.host.rest();
    return link;
  }

  /** The Codex box's questions where the host has no prompts of its own (the web admin
   *  panel): asked with the host's confirm, the rest told. */
  private plainPrompts(): CodexBoxPrompts {
    const name = (box: CodexBox) => boxName(box, this.host.codex()?.sync?.name);
    return {
      ask: (box) => this.host.confirm("Codex box", `Backups and exports are kept on ${name(box)}. Use it for this?`, `Use ${name(box)}`, false),
      unpaired: async (box) => this.host.notice("warning", `Backups and exports are kept on ${name(box)}, and this browser isn't paired with it: open its own admin page.`, "site:codexBox"),
      unreachable: async (box) => this.host.notice("warning", `${name(box)} didn't answer: backups and exports are kept there.`, "site:codexBox"),
    };
  }

  /** Runs a Codex protection request here, or on the Codex box (a show box asks first). */
  codexBox<T>(fn: (c: CodexBackupsClient, rest: RestClient) => Promise<T>): Promise<T> {
    const conn = this.host.rest();
    if (!conn) return Promise.reject(new Error("Not connected"));
    return this.sideLink().run(conn, (rest) => fn(new CodexBackupsClient(rest), rest));
  }

  /** Without asking: on a show box only once the operator agreed to use the Codex box. */
  codexBoxQuiet<T>(fn: (c: CodexBackupsClient) => Promise<T>): Promise<T> | undefined {
    const conn = this.host.rest();
    if (!conn) return undefined;
    if (this.link && this.linkFor === conn && this.managedOn) return this.link.run(conn, (rest) => fn(new CodexBackupsClient(rest)));
    return fn(new CodexBackupsClient(conn)).catch((e) => {
      if (e instanceof ApiRequestError && e.code === "codexElsewhere") throw new Error(`Kept on ${boxName(e.codex, this.host.codex()?.sync?.name)}`);
      throw e;
    });
  }

  /** True when a list failed because it is kept on the Codex box (a show box). */
  elsewhere(key: string): boolean {
    return (this.problems[key] ?? "").startsWith("Kept on ");
  }

  /** The operator asked to use the Codex box for this page (a show box). */
  async useCodexBox() {
    try {
      await this.codexBox((c) => c.sets());
      await Promise.all([this.loadBackups(), this.loadExport()]);
    } catch (e) {
      if (!(e instanceof CodexBoxError && e.reason === "declined")) this.fail(e, "Reaching the Codex box");
    }
  }

  // ------------------------------------------------------------ admin actions

  /**
   * Runs an admin action; on 403 asks for the site's admin password (access `operatorPcs`) or a sign-in
   * (`users`) and runs it again. Failures become one notice. Returns the result, or
   * `undefined` when it didn't happen.
   */
  async admin<T>(what: string, fn: () => Promise<T>): Promise<T | undefined> {
    for (let attempt = 0; attempt < 3; attempt++) {
      try {
        return await fn();
      } catch (e) {
        if (e instanceof ApiRequestError && e.status === 403 && attempt < 2 && (await this.unlockFor(e))) continue;
        if (e instanceof CodexBoxError && e.reason === "declined") return undefined;
        this.fail(e, what);
        return undefined;
      }
    }
    return undefined;
  }

  /** After a 403 (or Unlock admin / Sign in): asks for the admin password or a sign-in, as the
   *  site's access setup needs, for this window. */
  async unlockFor(e?: ApiRequestError): Promise<boolean> {
    const site = this.client();
    if (!site) return false;
    let access = this.status?.you.access;
    try {
      access = (await site.session()).access;
    } catch {
      /* keep what we knew */
    }
    if (access !== "operatorPcs" && access !== "users") {
      if (e) this.host.notice("warning", e.message, "site:forbidden");
      return false;
    }
    let error: string | null = null;
    for (;;) {
      const a = await this.question({ kind: access === "operatorPcs" ? "unlock" : "signIn", error });
      if (!a) return false;
      try {
        const you = access === "operatorPcs" ? await site.unlock(a.password ?? "") : await site.signIn({ user: a.user ?? "", password: a.password ?? "" });
        // The session's token, for this window only: sent with every request from now on.
        const id = this.host.serverId();
        if (id) windowSessions.started(id, you);
        void this.loadStatus();
        void this.loadSettings();
        return true;
      } catch (err) {
        error = err instanceof ApiRequestError && err.status === 401 ? (access === "operatorPcs" ? "Wrong admin password" : "Wrong user name or password") : errorText(err);
      }
    }
  }

  private question(q: SiteAsk): Promise<SiteAnswer | null> {
    this.answer?.(null);
    this.ask = q;
    return new Promise((resolve) => (this.answer = resolve));
  }

  /** The unlock / sign-in dialog's answer (null: cancelled). */
  reply(v: SiteAnswer | null) {
    const r = this.answer;
    this.answer = null;
    this.ask = null;
    r?.(v);
  }

  async lock() {
    const s = this.client();
    if (!s) return;
    const id = this.host.serverId();
    try {
      if (this.status?.you.access === "users") await s.signOut();
      else await s.lock();
    } catch (e) {
      this.fail(e, "Locking");
    }
    if (id) windowSessions.drop(id);
    void this.loadStatus();
    void this.loadSettings();
  }

  fail(e: unknown, what: string) {
    const forbidden = e instanceof ApiRequestError && e.status === 403;
    const msg = e instanceof CodexBoxError ? `${what} isn't possible here: ${e.message}.` : forbidden ? `${what} is for the site's admins: ${errorText(e)}` : `${what} failed: ${errorText(e)}`;
    this.host.notice(forbidden ? "warning" : "error", msg, `site:${what}`);
  }

  /** Runs a site admin action and refetches what it changed. */
  async act(what: string, fn: (s: SiteClient) => Promise<unknown>, after: () => Promise<unknown> = () => Promise.resolve()): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const ok = (await this.admin(what, async () => {
      await fn(s);
      return true;
    })) === true;
    await after();
    return ok;
  }

  async newCode() {
    const s = this.client();
    if (!s) return;
    const c = await this.admin("Making a site code", () => s.newJoinCode());
    if (c) {
      this.joinCode = c;
      this.joinCodeAt = Date.now();
      void this.loadEvents();
    }
  }

  // ------------------------------------------------------------ site access

  /** Makes a one-time pairing code that gives `role`; it is shown large until used. */
  async mintCode(role: PcRole) {
    const s = this.client();
    if (!s) return;
    const c = await this.admin(`Making a one-time ${role === "admin" ? "Admin" : "Operator"} code`, () => s.mintPairingCode(role));
    if (c?.id !== undefined) this.newCodeId = c.id;
    await this.loadPairingCodes();
  }

  /** Takes a one-time code back. */
  cancelCode = (c: SitePairingCode) => (c.id === undefined ? Promise.resolve(false) : this.act("Taking the code back", (s) => s.cancelPairingCode(c.id as number), () => this.loadPairingCodes()));

  /** Renames a PC or changes its role. */
  putPc = (pc: SitePc, body: PutPc, what: string) => this.act(what, (s) => s.putPc(pc.id, body), () => Promise.all([this.loadPcs(), this.loadStatus()]));

  /** Removes a PC (the caller confirmed): every key of it is revoked. */
  removePc = (pc: SitePc) => this.act(`Removing ${pc.name}`, (s) => s.removePc(pc.id), () => Promise.all([this.loadPcs(), this.loadSecurity()]));

  /** Approves a PC waiting to pair, with its role. */
  approvePairing = (p: PairingRequest, role: PcRole) =>
    this.act(`Approving ${p.client}`, (s) => s.approvePairing(p.id, role), () => Promise.all([this.loadJoin(), this.loadPcs(), this.loadEvents()]));

  /** Sets or changes the admin password (`current` when one is set). True when it was set. */
  async setAdminPassword(current: string | null, password: string): Promise<true | string> {
    const s = this.client();
    if (!s) return "Not connected";
    try {
      await s.setAdminPassword({ ...(current ? { current } : {}), password });
      void this.loadSettings();
      return true;
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 401) return "The admin password it has now isn't that.";
      if (e instanceof ApiRequestError && e.status === 429) return "Too many wrong passwords: wait a minute and try again.";
      if (e instanceof ApiRequestError && e.status === 403) {
        if (await this.unlockFor(e)) return this.setAdminPassword(current, password);
        return errorText(e);
      }
      return errorText(e);
    }
  }

  // ------------------------------------------------------------ the setup (wizard)

  /**
   * Finishes the site's setup (`POST /site/setup`): its access setup and the admin password,
   * and the site counts as set up. True when done, else what went wrong, in words.
   */
  async finishSetup(body: FinishSetup): Promise<true | string> {
    const s = this.client();
    if (!s) return "Not connected";
    try {
      this.status = await s.finishSetup(body);
      void this.loadSettings();
      return true;
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 400) return `The admin password isn't right: ${errorText(e)}`;
      return errorText(e);
    }
  }

  /** Step 1 of the setup: names the library (the collection this server shows). */
  async nameLibrary(name: string): Promise<true | string> {
    const r = this.host.rest();
    const id = this.host.codex()?.collection;
    if (!r || !id) return "This server has no library to name.";
    try {
      const c = new CodexClient(r);
      const cur = await c.collection(id);
      if (cur.collection.name !== name) await c.updateCollection(id, { name }, cur.revision);
      return true;
    } catch (e) {
      return errorText(e);
    }
  }

  /** What the setup wizard asks of the server. */
  setupActions(): SetupActions {
    return { nameLibrary: (n) => this.nameLibrary(n), finish: (b) => this.finishSetup(b) };
  }

  /** Takes the setup over from the PC that held it (admins). */
  takeOverSetup = () => this.act("Taking over the setup", async (s) => (this.status = await s.takeOverSetup()));
}
