// The lists' "Last used" kept current between loads (see ../lastUsed.ts). MainView starts it
// with the connection; the lists read `liveUses.at(id, lastUsedAt)`.

import type { Connection } from "@vesper/client";
import { jsonEqual, select } from "@vesper/client";
import { LiveUses, liveUseIds, stampOf } from "../lastUsed";

class LiveUsesState {
  private uses = new LiveUses();
  /** Bumped when a stamp is added, so lists that read `at` sort again. */
  private stamps = $state.raw<ReadonlyMap<string, string>>(new Map());

  /** Follows `conn`'s live state; the returned function stops. Stamps from an earlier
   * connection (maybe another server) are dropped. */
  start(conn: Connection): () => void {
    this.uses = new LiveUses();
    this.stamps = this.uses.stamps;
    return select(conn.show, (st) => (st ? liveUseIds(st) : null), jsonEqual).subscribe((ids) => {
      if (this.uses.observe(ids, stampOf(new Date()))) this.stamps = this.uses.stamps;
    });
  }

  /** As `LiveUses.at`. */
  at(id: string, server: string | null | undefined): string | undefined {
    void this.stamps;
    return this.uses.at(id, server);
  }
}

export const liveUses = new LiveUsesState();
