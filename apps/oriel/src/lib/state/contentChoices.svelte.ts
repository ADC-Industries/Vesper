// Content choices between campuses (crates/protocol/README.md, "Campuses"): the documents
// waiting for a person's choice between this campus's version and another campus's, and those
// held (a newer Vesper's), loaded per connection and again on `codexChanged {parts: ["choices"]}`;
// which collections are synced, for a delete's scope question. The lists badge what waits; a
// click on the badge, or opening one by hand the first time, shows the choice dialog (never live
// following or a slide click: the dialog would take the show keys mid-service).

import type { ChoiceReplaced, ChoiceTake, CollectionSync, ContentChoices } from "$protocol";
import { errorText } from "@vesper/client";
import { choiceIndex, syncedCampuses, type ChoiceEntry } from "../contentChoices";
import { ContentChoicesClient } from "../server/contentChoices";
import { PackagesClient } from "../server/packages";
import { changes } from "./events";
import { session } from "./session.svelte";
import { siteState } from "./site.svelte";

type Conn = typeof session.conn;

/** The dialog: the document shown, and once their copy is loaded, what Undo puts back. */
export interface ChoiceDialog {
  id: string;
  entry: ChoiceEntry;
  /** Set after "Load their copy"; `undo`: the history version that holds this campus's version
   * (`ContentChoices.replaced`), which Undo restores; absent: no Undo. */
  loaded?: { name: string; undo?: ChoiceReplaced };
}

class ContentChoicesState {
  private st = $state.raw<{ conn: Conn; choices: ContentChoices | null; synced: CollectionSync[] }>({ conn: null, choices: null, synced: [] });
  private index = $derived(choiceIndex(this.st.conn === session.conn ? this.st.choices : null));
  /** Documents whose dialog opened by itself already (opening it again doesn't ask again). */
  private asked = new Set<string>();
  dialog = $state.raw<ChoiceDialog | null>(null);
  busy = $state(false);
  error = $state<string | null>(null);

  private client(): ContentChoicesClient | null {
    const conn = session.conn;
    return conn && siteState.has("codex") ? new ContentChoicesClient(conn.rest) : null;
  }

  /** What waits for a choice, or is held, about document `id` (null: nothing). */
  of(id: string): ChoiceEntry | null {
    return this.index.get(id) ?? null;
  }

  /** How many documents wait or are held. */
  get count(): number {
    return this.index.size;
  }

  /** The campuses `collection` (default: the one this server shows) is synced to; null when
   * it isn't synced (a delete then asks as always). */
  syncedTo(collection?: string | null): string[] | null {
    const list = this.st.conn === session.conn ? this.st.synced : [];
    return syncedCampuses(list, collection ?? siteState.codex?.collection);
  }

  /** As `syncedTo`, for its playlists and playlist folders (their own set and switch). */
  playlistsSyncedTo(collection?: string | null): string[] | null {
    const list = this.st.conn === session.conn ? this.st.synced : [];
    return syncedCampuses(list, collection ?? siteState.codex?.collection, "playlists");
  }

  /** Called once per connection: loads, and follows `codexChanged`. */
  attach(): () => void {
    this.asked.clear();
    this.dialog = null;
    void this.loadChoices();
    void this.loadSynced();
    const offCodex = changes.on("codexChanged", (e) => {
      if (e.parts.includes("choices")) void this.loadChoices();
      if (e.parts.includes("collections") || e.parts.includes("status")) void this.loadSynced();
    });
    const offSynced = session.conn?.onSynced((reconnect) => {
      if (!reconnect) return;
      void this.loadChoices();
      void this.loadSynced();
    });
    return () => {
      offCodex();
      offSynced?.();
    };
  }

  async loadChoices(): Promise<void> {
    const conn = session.conn;
    const c = this.client();
    if (!c) return;
    try {
      const choices = await c.choices();
      if (session.conn === conn) this.st = { ...this.st, conn, choices };
    } catch {
      /* an older server, or the Codex away: no badges */
    }
  }

  async loadSynced(): Promise<void> {
    const conn = session.conn;
    const c = this.client();
    if (!c) return;
    try {
      const synced = await c.synced();
      if (session.conn === conn) this.st = { ...this.st, conn, synced };
    } catch {
      /* not synced as far as we know: deletes ask as always */
    }
  }

  /** Shows the dialog for `id` (a badge's click). False when nothing waits. */
  show(id: string): boolean {
    const entry = this.of(id);
    if (!entry) return false;
    this.error = null;
    this.asked.add(id);
    this.dialog = { id, entry };
    return true;
  }

  /** Opening a document: the dialog, the first time it is opened while it waits. */
  opened(id: string): void {
    if (!this.asked.has(id)) this.show(id);
  }

  close(): void {
    this.dialog = null;
    this.error = null;
  }

  /** "Load their copy" / "Keep mine (overwrite)". */
  async choose(take: ChoiceTake): Promise<void> {
    const d = this.dialog;
    const c = this.client();
    if (!d || d.entry.type !== "choice" || !c) return;
    const { kind, id } = d.entry.choice;
    this.busy = true;
    this.error = null;
    try {
      const choices = await c.choose(kind, id, { take, collection: d.entry.collection });
      this.st = { ...this.st, conn: session.conn, choices };
      if (take === "theirs") {
        const name = d.entry.choice.theirs?.name ?? d.entry.choice.mine?.name ?? "it";
        this.dialog = { ...d, loaded: { name, ...(choices.replaced ? { undo: choices.replaced } : {}) } };
      } else {
        this.dialog = null;
        session.conn?.pushNotice("info", `Kept your version of “${d.entry.choice.mine?.name ?? "it"}”.`, `choice:${id}`);
      }
    } catch (e) {
      this.error = errorText(e);
    } finally {
      this.busy = false;
    }
  }

  /** After "Load their copy": puts this campus's version back, the exact history version the
   * server kept it as before reading theirs in (`replaced`). */
  async undoLoad(): Promise<void> {
    const d = this.dialog;
    const conn = session.conn;
    const r = d?.loaded?.undo;
    if (!d || !r || d.entry.type !== "choice" || !conn) return;
    this.busy = true;
    this.error = null;
    try {
      await new PackagesClient(conn.rest).restore(r.kind, r.id, r.version);
      this.dialog = null;
      conn.pushNotice("info", `Put your version of “${d.entry.choice.mine?.name ?? d.loaded!.name}” back.`, `choice:${r.id}`);
    } catch (e) {
      this.error = `Could not put your version back: ${errorText(e)}`;
    } finally {
      this.busy = false;
    }
  }
}

export const contentChoices = new ContentChoicesState();
