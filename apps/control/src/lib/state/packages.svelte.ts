// Vesper packages in Oriel (Oriel menu): Export ▸ Back Up Codex… (the collection this box
// shows, with its media), File / Export ▸ Package Playlist… (the open playlist with what it
// uses), Import ▸ Codex Export File… (either kind: checked and previewed, then imported into a
// new collection or an existing one). Everything runs on the Codex box (a show box's side link).
// Also the version history dialog (a presentation's earlier versions).

import type { CollectionSummary, DocumentKind, DocumentVersions, PackageImported, PackageInfo, PackagePreview, PackageSettings } from "$protocol";
import { CodexBoxError } from "../server/codexBox";
import { ApiRequestError } from "../server/rest";
import { PackagesClient, packageProblem, packageRefusal } from "../server/packages";
import { applyChoices, collisionState, settled, type CollisionState } from "../server/collisions";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { sitePage, siteState } from "./site.svelte";

export type PackageMode = { kind: "collection" } | { kind: "playlist"; playlist: string; name: string } | { kind: "import" };

/** The value of the import's target choice that means "a new collection". */
export const NEW_COLLECTION = "";

function failed(e: unknown): string | null {
  // (A side-link problem is shown by the side link itself.)
  return e instanceof CodexBoxError && e.reason !== "unknown" ? null : errorText(e);
}

class Packages {
  mode = $state.raw<PackageMode | null>(null);
  busy = $state(false);
  problem = $state<string | null>(null);
  /** A made package (export). */
  info = $state.raw<PackageInfo | null>(null);
  /** Its download URL. */
  url = $state<string | null>(null);
  /** Import: the chosen file, its preview, where it goes, the result. */
  file = $state.raw<File | null>(null);
  preview = $state.raw<PackagePreview | null>(null);
  collections = $state.raw<CollectionSummary[]>([]);
  target = $state<string>(NEW_COLLECTION);
  name = $state("");
  /** The collision choices for the preview's conflicts and same-name documents. */
  collisions = $state.raw<CollisionState | null>(null);
  result = $state.raw<PackageImported | null>(null);
  /** Who may back up a collection and import packages, as last read for this connection
   *  (null: not read, or kept on the Codex box of a show box). */
  private st = $state.raw<{ conn: unknown; v: PackageSettings | null }>({ conn: null, v: null });
  /** Counts the dialog's openings, closings and chosen files: an upload that answers after
   *  another one began (or the dialog went) is dropped, not shown. */
  private gen = 0;

  constructor() {
    // Esc and a disconnect close the dialogs without Close: the upload goes too.
    shell.onDialogsClosed(() => {
      if (this.mode) this.discard();
    });
  }

  get rules(): PackageSettings | null {
    return this.st.conn === session.conn ? this.st.v : null;
  }

  /** Why this user may not back up / import (menu items, the dialog), or null. */
  refusal(what: "backup" | "import"): string | null {
    return packageRefusal(what, this.rules, sitePage.status?.you.role);
  }

  /** Reads the rules (quietly: a show box answers `codexElsewhere`, the rules stay unknown) and
   *  this user's role. */
  async loadRules() {
    const conn = session.conn;
    if (!conn) return;
    void sitePage.loadStatus();
    try {
      const v = await new PackagesClient(conn.rest).packageSettings();
      if (session.conn === conn) this.st = { conn, v };
    } catch {
      if (session.conn === conn) this.st = { conn, v: null };
    }
  }

  /** Settings ▸ Backup & import saved them. */
  rulesSaved(v: PackageSettings) {
    this.st = { conn: session.conn, v };
  }

  private reset() {
    this.busy = false;
    this.problem = null;
    this.info = null;
    this.url = null;
    this.file = null;
    this.preview = null;
    this.target = NEW_COLLECTION;
    this.name = "";
    this.collisions = null;
    this.result = null;
  }

