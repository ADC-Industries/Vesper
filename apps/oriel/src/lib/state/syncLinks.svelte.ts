// The Library's sync panel (two-way sync of a collection with the site server's Codex, on a
// box showing its own Codex): the links of this Codex, linking the active collection with one
// of the site server's (its collections read over REST with the site key), a run now, the
// conflicts flagged and dismissed, and unlinking (server/syncLinks).

import type { CollectionSummary, SiteCodex, SyncLinkInfo } from "$protocol";
import { CodexClient } from "../server/codex";
import { RestClient } from "../server/rest";
import { answeringAddress } from "../server/siteCodexes";
import { canSync, runSummary } from "../server/syncLinks";
import { codexes } from "./codexes.svelte";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";

class SyncLinksState {
  links = $state.raw<SyncLinkInfo[]>([]);
  /** The site server's collections (to link with), once asked. */
  remote = $state.raw<CollectionSummary[] | null>(null);
  /** The one picked to link with. */
  pick = $state<string>("");
  busy = $state(false);
  problem = $state<string | null>(null);
  private seq = 0;

  /** The site server's Codex. */
  get site(): SiteCodex | null {
    return codexes.list.find((c) => c.siteServer) ?? null;
  }

  /** This Codex is a box's own in a site. */
  get available(): boolean {
    return canSync(codexes.current, codexes.list);
  }

  /** The link of collection `id`. */
  of(id: string | null | undefined): SyncLinkInfo | null {
    return this.links.find((l) => l.collection === id) ?? null;
  }

  async load() {
    const rest = session.conn?.rest;
    const seq = ++this.seq;
    if (!rest || !this.available) {
      this.links = [];
      return;
    }
    try {
      const l = await new CodexClient(rest).syncLinks();
      if (seq === this.seq) this.links = l;
    } catch {
      if (seq === this.seq) this.links = [];
    }
  }

  /** The site server's collections, read once (for the picker). */
  async loadRemote() {
    const site = this.site;
    if (!site || this.remote) return;
    this.problem = null;
    try {
      const address = await answeringAddress(site);
      if (!address) throw new Error(`${site.name} didn't answer.`);
      const key = session.siteKey(site.serverId);
      const rest = new RestClient({ baseUrl: address, token: () => key, timeoutMs: 30_000 });
      this.remote = await new CodexClient(rest).collections();
      this.pick = this.remote[0]?.collection.id ?? "";
    } catch (e) {
      this.problem = errorText(e);
    }
  }

  private async act(f: (c: CodexClient) => Promise<unknown>) {
    const rest = session.conn?.rest;
    if (!rest || this.busy) return;
    this.busy = true;
    this.problem = null;
    try {
      await f(new CodexClient(rest));
    } catch (e) {
      this.problem = errorText(e);
    } finally {
      // (Also after a failure: a link created before its first run failed is shown.)
      await this.load();
      this.busy = false;
    }
  }

  /** Syncs collection `collection` with the one picked of the site server's, then runs. */
  link(collection: string) {
    const remote = this.pick;
    if (!remote) return;
    return this.act(async (c) => {
      const l = await c.createSyncLink({ collection, remoteCollection: remote });
      const r = await c.runSync(l.id);
      session.conn?.pushNotice("info", runSummary(r, l.serverName), `sync:${l.id}`);
      void libraryPage.load();
    });
  }

  run(l: SyncLinkInfo) {
    return this.act(async (c) => {
      const r = await c.runSync(l.id);
      session.conn?.pushNotice("info", runSummary(r, l.serverName), `sync:${l.id}`);
      void libraryPage.load();
    });
  }

  dismiss(l: SyncLinkInfo) {
    return this.act((c) => c.dismissSync(l.id));
  }

  unlink(l: SyncLinkInfo) {
    return this.act((c) => c.unlinkSync(l.id));
  }
}

export const syncLinks = new SyncLinksState();
