// What every app needs of the site it is connected to (Svelte 5 runes): the site's status, who
// this window acts as, and admin actions: one refused with 403 asks to unlock admin with the
// site's admin password (or to sign in) in this window, and runs again. On a show box the
// Codex's own requests answer `409 codexElsewhere`: they go through a side connection to the
// Codex box. Oriel uses this as it is; Vesper Site Manager's pages build on it
// (apps/site-manager/src/lib/site/sitePage.svelte.ts).
//
// It reaches its connection only through a `SiteHost` (host.ts).

import type { BackupSetSummary, CodexBox, CodexStatus, SiteMembership, SiteSession, SiteStatus } from "$protocol";
import { errorText } from "../errors";
import { ApiRequestError, type RestClient } from "../rest";
import { windowSessions } from "../siteSession";
import { CodexBackupsClient } from "./codexBackups";
import { CodexBoxError, CodexBoxLink, boxName, type CodexBoxPrompts } from "./codexBox";
import type { NoticeLevel, SiteHost } from "./host";
import { SiteClient } from "./siteClient";

/** A question asked in the unlock dialog (the admin password, or a sign-in). */
export interface SiteAsk {
  kind: "unlock" | "signIn";
  error: string | null;
}
export interface SiteAnswer {
  /** The admin password (unlock), or the user's password (sign-in). */
  user?: string;
  password?: string;
}

export class SiteAdmin {
  status = $state.raw<SiteStatus | null>(null);
  membership = $state.raw<SiteMembership | null>(null);
  /** The settings backups in the Codex, each machine's set. */
  backups = $state.raw<BackupSetSummary[]>([]);
  /** Why a list couldn't be read (by list), shown in its place. */
  problems = $state<Record<string, string>>({});
  /** The Codex box the Codex's routes go to (a show box's side connection), or null. */
  managedOn = $state.raw<CodexBox | null>(null);
  /** The server is away for a moment, as asked for here (its Core restarts): a read that fails
   *  meanwhile isn't shown as a problem. */
  quiet = false;
  /** The admin password or sign-in question, while open. */
  ask = $state.raw<SiteAsk | null>(null);
  private answer: ((v: SiteAnswer | null) => void) | null = null;
  private link: CodexBoxLink | null = null;
  private linkFor: unknown = null;
  /** The app shows the whole site now (Vesper Site Manager's pages): it reads everything itself. */
  protected shown = false;

  constructor(readonly host: SiteHost) {}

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
  confirm = (title: string, message: string, confirm = "Delete", danger = true, list?: string[]) => this.host.confirm(title, message, confirm, danger, list);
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

  /** Forgets what was read (another connection). */
  reset() {
    this.status = null;
    this.membership = null;
    this.backups = [];
    this.problems = {};
    this.link?.reset();
    this.link = null;
    this.managedOn = null;
  }

  /** Reads one list; a failure is kept (shown in its place), never thrown. */
  protected async read<T>(key: string, p: Promise<T> | undefined, set: (v: T) => void): Promise<void> {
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
      if (this.host.rest() !== conn || this.quiet) return;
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

  /** Reads who this window acts as (`GET /site/session`). */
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
  /** Reads the settings backups' sets (on a show box: the Codex box's, once agreed). */
  async loadBackups(): Promise<void> {
    await this.read("backups", this.codexBoxQuiet((c) => c.sets()), (v) => (this.backups = v));
  }

  /** Something of the site changed (`siteChanged`): the session may have ended (idle, a restart,
   *  the access setup changed), so this window acts with the PC's role again. */
  siteChanged(parts: string[]) {
    if (this.shown) return;
    if (parts.includes("session")) void this.loadSession();
    if (parts.includes("status")) void this.loadStatus();
  }

  /** This window acts as someone else now (unlocked, signed in, locked): read what that changes. */
  protected async sessionChanged(): Promise<void> {
    await this.loadStatus();
  }

  /** The Codex box is used from now on: read again what is kept there. */
  protected async codexBoxUsed(): Promise<void> {
    await this.loadBackups();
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

  /** The Codex box's questions where the host has no prompts of its own (Vesper
   *  Site Manager): asked with the host's confirm, the rest told. */
  private plainPrompts(): CodexBoxPrompts {
    const name = (box: CodexBox) => boxName(box, this.host.codex()?.sync?.name);
    return {
      ask: (box) => this.host.confirm("Codex box", `Backups and exports are kept on ${name(box)}. Use it for this?`, `Use ${name(box)}`, false),
      unpaired: async (box) => this.host.notice("warning", `Backups and exports are kept on ${name(box)}, and this computer isn't paired with it: connect to it and pair there.`, "site:codexBox"),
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
      await this.codexBoxUsed();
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
        void this.sessionChanged();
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
    void this.sessionChanged();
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
}
