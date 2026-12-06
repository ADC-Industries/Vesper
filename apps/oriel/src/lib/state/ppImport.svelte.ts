// Import ▸ ProPresenter Library… (desktop only; server/ppImport for the logic, the shell's
// `ppimport` reads the library): the ProPresenter data folder (Documents/ProPresenter when it is
// there), read on this computer; the Codex (a card for the Vesper Oriel is connected to and
// one per other Vesper it holds a key for, as Send to's) and its collection (or a new one,
// named after the library); the items by section, ticked by default (the configuration only
// on the first import into that collection); with looks or masks ticked, the Vesper they go to
// (looks are per server) and its screens matched to the library's (audience to audience, stage
// to stage; preselected only on the same name; the user confirms), the looks previewed there,
// each conflict asked, applied (the ticked audio inputs too, each bound to that Vesper's sound
// device only when it has one of exactly the name ProPresenter used); then the package made here with the media the items use (the
// files the Codex has already left out; macros naming a look or an audio input follow its ID on
// that server; the
// stage layouts the looks name as stage themes), sent, previewed there, each conflict asked
// (Skip all, Replace all), applied; then the looks' stage themes and Theme rows whose stage
// layouts and themes only that package brought are set on the stored looks (a second look
// import, once the server's collection has them); the report with Save report…. Progress and
// Cancel throughout.
//
// The order: the looks go first so the package's macros can name them by their IDs on that
// server; a look's stage theme needs its stage layout, and a Theme row its theme, in the
// server's collection, so those the server hasn't yet wait for the package (`later`).

import type {
  AudioInputBinding,
  CollectionSummary,
  ImportSources,
  Look,
  LookImport,
  LookImportPreview,
  LooksImported,
  PackageImported,
  PackagePreview,
  Screen,
  ServerInfo,
} from "$protocol";
import { groupServers, type ListedServer } from "../connectList";
import { applyChoices, collisionState, settled, type CollisionState } from "../server/collisions";
import { PackagesClient } from "../server/packages";
import {
  audienceScreens,
  collectionCount,
  defaultPicks,
  devicesHere,
  importedBefore,
  importReport,
  initialMatch,
  laterArrived,
  laterLooks,
  pickedIds,
  PROGRAM,
  remapOf,
  reportFileName,
  reportText,
  serverIds,
  serverWhat,
  splitLater,
  stageScreens,
  usedScreens,
  type ImportReportView,
  type LaterParts,
  type LookRefs,
} from "../server/ppImport";
import { RestClient } from "../server/rest";
import { readRemembered, REMEMBERED_PREF, sendTargets, type SendTarget } from "../server/sendTo";
import {
  discoverServers,
  ppCancel,
  ppDefaultFolder,
  ppPickFolder,
  ppSaveReport,
  ppScan,
  ppSend,
  ppServerDocuments,
  type PpProgress,
  type PpScan,
  type PpScreen,
  type PpServerDocs,
  type PpTarget,
} from "../tauri";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { creds } from "./prefs";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { siteState } from "./site.svelte";

/** The dialog's steps (`server` … `lookApplying`: the looks and masks, when ticked). */
export type PpStep =
  | "source"
  | "reading"
  | "target"
  | "collection"
  | "items"
  | "server"
  | "screens"
  | "lookCollisions"
  | "lookApplying"
  | "sending"
  | "collisions"
  | "applying"
  | "report";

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
  serverDocuments: typeof ppServerDocuments;
  send: typeof ppSend;
  cancel: () => Promise<void>;
  saveReport: (text: string, name: string) => Promise<string | null>;
  /** Waits between asks whether the server's collection has the stage layouts and themes yet. */
  sleep: (ms: number) => Promise<void>;
}

/** How often, and how many times, the server is asked for the stage layouts and themes the
 *  package brought before the looks' parts that waited are set anyway (a missing one is then
 *  noted). */
export const STAGE_POLL_MS = 500;
export const STAGE_POLL_TRIES = 20;

