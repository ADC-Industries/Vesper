// Typed REST client for looking after the Codex (crates/protocol/README.md, "Codex"): its
// collections renamed, deleted and restored, which Codex each Vesper box shows and whose media
// the site offers over its link. For the site's admins.

import type { BoxCodex, CollectionSummary, DeletedCollection, LinkLibrary, UpdateCollection } from "$protocol";
import { CodexCollections } from "@vesper/client/site";

const enc = encodeURIComponent;

export class CodexAdmin extends CodexCollections {
  collection = (id: string) => this.rest.get<CollectionSummary>(`/codex/collections/${enc(id)}`);
  updateCollection = (id: string, body: UpdateCollection, revision: string) =>
    this.rest.request<CollectionSummary>("PUT", `/codex/collections/${enc(id)}`, body, undefined, { ifMatch: revision });
  /** Into the collection trash (not the one this box shows: `409`). */
  deleteCollection = (id: string, revision: string) => this.rest.request<void>("DELETE", `/codex/collections/${enc(id)}`, undefined, undefined, { ifMatch: revision });
  /** Deleted collections, newest first. */
  collectionTrash = () => this.rest.get<DeletedCollection[]>("/codex/collection-trash");
  restoreCollection = (id: string) => this.rest.request<CollectionSummary>("POST", `/codex/collection-trash/${enc(id)}/restore`);
  /** Deletes a collection in the collection trash for good. */
  purgeCollection = (id: string, revision?: string) =>
    this.rest.request<void>("DELETE", `/codex/collection-trash/${enc(id)}`, undefined, undefined, { ifMatch: revision ?? null });
  /** The site's Vesper boxes and the Codex each shows (on the site's server). */
  boxCodexes = () => this.rest.get<BoxCodex[]>("/codex/box-codex");
  /** Sets the Codex a box shows (the site's admin, on the site's server). */
  setBoxCodex = (fingerprint: string, codex: string) => this.rest.request<BoxCodex[]>("PUT", `/codex/box-codex/${enc(fingerprint)}`, { codex });
  /** Whose media library the site offers over its link, and what it can be (on the site's server). */
  linkLibrary = () => this.rest.get<LinkLibrary>("/codex/link-library");
  /** Sets it (`null`: the default; the site's admin, on the site's server). */
  setLinkLibrary = (serverId: string | null) => this.rest.request<LinkLibrary>("PUT", "/codex/link-library", { serverId });
}