  /** Export ▸ Back Up Codex…: the collection this box shows. */
  openCollection() {
    if (!shell.closeDialogs()) return;
    this.reset();
    this.mode = { kind: "collection" };
    shell.showPackages = true;
    void this.loadRules();
  }

  /** File / Export ▸ Package Playlist…: the open playlist (else the first). */
  openPlaylist() {
    if (!shell.closeDialogs()) return;
    this.reset();
    shell.showPackages = true;
    const id = session.playlistId;
    const node = id ? findNode(session.playlistTree, id) : null;
    if (!id || !node) {
      this.mode = { kind: "playlist", playlist: "", name: "" };
      this.problem = "Open a playlist first: the package holds the open playlist.";
      return;
    }
    this.mode = { kind: "playlist", playlist: id, name: node.name };
  }

  /** Import ▸ Codex Export File…. */
  openImport() {
    if (!shell.closeDialogs()) return;
    this.reset();
    this.mode = { kind: "import" };
    shell.showPackages = true;
    void this.loadRules();
  }

  close() {
    this.discard();
    shell.showPackages = false;
  }

  /** The dialog goes: an upload not applied is dropped on the server (one still being sent
   *  is dropped when it answers). */
  private discard() {
    this.gen++;
    const p = this.preview;
    if (p && !this.result) this.drop(p.id);
    this.preview = null;
    this.mode = null;
  }

  private drop(id: string) {
    void libraryPage.onCodexBox((rest) => new PackagesClient(rest).drop(id)).catch(() => {});
  }

  /**
   * Runs a role-gated request (backing up, importing); on 403 asks to unlock admin (the site's admin password) or a
   * sign-in, as the site's admin actions do, and runs it again.
   */
  private async gated<T>(fn: () => Promise<T>): Promise<T> {
    for (let attempt = 0; ; attempt++) {
      try {
        return await fn();
      } catch (e) {
        if (e instanceof ApiRequestError && e.status === 403 && attempt < 2 && (await sitePage.unlockFor(e))) continue;
        throw e;
      }
    }
  }

  /** Before a large upload: on a site with an admin password or user accounts where this user's role isn't
   *  known (locked, not signed in), the unlock or sign-in is asked first, not after the whole
   *  file was sent. False: not unlocked. */
  private async unlockedFirst(): Promise<boolean> {
    const you = sitePage.status?.you;
    if (!you || you.role || (you.access !== "operatorPcs" && you.access !== "users")) return true;
    return sitePage.unlockFor();
  }

  /** Makes the package; its download link follows. */
  async make() {
    const m = this.mode;
    if (!m || m.kind === "import" || this.busy) return;
    if (m.kind === "playlist" && !m.playlist) return;
    this.busy = true;
    this.problem = null;
    try {
      const collection = siteState.codex?.collection ?? null;
      const [info, url] = await this.gated(() =>
        libraryPage.onCodexBox(async (rest) => {
          const c = new PackagesClient(rest);
          const i = await c.create({ ...(collection ? { collection } : {}), ...(m.kind === "playlist" ? { playlist: m.playlist } : {}) });
          return [i, c.fileUrl(i.id)] as const;
        }),
      );
      this.info = info;
      this.url = url;
    } catch (e) {
      this.problem = failed(e);
    } finally {
      this.busy = false;
    }
  }

