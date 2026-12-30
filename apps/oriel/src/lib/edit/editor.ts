// Content editing actions with undo: every edit goes to the server, which answers with the
// ops (or documents) that undo it; this builds the undo entries from those answers.

import type {
  DeletedDocuments,
  DocumentRevision,
  PlaylistEditResult,
  PlaylistOp,
  PlaylistPurpose,
  Presentation,
  PresentationEditResult,
  PresentationOp,
  RestoreTrash,
  TrashRestored,
} from "$protocol";
import type { DeleteParams, RestClient } from "@vesper/client";
import type { PlaylistSettings } from "../playlistDates";
import { movedCount, putBackLine } from "../deletes";
import { uuid } from "./ids";
import { UndoStack, type UndoEntry } from "./undo";

export class Editor {
  readonly clientId = uuid();
  readonly undo = new UndoStack();
  /** Says a line to the operator (an Undo that put back fewer than were moved). */
  notice: (text: string) => void = () => {};

  constructor(private readonly rest: RestClient) {
    rest.clientId = this.clientId;
  }

  // ---- op-based documents --------------------------------------------------------------------

  private presentationEntry(id: string, label: string, ops: PresentationOp[], mergeKey?: string): UndoEntry {
    return {
      label,
      mergeKey,
      run: async () => {
        const r = await this.rest.editPresentation(id, { ops, clientId: this.clientId });
        return this.presentationEntry(id, label, r.inverse);
      },
    };
  }

  private playlistEntry(id: string, label: string, ops: PlaylistOp[]): UndoEntry {
    return {
      label,
      run: async () => {
        const r = await this.rest.editPlaylist(id, { ops, clientId: this.clientId });
        return this.playlistEntry(id, label, r.inverse);
      },
    };
  }

  /** Records an edit already applied (the Reflow queue sends its own). */
  recordPresentation(id: string, label: string, r: PresentationEditResult, mergeKey?: string): void {
    if (r.inverse.length) this.undo.push(this.presentationEntry(id, label, r.inverse, mergeKey));
  }

  async editPresentation(id: string, label: string, ops: PresentationOp[]): Promise<PresentationEditResult> {
    const r = await this.rest.editPresentation(id, { ops, clientId: this.clientId });
    this.recordPresentation(id, label, r);
    return r;
  }

  async editPlaylist(id: string, label: string, ops: PlaylistOp[]): Promise<PlaylistEditResult> {
    const r = await this.rest.editPlaylist(id, { ops, clientId: this.clientId });
    if (r.inverse.length) this.undo.push(this.playlistEntry(id, label, r.inverse));
    return r;
  }

  // ---- whole documents -------------------------------------------------------------------------

  /** An entry that deletes a document; its reverse recreates what the delete returned. */
  private deleteEntry(label: string, del: () => Promise<DeletedDocuments>, create: (doc: unknown) => Promise<unknown>): UndoEntry {
    return {
      label,
      run: async () => {
        const d = await del();
        return this.recreateEntry(label, d.documents, del, create);
      },
    };
  }

  private recreateEntry(
    label: string,
    docs: unknown[],
    del: () => Promise<DeletedDocuments>,
    create: (doc: unknown) => Promise<unknown>,
  ): UndoEntry {
    return {
      label,
      run: async () => {
        for (const d of docs) await create(d);
        return this.deleteEntry(label, del, create);
      },
    };
  }

  // ---- deletes that moved contents ("Undo of a delete that moved contents") ------------------

  /** The trash entry back, and what the delete moved out of the folder or bin with it. */
  private restoreTrash(entry: string, body: RestoreTrash): Promise<TrashRestored> {
    return this.rest.request<TrashRestored>("POST", `/codex/trash/${encodeURIComponent(entry)}/restore`, body);
  }

  /** The undo of a delete as its answer allows: a delete that moved contents and has a trash
   * entry restores that entry with the contents put back (saying so when fewer went back than
   * moved); a bin folder whose bins went up a level moves each bin back; else `fallback` (a
   * plain delete: the documents recreated). Redo deletes the same way again. `after` runs after
   * each step (a list to read again). */
  private afterDelete(label: string, d: DeletedDocuments, del: () => Promise<DeletedDocuments>, fallback: ((d: DeletedDocuments) => UndoEntry) | null, after: () => void = () => {}): UndoEntry | null {
    const redo = (): UndoEntry => ({
      label,
      run: async () => {
        const again = await del();
        after();
        return this.afterDelete(label, again, del, fallback, after);
      },
    });
    const moved = movedCount(d.moved).n > 0;
    if (d.trashEntry && (moved || !fallback)) {
      const entry = d.trashEntry;
      return {
        label,
        run: async () => {
          const r = await this.restoreTrash(entry, moved ? { putBack: true } : {});
          after();
          const line = putBackLine(d.moved, r.putBack);
          if (line) this.notice(line);
          return redo();
        },
      };
    }
    if (d.moved?.bins.length) {
      const bins = d.moved.bins;
      return {
        label,
        run: async () => {
          for (const b of bins) await this.rest.updateMediaBin(b.id, { folder: b.from });
          after();
          return redo();
        },
      };
    }
    return fallback?.(d) ?? null;
  }

  /** Records a media bin's or bin folder's delete already made (`d`: its answer; `del` makes it
   * again for Redo): its Undo puts the bin back from the trash with any items it moved, or a
   * folder's bins back into it. Nothing is recorded when the answer allows no Undo. */
  recordBinDelete(label: string, d: DeletedDocuments, del: () => Promise<DeletedDocuments>, after: () => void): void {
    const e = this.afterDelete(label, d, del, null, after);
    if (e) this.undo.push(e);
  }

