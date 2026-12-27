// Typed REST client for the Codex's collections as every app sees them (crates/protocol/README.md,
// "Codex"): this server's view of the Codex, its collections, a new one, their storage and the
// site's Codexes. Oriel's client adds the Library's part (documents, uploads, media), Vesper Site
// Manager's the looking after (rename, delete, restore, which Codex a box shows). Plain
// TypeScript over a RestClient; errors stay `ApiRequestError`s.

import type { CodexStatus, CodexStorage, CollectionSummary, CreateCollection, SiteCodexes } from "$protocol";
import type { RestClient } from "../rest";

export class CodexCollections {
  constructor(readonly rest: RestClient) {}

  /** This box's view of the site's Codex: role, active collection, counts, sync. */
  status = () => this.rest.get<CodexStatus>("/codex");
  /** The Codex's collections, by sort key then name. */
  collections = () => this.rest.get<CollectionSummary[]>("/codex/collections");
  createCollection = (body: CreateCollection) => this.rest.request<CollectionSummary>("POST", "/codex/collections", body);
  /** Where the Codex's disk space goes. */
  storage = () => this.rest.get<CodexStorage>("/codex/storage");
  /** The site's Codexes (several Codexes in one site; outside a site, this server's own). */
  siteCodexes = () => this.rest.get<SiteCodexes>("/codex/site");
}