  /** Import: a file chosen; sent at once (the server checks it and answers the preview). */
  async choose(file: File | null) {
    // A file chosen before: its upload goes (and one still being sent, when it answers).
    const gen = ++this.gen;
    const before = this.preview;
    if (before && !this.result) this.drop(before.id);
    this.file = file;
    this.preview = null;
    this.result = null;
    this.problem = file ? packageProblem(file.name, file.size) : null;
    if (!file || this.problem) return;
    this.busy = true;
    try {
      if (!(await this.unlockedFirst())) {
        if (gen === this.gen) this.problem = "Unlock admin or sign in first: importing needs a site role.";
        return;
      }
      if (gen !== this.gen) return;
      const [preview, collections] = await this.gated(() =>
        libraryPage.onCodexBox(async (rest, auth) => {
          const c = new PackagesClient(rest);
          const p = await c.upload(file, auth);
          return [p, await rest.get<CollectionSummary[]>("/codex/collections")] as const;
        }),
      );
      if (gen !== this.gen) {
        this.drop(preview.id);
        return;
      }
      this.collections = collections;
      this.preview = preview;
      this.collisions = collisionState(preview.items);
      this.target = preview.sameCollection ?? NEW_COLLECTION;
      this.name = preview.manifest.kind === "playlist" ? (preview.manifest.playlistName ?? "") : preview.manifest.source.name;
      if (this.target) await this.compare();
    } catch (e) {
      if (gen === this.gen) this.problem = failed(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  /** The preview again against the chosen collection. */
  async compare() {
    const p = this.preview;
    if (!p) return;
    try {
      const target = this.target || null;
      const next = await libraryPage.onCodexBox((rest) => new PackagesClient(rest).preview(p.id, target));
      if (this.preview?.id === p.id) {
        this.preview = next;
        this.collisions = collisionState(next.items);
      }
    } catch (e) {
      this.problem = failed(e);
    }
  }

  /** Every conflict was answered (Import may go). */
  get ready(): boolean {
    return !!this.preview && (!this.target || !this.collisions || settled(this.collisions));
  }

  async apply() {
    const p = this.preview;
    if (!p || this.busy || !this.ready) return;
    this.busy = true;
    this.problem = null;
    try {
      const choices = this.target && this.collisions ? applyChoices(this.collisions) : {};
      const body = this.target ? { collection: this.target, ...choices } : { name: this.name.trim() || undefined };
      this.result = await this.gated(() => libraryPage.onCodexBox((rest) => new PackagesClient(rest).apply(p.id, body)));
    } catch (e) {
      this.problem = failed(e);
    } finally {
      this.busy = false;
    }
  }
}

interface TreeNode {
  id: string;
  name: string;
  children?: TreeNode[];
}

function findNode(tree: readonly TreeNode[], id: string): TreeNode | null {
  for (const n of tree) {
    if (n.id === id) return n;
    const c = n.children ? findNode(n.children, id) : null;
    if (c) return c;
  }
  return null;
}

export const packages = new Packages();

/** The version history dialog: a presentation's (or playlist's) earlier versions. */
class VersionHistory {
  target = $state.raw<{ kind: DocumentKind; id: string; name: string } | null>(null);
  list = $state.raw<DocumentVersions | null>(null);
  busy = $state(false);
  problem = $state<string | null>(null);
  /** The version just restored. */
  restored = $state<string | null>(null);

  async open(kind: DocumentKind, id: string, name: string) {
    if (!shell.closeDialogs()) return;
    this.target = { kind, id, name };
    shell.showVersions = true;
    this.list = null;
    this.problem = null;
    this.restored = null;
    await this.load();
  }

  close() {
    this.target = null;
    shell.showVersions = false;
  }

  async load() {
    const t = this.target;
    const conn = session.conn;
    if (!t || !conn) return;
    // Only the answer for the history still shown counts (another one may have been opened
    // meanwhile, answered first).
    const current = () => this.target === t && session.conn === conn;
    try {
      // Forwarded to the Codex by a show box: the main connection.
      const list = await new PackagesClient(conn.rest).versions(t.kind, t.id);
      if (current()) this.list = list;
    } catch (e) {
      if (current()) this.problem = errorText(e);
    }
  }

  async restore(version: string) {
    const t = this.target;
    const conn = session.conn;
    if (!t || !conn || this.busy) return;
    this.busy = true;
    this.problem = null;
    try {
      await new PackagesClient(conn.rest).restore(t.kind, t.id, version);
      this.restored = version;
      await this.load();
    } catch (e) {
      this.problem = errorText(e);
    } finally {
      this.busy = false;
    }
  }
}

export const versionHistory = new VersionHistory();
