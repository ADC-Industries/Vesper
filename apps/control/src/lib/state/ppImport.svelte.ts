// Import ▸ ProPresenter Library… (desktop only; server/ppImport for the logic, the shell's
// `ppimport` reads the library): the ProPresenter data folder (Documents/ProPresenter when it is
// there), read on this computer; the Codex (a card for the Vesper Oriel is connected to and
// one per other Vesper it holds a key for, as Send to's) and its collection (or a new one,
// named after the library); the items by section, ticked by default (the configuration only
// on the first import into that collection); then the package made here with the media the
// items use (the files the Codex has already left out), sent, previewed there, each conflict
// asked (Skip all, Replace all), applied; the report with Save report…. Progress and Cancel
// throughout.

import type { CollectionSummary, ImportSources, PackageImported, PackagePreview, ServerInfo } from "$protocol";
import { groupServers, type ListedServer } from "../connectList";
import { applyChoices, collisionState, settled, type CollisionState } from "../server/collisions";
import { PackagesClient } from "../server/packages";
import {
  defaultPicks,
  importedBefore,
  importReport,
  pickedIds,
  PROGRAM,
  reportFileName,
  reportText,
  type ImportReportView,
} from "../server/ppImport";
import { RestClient } from "../server/rest";
import { readRemembered, REMEMBERED_PREF, sendTargets, type SendTarget } from "../server/sendTo";
import { discoverServers, ppCancel, ppDefaultFolder, ppPickFolder, ppSaveReport, ppScan, ppSend, type PpProgress, type PpScan, type PpTarget } from "../tauri";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { creds } from "./prefs";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { siteState } from "./site.svelte";

/** The dialog's steps. */
export type PpStep = "source" | "reading" | "target" | "collection" | "items" | "sending" | "collisions" | "applying" | "report";

/** The value of "New collection…" among the collections. */
export const NEW_COLLECTION = "";

/** The card of the Vesper Oriel is connected to (its Codex, wherever it is). */
export const THIS_VESPER = "this";

/** What the shell's `importProPresenter` takes (lane A's setup wizard: a collection's name). */
export interface PpImportOptions {
  /** The collection to import into: an existing one of that name, else a new one so named. */
  collectionName?: string;
}

/** A Codex to import into: Oriel's server's, or another Vesper's. */
export interface PpCodexTarget extends SendTarget {
  /** The card of the Vesper Oriel is connected to. */
  here?: boolean;
}

/** What the dialog uses to reach servers and the shell (tests put their own). */
export interface PpDeps {
  defaultFolder: () => Promise<string | null>;
  pickFolder: (start: string | null) => Promise<string | null>;
  scan: typeof ppScan;
  send: typeof ppSend;
  cancel: () => Promise<void>;
  saveReport: (text: string, name: string) => Promise<string | null>;
}

const shellDeps: PpDeps = {
  defaultFolder: ppDefaultFolder,
  pickFolder: ppPickFolder,
  scan: ppScan,
  send: ppSend,
  cancel: ppCancel,
  saveReport: ppSaveReport,
};

async function probe(baseUrl: string): Promise<ServerInfo | null> {
  try {
    return await new RestClient({ baseUrl, token: () => null, timeoutMs: 1500 }).serverInfo();
  } catch {
    return null;
  }
}

/** Oriel's key for a server (its own, else its site's). */
function keyFor(t: Pick<SendTarget, "id" | "siteId">): string | null {
  return creds.token(t.id) ?? (t.siteId ? creds.siteToken(t.siteId) : null);
}

class PpImport {
  step = $state<PpStep>("source");
  folder = $state("");
  scanned = $state.raw<PpScan | null>(null);
  targets = $state.raw<PpCodexTarget[]>([]);
  scanning = $state(false);
  target = $state.raw<PpCodexTarget | null>(null);
  collections = $state.raw<CollectionSummary[]>([]);
  collection = $state<string>(NEW_COLLECTION);
  newName = $state("");
  /** The collection took a ProPresenter import before (its configuration unticked). */
  before = $state(false);
  picks = $state.raw<ReadonlySet<string>>(new Set());
  query = $state("");
  progress = $state.raw<PpProgress | null>(null);
  preview = $state.raw<PackagePreview | null>(null);
  collisions = $state.raw<CollisionState | null>(null);
  omitted = $state(0);
  missing = $state.raw<{ name: string; reason: string }[]>([]);
  result = $state.raw<PackageImported | null>(null);
  report = $state.raw<ImportReportView | null>(null);
  saved = $state<string | null>(null);
  problem = $state<string | null>(null);
  busy = $state(false);
  deps: PpDeps = shellDeps;
  private options: PpImportOptions = {};
  private gen = 0;

  constructor() {
    shell.onDialogsClosed(() => {
      if (shell.showPpImport) this.discard();
    });
  }

  /** Opens the dialog at the folder step (the default folder filled in when it is there). */
  async open(opts: PpImportOptions = {}) {
    if (!shell.closeDialogs()) return;
    this.reset();
    this.options = opts;
    shell.showPpImport = true;
    const gen = this.gen;
    const d = await this.deps.defaultFolder().catch(() => null);
    if (gen === this.gen && d && !this.folder) this.folder = d;
  }

