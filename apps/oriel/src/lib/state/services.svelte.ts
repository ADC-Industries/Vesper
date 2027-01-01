// The server's services as Oriel needs them (Svelte 5 runes): whether its screens are turned off
// (`GET /server/services`, then `servicesChanged`; read again after a reconnect). A server that
// doesn't say counts as on.

import type { ServerServices } from "$protocol";
import { session } from "./session.svelte";

class ServicesState {
  private all = $state.raw<ServerServices | null>(null);

  /** The Screens service is turned off: slides and videos go nowhere. */
  get screensOff(): boolean {
    return this.all?.services.find((s) => s.id === "screens")?.enabled === false;
  }

  /** Follows the connection. Returns the unsubscribe function. */
  attach(): () => void {
    const conn = session.conn;
    if (!conn) return () => {};
    this.all = null;
    /** Counts the events: a read that began before one is dropped. */
    let told = 0;
    const load = async () => {
      const before = told;
      try {
        const v = await conn.rest.serverServices();
        if (session.conn === conn && told === before) this.all = v;
      } catch {
        /* not known: nothing is shown */
      }
    };
    const offs = [
      conn.onServicesChanged((s) => {
        told++;
        this.all = s;
      }),
      conn.onSynced(() => void load()),
    ];
    return () => offs.forEach((o) => o());
  }
}

export const servicesState = new ServicesState();