const shellDeps: PpDeps = {
  defaultFolder: ppDefaultFolder,
  pickFolder: ppPickFolder,
  scan: ppScan,
  serverDocuments: ppServerDocuments,
  send: ppSend,
  cancel: ppCancel,
  saveReport: ppSaveReport,
  sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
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
  /** The Vesper the looks and masks go to. */
  lookServer = $state.raw<PpCodexTarget | null>(null);
  /** Its audience and stage screens. */
  serverScreens = $state.raw<Screen[]>([]);
  /** The library's screens the ticked looks use (audience, then stage). */
  lookScreens = $state.raw<PpScreen[]>([]);
  /** Each of those → a server screen's ID, or null (not used). */
  matched = $state.raw<Record<string, string | null>>({});
  lookDocs = $state.raw<PpServerDocs | null>(null);
  /** The audio inputs' sound devices on the looks' Vesper (those it has by name). */
  inputDevices = $state.raw<AudioInputBinding[]>([]);
  lookPreview = $state.raw<LookImportPreview | null>(null);
  lookCollisions = $state.raw<CollisionState | null>(null);
  lookResult = $state.raw<LooksImported | null>(null);
  /** The looks' stage themes and Theme rows set after the package (by look ID): their stage
   *  layouts and themes weren't on the server yet. */
  later = $state.raw<Record<string, LaterParts>>({});
  /** Setting those now. */
  settingLater = $state(false);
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
    this.lookServer = null;
    this.serverScreens = [];
    this.lookScreens = [];
    this.matched = {};
    this.lookDocs = null;
    this.inputDevices = [];
    this.lookPreview = null;
    this.lookCollisions = null;
    this.lookResult = null;
    this.later = {};
    this.settingLater = false;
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

  /** `fn` with a REST client of server `t` itself (its looks: this Vesper's own connection,
   *  or another one with Oriel's key there). */
  private withServer<T>(t: PpCodexTarget, fn: (rest: RestClient) => Promise<T>): Promise<T> {
    if (t.here) {
      const rest = session.conn?.rest;
      return rest ? fn(rest) : Promise.reject(new Error("Oriel isn't connected to a Vesper."));
    }
    if (!t.baseUrl) return Promise.reject(new Error(`${t.name} announced no address.`));
    const key = keyFor(t);
    if (!key) return Promise.reject(new Error(`Oriel holds no key for ${t.name}: pair with it first (File ▸ Send to… ▸ Another Vesper…).`));
    return fn(new RestClient({ baseUrl: t.baseUrl, token: () => key, timeoutMs: 60_000 }));
  }

  /** Looks, masks or audio inputs are ticked (they go to a Vesper first). */
  get hasServerPicks(): boolean {
    return !!this.scanned && serverIds(this.picks, this.scanned.sections).length > 0;
  }

  /** What goes to that Vesper, in words ("Looks, masks and audio inputs"). */
  get serverWhat(): string {
    return serverWhat(this.picks, this.scanned?.sections ?? []);
  }

  /** Import (the items step): the looks' Vesper first when looks or masks are ticked, else
   *  straight to the package. */
  async next() {
    const s = this.scanned;
    if (!s || this.busy) return;
    if (!pickedIds(this.picks, s.sections).length) {
      this.problem = "Tick what to import first.";
      return;
    }
    this.problem = null;
    if (this.hasServerPicks) {
      this.step = "server";
      return;
    }
    await this.send();
  }

  backToItems() {
    this.step = "items";
    this.problem = null;
  }

  /** The looks' Vesper chosen: its screens, matched to the library's the ticked looks use. */
  async pickServer(t: PpCodexTarget) {
    const s = this.scanned;
    if (!s || this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      const screens = await this.withServer(t, (rest) => rest.screens());
      if (gen !== this.gen) return;
      this.lookServer = t;
      this.serverScreens = [...audienceScreens(screens), ...stageScreens(screens)];
      this.lookScreens = usedScreens(s, this.picks);
      this.matched = initialMatch(this.lookScreens, screens);
      if (this.lookScreens.length) this.step = "screens";
      else await this.previewLooks(true);
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  backToServer() {
    this.step = "server";
    this.problem = null;
  }

  /** One of the library's screens matched to a server screen (null: not used). */
  match(screen: string, to: string | null) {
    this.matched = { ...this.matched, [screen]: to };
  }

  /** The looks and masks for the server, compared there; each conflict asked (or straight on). */
  async previewLooks(held = false) {
    const s = this.scanned;
    const t = this.lookServer;
    if (!s || !t || (this.busy && !held)) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      const all = await this.deps.serverDocuments(s.scan, serverIds(this.picks, s.sections), this.matched);
      // Stage themes and Theme rows naming what the server hasn't yet wait for the package.
      const staged = all.looks.some((l) => !!l.stageScreens?.length);
      const themed = all.looks.some((l) => l.screens?.some((s) => !!s.templateOverride));
      const have = await this.withServer(t, (rest) => lookRefs(rest, staged, themed));
      const split = splitLater(all.looks, have);
      const docs = { ...all, looks: split.looks };
      // The audio inputs' devices: only those the server has by exactly that name.
      const audioInputs = docs.audioInputs ?? [];
      const devices = audioInputs.length ? await this.withServer(t, (rest) => rest.audioInputDevices()).catch(() => []) : [];
      const bound = devicesHere(docs.audioInputDevices ?? [], devices);
      const body: LookImport = { looks: docs.looks, masks: docs.masks, ...inputsOf(audioInputs, bound), program: "proPresenter" };
      const preview = await this.withServer(t, (rest) => rest.previewLookImport(body));
      if (gen !== this.gen) return;
      this.lookDocs = docs;
      this.inputDevices = bound;
      this.later = split.later;
      this.lookPreview = preview;
      this.lookCollisions = collisionState(preview.items);
      this.step = "lookCollisions";
      if (settled(this.lookCollisions) && !this.lookCollisions.sameName.length) await this.applyLooks(true);
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen && !held) this.busy = false;
    }
  }

  /** Every look conflict answered. */
  get looksReady(): boolean {
    return !!this.lookCollisions && settled(this.lookCollisions);
  }

  /** The looks written on their Vesper; then the package (when anything goes into the
   *  collection: the items ticked there, or what the looks use), else the report. */
  async applyLooks(held = false) {
    const t = this.lookServer;
    const docs = this.lookDocs;
    const s = this.scanned;
    if (!t || !docs || !s || !this.lookCollisions || !this.looksReady || (this.busy && !held)) return;
    const gen = this.gen;
    this.busy = true;
    this.step = "lookApplying";
    this.problem = null;
    try {
      const body: LookImport = {
        looks: docs.looks,
        masks: docs.masks,
        ...inputsOf(docs.audioInputs ?? [], this.inputDevices),
        program: "proPresenter",
        ...applyChoices(this.lookCollisions),
      };
      const r = await this.withServer(t, (rest) => rest.applyLookImport(body));
      if (gen !== this.gen) return;
      this.lookResult = r;
      if (collectionCount(this.picks, s.sections) > 0 || docs.uses > 0) {
        this.busy = false;
        await this.send();
      } else {
        this.report = importReport(null, [], s.report, r);
        this.step = "report";
      }
    } catch (e) {
      if (gen === this.gen) {
        this.step = "lookCollisions";
        this.problem = errorText(e);
      }
    } finally {
      if (gen === this.gen) this.busy = false;
    }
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
      const remap = remapOf(this.lookResult);
      const sent = await this.withCodex(t, (_rest, target) =>
        this.deps.send(
          s.scan,
          picked,
          target,
          (p) => {
            if (gen === this.gen) this.progress = p;
          },
          remap,
        ),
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
      // (The looks are on their Vesper already: the package can be sent again from here.)
      this.step = "items";
      const msg = errorText(e);
      if (msg !== "cancelled") this.problem = this.lookResult ? `${msg} (the looks are on ${this.lookServer?.name ?? "their Vesper"} already)` : msg;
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
      await this.setLater(gen);
      if (gen !== this.gen) return;
      this.report = importReport(r, this.missing, this.scanned?.report ?? null, this.lookResult);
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

  /** After the package: the looks' stage themes and Theme rows that waited for it, set on the
   *  stored looks (a second look import, each look as the server keeps it with those parts,
   *  replacing it) once the server's collection has their stage layouts and themes (asked a
   *  few times; then set anyway, a missing one noted). What it changed goes into the looks'
   *  notes. */
  private async setLater(gen: number) {
    const later = this.later;
    const t = this.lookServer;
    const preview = this.lookPreview;
    const collisions = this.lookCollisions;
    const r = this.lookResult;
    if (!t || !preview || !collisions || !r || !Object.keys(later).length) return;
    this.settingLater = true;
    const notes = [...(r.notes ?? [])];
    try {
      await this.withServer(t, async (rest) => {
        let have: LookRefs = { layouts: [], themes: [] };
        for (let i = 1; ; i++) {
          const parts = Object.values(later);
          have = await lookRefs(rest, parts.some((p) => !!p.stage?.length), parts.some((p) => !!p.themes?.length));
          if (gen !== this.gen) return;
          if (laterArrived(later, have) || i >= STAGE_POLL_TRIES) break;
          await this.deps.sleep(STAGE_POLL_MS);
        }
        const stored = (await rest.looks()).map((l) => {
          const { revision: _, ...doc } = l as Look & { revision?: unknown };
          return doc as Look;
        });
        const looks = laterLooks(later, stored, preview, collisions, r, have.themes);
        if (!looks.length || gen !== this.gen) return;
        const again = await rest.applyLookImport({ looks, masks: [], program: "proPresenter", conflicts: "replace" });
        notes.push(...(again.notes ?? []));
        for (const x of again.skipped) notes.push(`Look “${x.name || x.id}”: its stage themes and Theme rows weren't set: ${x.reason}`);
      });
    } catch (e) {
      notes.push(`The looks' stage themes and Theme rows weren't set: ${errorText(e)}`);
    } finally {
      if (gen === this.gen) {
        this.lookResult = { ...r, notes };
        this.settingLater = false;
      }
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
      looksTo: this.lookServer?.name,
      what: this.serverWhat,
      at,
    });
    try {
      this.saved = await this.deps.saveReport(text, reportFileName(at));
    } catch (e) {
      this.problem = errorText(e);
    }
  }
}

/** The look import's audio inputs and the devices found for them (nothing without inputs). */
function inputsOf(audioInputs: PpServerDocs["audioInputs"], bound: AudioInputBinding[]): Pick<LookImport, "audioInputs" | "audioInputBindings"> {
  if (!audioInputs.length) return {};
  return bound.length ? { audioInputs, audioInputBindings: bound } : { audioInputs };
}

/** What the server's collection has of what the looks name: its stage layouts (when a look
 *  names one: `staged`) and themes (`themed`). */
async function lookRefs(rest: RestClient, staged: boolean, themed: boolean): Promise<LookRefs> {
  const [layouts, themes] = await Promise.all([staged ? rest.stageLayouts() : [], themed ? rest.themes() : []]);
  return { layouts, themes };
}

export const ppImport = new PpImport();

/** The shell's action (Import ▸ ProPresenter Library…, and lane A's setup wizard). */
export function importProPresenter(opts?: PpImportOptions): void {
  void ppImport.open(opts);
}
