// Typed REST client for sharing media between campuses (crates/protocol/README.md, "Campuses"):
// the Codex box's sharing settings and status, attaching a collection another campus shares,
// whether a playlist's media are on each box ("media ready") and "Fetch now". Plain TypeScript
// over a RestClient, unit tested.

import type { AttachSharedSet, FetchMedia, FetchStarted, LibrarySharing, LibrarySharingSettings, MediaReadiness } from "$protocol";
import type { RestClient } from "@vesper/client";

export class CampusesClient {
  constructor(readonly rest: RestClient) {}

  /** The settings and how sharing stands (admins; on a show box: `409 codexElsewhere`). */
  sharing = () => this.rest.get<LibrarySharing>("/codex/library/sharing");
  /** Saves the settings (admins): the status then. */
  setSharing = (s: LibrarySharingSettings) => this.rest.request<LibrarySharing>("PUT", "/codex/library/sharing", s);
  /** Takes a collection another campus shares into a new collection (no `collection`) or an existing one (admins). */
  attach = (body: AttachSharedSet) => this.rest.request<LibrarySharing>("POST", "/codex/library/sharing/attach", body);
  /** Whether a playlist's (or a collection's) media are on each box. */
  ready = (q: { playlist: string } | { collection: string }) => this.rest.get<MediaReadiness>("/codex/library/ready", q);
  /** Copies a playlist's, a collection's or the given items' media to every box now (in the background). */
  fetchNow = (body: FetchMedia) => this.rest.request<FetchStarted>("POST", "/codex/library/fetch", body);
}
