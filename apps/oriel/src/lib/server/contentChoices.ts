// Typed REST client for content choices between campuses and a delete's scope
// (crates/protocol/README.md, "Campuses" and "A delete's scope"): the documents waiting for a
// person's choice, the choice itself, and which collections are synced with which campuses.

import type { ChooseContent, CollectionSync, ContentChoices, DocumentKind } from "$protocol";
import type { RestClient } from "@vesper/client";

const enc = encodeURIComponent;

export class ContentChoicesClient {
  constructor(readonly rest: RestClient) {}

  /** The documents waiting for a choice, and those held (a newer Vesper's), per collection. */
  choices = () => this.rest.get<ContentChoices>("/codex/content/choices");
  /** Takes their version or keeps mine: what is left to choose. */
  choose = (kind: DocumentKind, id: string, body: ChooseContent) =>
    this.rest.request<ContentChoices>("POST", `/codex/documents/${enc(kind)}/${enc(id)}/choose`, body);
  /** Whether each collection's content is synced with another campus, and with which. */
  synced = () => this.rest.get<CollectionSync[]>("/codex/content/synced");
}
