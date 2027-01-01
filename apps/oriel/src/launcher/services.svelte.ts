// The Services tab's state: the services of the Vesper server on this PC, through the Launcher
// (`/launcher/v1/services`), and their switches. The questions before a change and their order
// are the shared `changeService`'s (`@vesper/client`), as in Vesper Site Manager ▸ Devices.
//
// A change is sent without a password first; only when the server wants the site's admin password
// (`403`) is it asked for. It stays in this object's memory, one per time the tab is open, and
// nowhere else.

import { SERVICES_POLL_MS, changeService, liveAnswer, untilBack, type ServiceAct, type ServiceAnswer, type ServiceQuestion } from "@vesper/client";
import type { RestartService, ServerServices, ServiceId, ServiceStatus, SetService } from "$protocol";
import { LauncherError, type LauncherApi } from "./api";
import { errorWords } from "./logic";

export const WRONG_PASSWORD = "That isn't the site's admin password. Try again.";

export class ServicesState {
  /** What the server said last (null: nothing yet). */
  data = $state.raw<ServerServices | null>(null);
  /** The server doesn't answer now. */
  silent = $state(false);
  /** The change being made. */
  busy = $state.raw<{ id: ServiceId; act: ServiceAct } | null>(null);
  /** Its Core restarts: it is away for a few seconds, which isn't "doesn't answer". */
  restarting = $state(false);
  /** Why the last change didn't happen. */
  failed = $state<string | null>(null);
  /** The question open before a change. */
  question = $state.raw<ServiceQuestion | null>(null);
  /** The admin password is asked for (`error`: the one given was wrong). */
  asking = $state.raw<{ error: string | null } | null>(null);

  private password: string | null = null;
  private answered: ((yes: boolean) => void) | null = null;
  private given: ((password: string | null) => void) | null = null;
  private timer: ReturnType<typeof setInterval> | undefined;
  /** Counts the reads and changes: an answer older than the newest one is dropped. */
  private seq = 0;

  constructor(private readonly api: LauncherApi) {}

  /** The tab opened: reads now and every few seconds. */
  open(): void {
    void this.load();
    this.timer = setInterval(() => void this.load(), SERVICES_POLL_MS);
  }

  /** The tab closed: open questions are cancelled and the password forgotten. */
  close(): void {
    clearInterval(this.timer);
    this.seq++;
    this.reply(false);
    this.give(null);
    this.password = null;
  }

  async load(): Promise<void> {
    const n = ++this.seq;
    try {
      const v = await this.api.call<ServerServices>("GET", "/services");
      if (n !== this.seq || (this.restarting && !v.reachable)) return;
      this.data = v;
      this.silent = !v.reachable;
    } catch {
      if (n === this.seq && !this.restarting) this.silent = true;
    }
  }

  /** Turns a service on or off, or restarts it, after the questions. */
  async change(s: ServiceStatus, act: ServiceAct): Promise<void> {
    if (this.busy || this.restarting || this.question || this.asking) return;
    this.failed = null;
    try {
      const v = await changeService(s, act, "this PC", { ask: (q) => this.ask(q), send: (confirm) => this.send(s.id, act, confirm) });
      if (!v) return;
      this.seq++;
      this.data = v;
      this.silent = !v.reachable;
      if (act === "restart" && s.id === "core") await this.coreRestarted();
    } catch (e) {
      this.failed = errorWords(e);
      void this.load();
    }
  }

  private async coreRestarted(): Promise<void> {
    this.restarting = true;
    await untilBack(async () => (await this.api.call<ServerServices>("GET", "/services")).reachable);
    this.restarting = false;
    await this.load();
  }

  /** The question's answer. */
  reply(yes: boolean): void {
    const r = this.answered;
    this.answered = null;
    this.question = null;
    r?.(yes);
  }

  /** The password typed (null: cancelled). */
  give(password: string | null): void {
    const r = this.given;
    this.given = null;
    this.asking = null;
    r?.(password);
  }

  private ask(q: ServiceQuestion): Promise<boolean> {
    this.question = q;
    return new Promise((r) => (this.answered = r));
  }

  private async send(id: ServiceId, act: ServiceAct, confirm: boolean): Promise<ServiceAnswer> {
    for (;;) {
      const password = this.password;
      const how = { ...(confirm ? { confirm } : {}), ...(password !== null ? { password } : {}) };
      this.busy = { id, act };
      try {
        const services =
          act === "restart"
            ? await this.api.call<ServerServices>("POST", `/services/${id}/restart`, how satisfies RestartService)
            : await this.api.call<ServerServices>("PUT", `/services/${id}`, { enabled: act === "on", ...how } satisfies SetService);
        return { services };
      } catch (e) {
        if (!(e instanceof LauncherError)) throw new Error("The Vesper Launcher doesn't answer. Try again in a moment.");
        const live = liveAnswer({ code: e.code, message: e.message, live: (e.data as { error?: { live?: string[] } } | null)?.error?.live });
        if (live) return live;
        if (e.status !== 403) throw e;
      } finally {
        this.busy = null;
      }
      this.password = null;
      this.asking = { error: password === null ? null : WRONG_PASSWORD };
      const typed = await new Promise<string | null>((r) => (this.given = r));
      if (typed === null) return null;
      this.password = typed;
    }
  }
}