  private libraryOps(id: string) {
    return {
      del: () => this.rest.deleteLibrary(id),
      create: (doc: unknown) => this.rest.createLibrary({ document: doc as never }),
    };
  }

  private presentationOps(id: string) {
    return {
      del: () => this.rest.deletePresentation(id),
      create: (doc: unknown) => this.rest.createPresentation({ document: doc as never }),
    };
  }

  private playlistOps(id: string, q: DeleteParams = {}) {
    return {
      del: () => this.rest.deletePlaylist(id, q),
      create: (doc: unknown) => this.rest.createPlaylist({ document: doc as never }),
    };
  }

  async createLibrary(name: string): Promise<DocumentRevision> {
    const r = await this.rest.createLibrary({ name });
    const o = this.libraryOps(r.id);
    this.undo.push(this.deleteEntry("New Library", o.del, o.create));
    return r;
  }

  async renameLibrary(id: string, from: string, to: string): Promise<void> {
    await this.rest.renameLibrary(id, to);
    this.undo.push(this.renameEntry("Rename", (n) => this.rest.renameLibrary(id, n), from, to));
  }

  async deleteLibrary(id: string): Promise<void> {
    const o = this.libraryOps(id);
    const d = await o.del();
    this.undo.push(this.recreateEntry("Delete Library", d.documents, o.del, o.create));
  }

  async createPresentation(name: string, library: string | null): Promise<DocumentRevision> {
    const r = await this.rest.createPresentation({ name, ...(library ? { library } : {}) });
    const o = this.presentationOps(r.id);
    this.undo.push(this.deleteEntry("New Presentation", o.del, o.create));
    return r;
  }

  /** A whole new presentation (a ChordPro import), in `library`; undo deletes it. */
  async importPresentation(doc: Presentation, library: string | null): Promise<DocumentRevision> {
    const r = await this.rest.createPresentation({ document: { ...doc, ...(library ? { library } : {}) } });
    const o = this.presentationOps(r.id);
    this.undo.push(this.deleteEntry("Import Song", o.del, o.create));
    return r;
  }

  async duplicatePresentation(id: string): Promise<DocumentRevision> {
    const r = await this.rest.duplicatePresentation(id);
    const o = this.presentationOps(r.id);
    this.undo.push(this.deleteEntry("Duplicate", o.del, o.create));
    return r;
  }

  async renamePresentation(id: string, name: string): Promise<void> {
    await this.editPresentation(id, "Rename", [{ type: "setPresentation", name }]);
  }

  async movePresentation(id: string, from: string | null, to: string): Promise<void> {
    await this.rest.movePresentation(id, to);
    if (from) this.undo.push(this.renameEntry("Move to Library", (lib) => this.rest.movePresentation(id, lib), from, to));
  }

  async deletePresentation(id: string): Promise<void> {
    const o = this.presentationOps(id);
    const d = await o.del();
    this.undo.push(this.recreateEntry("Delete Presentation", d.documents, o.del, o.create));
  }

  async createPlaylist(name: string, folder: boolean, parent: string | null, purpose?: PlaylistPurpose): Promise<DocumentRevision> {
    const r = await this.rest.createPlaylist({
      name,
      kind: folder ? "folder" : "playlist",
      ...(parent ? { parent } : {}),
      ...(purpose && !folder ? { purpose } : {}),
    });
    const o = this.playlistOps(r.id);
    this.undo.push(this.deleteEntry(folder ? "New Folder" : "New Playlist", o.del, o.create));
    return r;
  }

  async renamePlaylist(id: string, from: string, to: string): Promise<void> {
    await this.rest.updatePlaylist(id, { name: to });
    this.undo.push(this.renameEntry("Rename", (n) => this.rest.updatePlaylist(id, { name: n }), from, to));
  }

  /** A playlist's date and the servers that keep it (`from`: as they were, for undo). */
  async setPlaylistSettings(id: string, from: PlaylistSettings, to: PlaylistSettings): Promise<void> {
    await this.rest.updatePlaylist(id, to);
    this.undo.push(this.playlistSettingsEntry(id, from, to));
  }

  private playlistSettingsEntry(id: string, from: PlaylistSettings, to: PlaylistSettings): UndoEntry {
    return {
      label: "Date and Downloads",
      run: async () => {
        await this.rest.updatePlaylist(id, from);
        return this.playlistSettingsEntry(id, to, from);
      },
    };
  }

  async duplicatePlaylist(id: string): Promise<DocumentRevision> {
    const r = await this.rest.duplicatePlaylist(id);
    const o = this.playlistOps(r.id);
    this.undo.push(this.deleteEntry("Duplicate", o.del, o.create));
    return r;
  }

  /** `q`: for a folder with contents, what happens to them (an undo brings the
   * folder back with the contents moved up or elsewhere that are still where they went). */
  async deletePlaylist(id: string, folder: boolean, q: DeleteParams = {}): Promise<void> {
    const o = this.playlistOps(id, q);
    const label = folder ? "Delete Folder" : "Delete Playlist";
    const d = await o.del();
    const e = this.afterDelete(label, d, o.del, (x) => this.recreateEntry(label, x.documents, o.del, o.create));
    if (e) this.undo.push(e);
  }

  private renameEntry(label: string, set: (name: string) => Promise<unknown>, from: string, to: string): UndoEntry {
    return {
      label,
      run: async () => {
        await set(from);
        return this.renameEntry(label, set, to, from);
      },
    };
  }
}
