// The active collection's media that aren't on this box (crates/protocol/README.md, "Missing
// media"): a document's media another campus has and this one doesn't yet ("not here yet": the
// library lists the item, its file is elsewhere), being copied, or missing. A slide naming one
// shows that state on its tile instead of a picture of it; the server draws the slide without
// it. Loaded per connection (`status=missing`, so only the few that aren't here), again on
// `codexChanged {parts: ["media"]}` or `["status"]` (another collection shown), a media asset's
// `documentChanged`, and a reconnect.

import { itemBadge, type ItemBadge } from "../pages/library/libraryItems";
import { CodexClient } from "../server/codex";
import { changes } from "./events";
import { session } from "./session.svelte";
import { siteState } from "./site.svelte";

type Conn = typeof session.conn;

class MediaAwayState {
  private st = $state.raw<{ conn: Conn; away: ReadonlyMap<string, ItemBadge> }>({ conn: null, away: new Map() });

  /** The state of asset `id` when it isn't here (null: here, or not known to be away). */
  of(id: string): ItemBadge | null {
    return this.st.conn === session.conn ? (this.st.away.get(id) ?? null) : null;
  }

  /** The first of `assets` that isn't here, with its state (null: all here). */
  first(assets: Iterable<string>): { asset: string; badge: ItemBadge } | null {
    for (const asset of assets) {
      const badge = this.of(asset);
      if (badge) return { asset, badge };
    }
    return null;
  }

  /** Called once per connection: loads, and follows the changes. */
  attach(): () => void {
    this.st = { conn: session.conn, away: new Map() };
    void this.load();
    const offCodex = changes.on("codexChanged", (e) => {
      if (e.parts.includes("media") || e.parts.includes("status")) void this.load();
    });
    const offDoc = changes.on("documentChanged", (e) => {
      if (e.kind === "mediaAsset") void this.load();
    });
    const offSynced = session.conn?.onSynced((reconnect) => reconnect && void this.load());
    return () => {
      offCodex();
      offDoc();
      offSynced?.();
    };
  }

  async load(): Promise<void> {
    const conn = session.conn;
    if (!conn || !siteState.has("codex")) return;
    if (!siteState.codex) await siteState.loadCodex();
    const collection = siteState.codex?.collection;
    if (!collection || session.conn !== conn) return;
    try {
      const list = await new CodexClient(conn.rest).media(collection, ["missing"]);
      const away = new Map<string, ItemBadge>();
      for (const m of list) {
        const b = itemBadge(m);
        if (b) away.set(m.asset.id, b);
      }
      if (session.conn === conn) this.st = { conn, away };
    } catch {
      /* an older server, or the Codex away: nothing marked */
    }
  }
}

export const mediaAway = new MediaAwayState();