  close() {
    this.discard();
    shell.showPpImport = false;
  }

  private reset() {
    this.gen++;
    this.step = "source";
    this.folder = "";
    this.scanned = null;
    this.targets = [];
    this.target = null;
    this.collections = [];
    this.collection = NEW_COLLECTION;
    this.newName = "";
    this.before = false;
    this.picks = new Set();
    this.query = "";
    this.progress = null;
    this.preview = null;
    this.collisions = null;
    this.omitted = 0;
    this.missing = [];
    this.result = null;
    this.report = null;
    this.saved = null;
    this.problem = null;
    this.busy = false;
  }

  /** The dialog goes: a send stops; an upload not applied is dropped on the Codex. */
  private discard() {
    if (this.step === "sending") void this.deps.cancel().catch(() => {});
    const p = this.preview;
    const t = this.target;
    if (p && t && !this.result) void this.withCodex(t, (rest) => new PackagesClient(rest).drop(p.id)).catch(() => {});
    this.reset();
  }

  /** Browse…: the system's folder picker. */
  async browse() {
    const f = await this.deps.pickFolder(this.folder || null).catch(() => null);
    if (f) this.folder = f;
  }

  /** Reads the library (on this computer); then the Codex cards. */
  async read() {
    const folder = this.folder.trim();
    if (!folder || this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    this.step = "reading";
    try {
      const s = await this.deps.scan(folder);
      if (gen !== this.gen) return;
      this.scanned = s;
      this.newName = this.options.collectionName?.trim() || s.name;
      this.step = "target";
      void this.scan();
    } catch (e) {
      if (gen !== this.gen) return;
      this.step = "source";
      this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  /** Cancel while reading: back to the folder (the reading finishes unseen). */
  cancelRead() {
    this.gen++;
    this.busy = false;
    this.step = "source";
  }

  /** The cards: this Vesper's Codex first, then the other Vespers Oriel holds a key for. */
  async scan() {
    const gen = this.gen;
    this.scanning = true;
    const here: PpCodexTarget = {
      id: THIS_VESPER,
      name: session.server?.name ?? "This Vesper",
      baseUrl: session.baseUrl ?? null,
      online: !!session.conn,
      siteId: session.server?.siteId ?? null,
      site: null,
      here: true,
    };
    this.targets = [here];
    try {
      const found = await discoverServers().catch(() => []);
      const remembered = readRemembered(creds.pref(REMEMBERED_PREF));
      const answered = new Set<string>();
      const asked = await Promise.all(
        [
          ...found.map((s) => ({ id: s.id, name: s.name, baseUrl: s.baseUrl, version: s.version, site: s.site ?? null }) as ListedServer),
          ...remembered.map((r) => ({ id: r.id, name: r.name, baseUrl: r.baseUrl, version: "", siteId: r.siteId ?? null, remembered: true }) as ListedServer),
        ].map(async (s): Promise<ListedServer> => {
          const info = s.baseUrl ? await probe(s.baseUrl) : null;
          if (info && info.id === s.id) {
            answered.add(s.id);
            return { ...s, name: info.name || s.name, siteId: info.siteId ?? null };
          }
          return s;
        }),
      );
      const linked = groupServers(null, asked.filter((s) => !s.remembered), null, creds).linked;
      const saved = asked.filter((s) => s.remembered).map((s) => ({ id: s.id, name: s.name, baseUrl: s.baseUrl ?? "", siteId: s.siteId ?? null }));
      if (gen !== this.gen) return;
      const others = sendTargets(linked, saved, answered, {
        ids: [session.server?.id, siteState.codex?.sync?.serverId],
        siteId: session.server?.siteId ?? null,
      });
      this.targets = [here, ...others];
    } finally {
      if (gen === this.gen) this.scanning = false;
    }
  }

  /** `fn` with a REST client of `t`'s Codex box (this Vesper's: through its Codex link). */
  private withCodex<T>(t: PpCodexTarget, fn: (rest: RestClient, target: PpTarget) => Promise<T>): Promise<T> {
    if (t.here) {
      return libraryPage.onCodexBox((rest, auth) =>
        fn(rest, { baseUrl: rest.baseUrl, token: auth.token(), session: rest.sessionHeader()["X-Vesper-Session"] ?? null }),
      );
    }
    if (!t.baseUrl) return Promise.reject(new Error(`${t.name} announced no address.`));
    const key = keyFor(t);
    if (!key) return Promise.reject(new Error(`Oriel holds no key for ${t.name}: pair with it first (File ▸ Send to… ▸ Another Vesper…).`));
    const rest = new RestClient({ baseUrl: t.baseUrl, token: () => key, timeoutMs: 60_000 });
    return fn(rest, { baseUrl: t.baseUrl, token: key, session: null });
  }

  /** A card clicked: that Codex's collections. */
  async pick(t: PpCodexTarget) {
    if (this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      const cols = await this.withCodex(t, (rest) => rest.get<CollectionSummary[]>("/codex/collections"));
      if (gen !== this.gen) return;
      this.target = t;
      this.collections = cols;
      const wanted = this.options.collectionName?.trim().toLowerCase();
      const named = wanted ? cols.find((c) => (c.collection.name ?? "").trim().toLowerCase() === wanted) : undefined;
      this.collection = named?.collection.id ?? (wanted ? NEW_COLLECTION : (cols.find((c) => c.collection.name === this.scanned?.name)?.collection.id ?? NEW_COLLECTION));
      this.step = "collection";
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  backToTargets() {
    this.target = null;
    this.step = "target";
    this.problem = null;
  }

  /** The collection's name (the report's). */
  get collectionName(): string {
    if (this.collection === NEW_COLLECTION) return this.newName.trim() || this.scanned?.name || "a new collection";
    return this.collections.find((c) => c.collection.id === this.collection)?.collection.name ?? "the collection";
  }

  /** The collection chosen: the item picker, ticked by default (the configuration only when
   *  the collection took no ProPresenter import before). */
  async toItems() {
    const t = this.target;
    const s = this.scanned;
    if (!t || !s || this.busy) return;
    const gen = this.gen;
    this.busy = true;
    this.problem = null;
    try {
      let sources: ImportSources | null = null;
      if (this.collection) {
        const c = this.collection;
        sources = await this.withCodex(t, (rest) => rest.get<ImportSources>("/codex/import-sources", { collection: c })).catch(() => null);
      }
      if (gen !== this.gen) return;
      this.before = importedBefore(sources);
      this.picks = defaultPicks(s.sections, !this.before);
      this.query = "";
      this.step = "items";
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  backToCollection() {
    this.step = "collection";
    this.problem = null;
  }

  /** Import: the package made and sent; its preview; the conflicts asked (or straight on). */
  async send() {
    const t = this.target;
    const s = this.scanned;
    if (!t || !s || this.busy) return;
    const picked = pickedIds(this.picks, s.sections);
    if (!picked.length) {
      this.problem = "Tick what to import first.";
      return;
    }
    const gen = this.gen;
    this.busy = true;
    this.problem = null;
    this.progress = null;
    this.step = "sending";
    try {
      const sent = await this.withCodex(t, (_rest, target) =>
        this.deps.send(s.scan, picked, target, (p) => {
          if (gen === this.gen) this.progress = p;
        }),
      );
      if (gen !== this.gen) return;
      // Compared with the collection chosen (the upload compared with none).
      const c = this.collection;
      const preview = c ? await this.withCodex(t, (rest) => new PackagesClient(rest).preview(sent.preview.id, c)) : sent.preview;
      if (gen !== this.gen) {
        void this.withCodex(t, (rest) => new PackagesClient(rest).drop(preview.id)).catch(() => {});
        return;
      }
      this.preview = preview;
      this.omitted = sent.omitted;
      this.missing = sent.missing;
      this.collisions = collisionState(preview.items);
      this.step = "collisions";
      if (settled(this.collisions) && !this.collisions.sameName.length && !this.collisions.deleted.length) await this.apply();
    } catch (e) {
      if (gen !== this.gen) return;
      this.step = "items";
      const msg = errorText(e);
      if (msg !== "cancelled") this.problem = msg;
    } finally {
      if (gen === this.gen) {
        this.busy = false;
        this.progress = null;
      }
    }
  }

  /** Cancel while sending: back to the items (the dialog stays). */
  cancelSend() {
    void this.deps.cancel().catch(() => {});
  }

  /** Every conflict answered. */
  get ready(): boolean {
    return !!this.collisions && settled(this.collisions);
  }

  /** The apply on the Codex; then the report. */
  async apply() {
    const t = this.target;
    const p = this.preview;
    if (!t || !p || !this.collisions || !this.ready) return;
    const gen = this.gen;
    this.busy = true;
    this.step = "applying";
    this.problem = null;
    try {
      const into = this.collection ? { collection: this.collection } : { name: this.newName.trim() || this.scanned?.name || undefined };
      const choices = applyChoices(this.collisions);
      const r = await this.withCodex(t, (rest) => new PackagesClient(rest).apply(p.id, { ...into, ...choices }));
      if (gen !== this.gen) return;
      this.result = r;
      this.report = importReport(r, this.missing, this.scanned?.report ?? null);
      this.step = "report";
    } catch (e) {
      if (gen === this.gen) {
        this.step = "collisions";
        this.problem = errorText(e);
      }
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  /** Save report…: the report as a text file where the operator chooses. */
  async saveReport() {
    const v = this.report;
    if (!v) return;
    const at = new Date();
    const text = reportText(v, {
      library: this.scanned?.name ?? PROGRAM,
      folder: this.scanned?.folder ?? this.folder,
      target: `${this.target?.name ?? ""} ▸ ${this.collectionName}`,
      at,
    });
    try {
      this.saved = await this.deps.saveReport(text, reportFileName(at));
    } catch (e) {
      this.problem = errorText(e);
    }
  }
}

export const ppImport = new PpImport();

/** The shell's action (Import ▸ ProPresenter Library…, and lane A's setup wizard). */
export function importProPresenter(opts?: PpImportOptions): void {
  void ppImport.open(opts);
}
