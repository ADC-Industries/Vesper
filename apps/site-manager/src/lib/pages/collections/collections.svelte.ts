// The Codex's collections (Svelte 5 runes): the list and the collection trash, read while a page
// shows them, and what admins do to them: make, rename, describe, colour, delete (into the
// trash), restore, delete for good. A 403 asks to unlock admin or sign in; on a show box the
// changes go to the Codex box (once agreed). Which collection a Vesper shows is picked in Vesper
// Oriel's Library.

import type { CollectionSummary, Color, DeletedCollection } from "$protocol";
import { errorText } from "@vesper/client";
import { CodexAdmin } from "../../site/codexAdmin";
import type { SitePageState } from "../../site/sitePage.svelte";

export class CollectionsState {
  list = $state.raw<CollectionSummary[]>([]);
  trash = $state.raw<DeletedCollection[]>([]);
  loaded = $state(false);
  problem = $state<string | null>(null);
  busy = $state(false);
  /** The one shown on the right: a collection's id, or `trash:<id>`. */
  selected = $state<string | null>(null);

  constructor(private readonly site: SitePageState) {}

  reset() {
    this.list = [];
    this.trash = [];
    this.loaded = false;
    this.problem = null;
    this.selected = null;
  }

  get current(): CollectionSummary | null {
    return this.list.find((c) => c.collection.id === this.selected) ?? null;
  }
  get currentDeleted(): DeletedCollection | null {
    return this.trash.find((d) => `trash:${d.collection.id}` === this.selected) ?? null;
  }

  nameOf(id: string): string | null {
    const c = this.list.find((x) => x.collection.id === id);
    return c ? (c.collection.name ?? "Untitled") : null;
  }

  async load() {
    const rest = this.site.rest();
    if (!rest || !this.site.has("codex")) return;
    const c = new CodexAdmin(rest);
    try {
      const [list, trash] = await Promise.all([c.collections(), c.collectionTrash()]);
      if (this.site.rest() !== rest) return;
      this.list = list;
      this.trash = trash;
      this.problem = null;
    } catch (e) {
      if (this.site.rest() === rest) this.problem = errorText(e);
    } finally {
      if (this.site.rest() === rest) this.loaded = true;
    }
  }

  /** Runs an admin action on the Codex (its box's, on a show box), then reads the lists again. */
  private async run<T>(what: string, fn: (c: CodexAdmin) => Promise<T>): Promise<T | undefined> {
    this.busy = true;
    try {
      const v = await this.site.admin(what, () => this.site.codexBox((_, rest) => fn(new CodexAdmin(rest))));
      await Promise.all([this.load(), this.site.loadStorage()]);
      return v;
    } finally {
      this.busy = false;
    }
  }

  async create() {
    const name = (await this.site.askText("New collection", "", "Create", "Name"))?.trim();
    if (!name) return;
    const c = await this.run(`Making “${name}”`, (x) => x.createCollection({ name }));
    if (c) this.selected = c.collection.id;
  }

  private edits: Promise<unknown> = Promise.resolve();

  /** Changes a collection's name, description or colour; false when it failed. One after the
   *  other, each with the revision the one before left (a rename, then a colour clicked at once,
   *  would otherwise send the same, stale, revision twice). */
  update(c: CollectionSummary, patch: { name?: string; description?: string | null; color?: Color | null }, what: string): Promise<boolean> {
    const job = this.edits.then(async () => {
      const now = this.list.find((x) => x.collection.id === c.collection.id) ?? c;
      return (await this.run(what, (x) => x.updateCollection(c.collection.id, patch, now.revision))) !== undefined;
    });
    this.edits = job.catch(() => {});
    return job;
  }

  /** Into the collection trash, once confirmed (never the one this server shows). */
  async remove(c: CollectionSummary) {
    const name = c.collection.name ?? "this collection";
    if (c.active) return;
    const ok = await this.site.confirm(
      `Delete ${name}`,
      `${name} goes to the collection trash with its songs, media links and playlists. It stays there until an admin restores it or deletes it for good.`,
      "Move to collection trash",
    );
    if (!ok) return;
    if (await this.run(`Deleting ${name}`, (x) => x.deleteCollection(c.collection.id, c.revision).then(() => true))) this.selected = `trash:${c.collection.id}`;
  }

  async restore(d: DeletedCollection) {
    const name = d.collection.name ?? "the collection";
    const c = await this.run(`Restoring ${name}`, (x) => x.restoreCollection(d.collection.id));
    if (!c) return;
    this.site.notice("info", `${name} is back.`, `collection:${d.collection.id}`);
    this.selected = c.collection.id;
  }

  /** For good, after two confirmations, the second naming it. */
  async purge(d: DeletedCollection) {
    const name = d.collection.name ?? "Untitled";
    if (!(await this.site.confirm("Delete for good", `Delete ${name} for good? Its documents, its change log and its deleted items go. This can't be undone.`, "Continue"))) return;
    const songs = d.counts.presentations === 1 ? "1 song" : `${d.counts.presentations} songs`;
    const sure = await this.site.confirm(
      `Delete “${name}” for good`,
      `Last check: “${name}” and its ${songs} will be gone for good. Media files stay in the media library.`,
      `Delete “${name}” for good`,
    );
    if (!sure) return;
    if (await this.run(`Deleting ${name} for good`, (x) => x.purgeCollection(d.collection.id, d.revision).then(() => true))) {
      this.site.notice("info", `${name} was deleted for good.`, `collection:${d.collection.id}`);
      this.selected = null;
    }
  }
}
