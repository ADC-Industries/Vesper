// Saving the program format (admins: `PUT /api/v1/transept/format`), shared by Config ▸ Output
// and the top bar's format dialog. A `409` (the output locked while live or recording) is kept
// as `output.lock` for the Config page's lock banner and the dialog; other failures are a toast.

import type { PutTranseptFormat, TranseptFormat, TranseptStatus, VerticalMode } from "$protocol";
import { ApiRequestError } from "@vesper/client";
import { lockMessage } from "./format";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";
import { setVertical } from "./verticalActions";

class Output {
  private refused = $state.raw<{ conn: unknown; text: string } | null>(null);
  busy = $state(false);

  /** The server's last refusal of a format change on this connection (409), for the lock banner; null when none. */
  get lock(): string | null {
    return this.refused && this.refused.conn === session.conn ? this.refused.text : null;
  }

  clearLock() {
    this.refused = null;
  }

  /** Saves the format; true when the server took it (its status is applied at once). */
  async save(format: TranseptFormat): Promise<boolean> {
    const conn = session.conn;
    if (!conn || this.busy) return false;
    this.busy = true;
    try {
      const t = await conn.rest.request<TranseptStatus>("PUT", "/transept/format", { format } satisfies PutTranseptFormat);
      if (session.conn !== conn) return false;
      session.transept = t;
      this.refused = null;
      return true;
    } catch (e) {
      if (session.conn !== conn) return false;
      if (e instanceof ApiRequestError && e.status === 409) this.refused = { conn, text: lockMessage(e.message) };
      else toasts.error("Couldn't change the format", e);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Turns the vertical version on or off (saved at once); a 409 is the lock banner's. */
  async vertical(on: boolean, mode?: VerticalMode): Promise<boolean> {
    const conn = session.conn;
    if (!conn || this.busy) return false;
    this.busy = true;
    try {
      const ok = await setVertical(on, (text) => (this.refused = { conn, text }), mode);
      if (ok) this.refused = null;
      return ok;
    } finally {
      this.busy = false;
    }
  }
}

export const output = new Output();
