// Site Manager's live updates: the server's WebSocket with `?stream=events` (README,
// "WebSocket", "Events only"): no show state, only the events. `siteChanged` and
// `codexChanged` say what to read again; while the socket is open the pages they cover aren't
// polled. It reconnects with a growing pause (1 s … 15 s) until stopped. Plain TypeScript.

import type { ServerMessage, SiteEvent } from "$protocol";
import type { SocketLike } from "@vesper/client";

export interface EventHandlers {
  siteChanged(parts: string[]): void;
  codexChanged(parts: string[]): void;
  /** Something happened in the site ("Recently"). */
  siteEvent(e: SiteEvent): void;
  /** The site removed this computer (its key was revoked). */
  revoked(): void;
  /** The socket opened (`true`; after a reconnect anything may have changed meanwhile) or
   *  closed (`false`). */
  live(on: boolean): void;
}

/** The events-only URL of a WebSocket URL (`…/api/v1/ws?protocolVersion=1&token=…`). */
export function eventsUrl(wsUrl: string): string {
  const u = new URL(wsUrl);
  u.searchParams.set("stream", "events");
  return u.toString();
}

/** The pause before reconnect attempt `n` (1-based), ms. */
export function retryDelay(n: number): number {
  return Math.min(15_000, 1000 * 2 ** Math.max(0, n - 1));
}

export class SiteEvents {
  private socket: SocketLike | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private stopped = true;
  private url: string | null = null;

  constructor(
    private readonly on: EventHandlers,
    private readonly open: (url: string) => SocketLike = (u) => new WebSocket(u) as unknown as SocketLike,
  ) {}

  /** Connects to `wsUrl` (made events-only), reconnecting until [`stop`]. */
  start(wsUrl: string) {
    this.stop();
    this.stopped = false;
    this.url = eventsUrl(wsUrl);
    this.connect();
  }

  stop() {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const s = this.socket;
    this.socket = null;
    if (s) {
      s.onclose = null;
      s.onmessage = null;
      s.onerror = null;
      s.onopen = null;
      try {
        s.close(1000, "done");
      } catch {
        /* closed already */
      }
      this.on.live(false);
    }
  }

  private connect() {
    if (this.stopped || !this.url) return;
    let s: SocketLike;
    try {
      s = this.open(this.url);
    } catch {
      this.retry();
      return;
    }
    this.socket = s;
    s.onopen = () => {
      this.attempt = 0;
      this.on.live(true);
    };
    s.onmessage = (ev) => {
      if (typeof ev.data !== "string") return;
      let m: ServerMessage;
      try {
        m = JSON.parse(ev.data) as ServerMessage;
      } catch {
        return;
      }
      if (m.type === "siteChanged") this.on.siteChanged(m.parts);
      else if (m.type === "siteEvent") this.on.siteEvent(m.event);
      else if (m.type === "codexChanged") this.on.codexChanged(m.parts);
    };
    s.onclose = (ev) => {
      if (this.socket !== s) return;
      this.socket = null;
      this.on.live(false);
      if (ev.code === 4003) return this.on.revoked();
      // Another protocol: the app's own requests say so; don't hammer.
      if (ev.code === 4001) return;
      this.retry();
    };
    s.onerror = () => {};
  }

  private retry() {
    if (this.stopped) return;
    this.attempt += 1;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.connect();
    }, retryDelay(this.attempt));
  }
}
