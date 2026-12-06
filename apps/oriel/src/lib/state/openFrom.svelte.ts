// File ▸ Open from… and the Library's collections card (server/openFrom): a card per other
// Codex of the site, then that Codex's collections, then its presentations and playlists to
// pick and the collection of this Codex they go into; the transfer with its progress and
// Cancel, the collision dialog (the package import's rules, each conflict asked) and the apply;
// a toast says what came of it. The same package path as Send to, the other way round.

import type { CollectionItems, CollectionSummary, PackageImported, PackagePreview, SiteCodex } from "$protocol";
import { applyChoices, collisionState, settled, type CollisionState } from "../server/collisions";
import { CodexClient } from "../server/codex";
import { openSources, openedSummary, pickKey, pickedRefs, pickedText } from "../server/openFrom";
import { PackagesClient } from "../server/packages";
import { RestClient } from "../server/rest";
import { isCancel, sendPackage, xhrTransport, type SendProgress, type Transport } from "../server/sendTo";
import { answeringAddress } from "../server/siteCodexes";
import { codexes } from "./codexes.svelte";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { siteState } from "./site.svelte";

/** The dialog's steps. */
export type OpenStep = "source" | "collection" | "items" | "sending" | "collisions" | "applying";

/** The value of "New collection…" among this Codex's collections. */
export const NEW_COLLECTION = "";

class OpenFrom {
  step = $state<OpenStep>("source");
  sources = $state.raw<SiteCodex[]>([]);
  scanning = $state(false);
  source = $state.raw<SiteCodex | null>(null);
  /** The source Codex's collections. */
  collections = $state.raw<CollectionSummary[]>([]);
  /** The source collection picked. */
  from = $state.raw<CollectionSummary | null>(null);
  items = $state.raw<CollectionItems | null>(null);
  /** Picked items (`pickKey`). */
  picked = $state.raw<ReadonlySet<string>>(new Set());
  query = $state("");
  /** This Codex's collections, and the one the items go into (NEW_COLLECTION: a new one). */
  targets = $state.raw<CollectionSummary[]>([]);
  into = $state<string>(NEW_COLLECTION);
  newName = $state("");
  progress = $state.raw<SendProgress | null>(null);
  preview = $state.raw<PackagePreview | null>(null);
  collisions = $state.raw<CollisionState | null>(null);
  omitted = $state(0);
  problem = $state<string | null>(null);
  busy = $state(false);
  /** The transport (tests put their own). */
  transport: Transport = xhrTransport;
  private sourceRest: RestClient | null = null;
  private abort: AbortController | null = null;
  private gen = 0;

  constructor() {
    shell.onDialogsClosed(() => {
      if (shell.showOpenFrom) this.discard();
    });
  }

  open() {
    if (!shell.closeDialogs()) return;
    this.reset();
    shell.showOpenFrom = true;
    void this.scan();
  }

  close() {
    this.discard();
    shell.showOpenFrom = false;
  }

  private reset() {
    this.gen++;
    this.step = "source";
    this.source = null;
    this.sourceRest = null;
    this.collections = [];
    this.from = null;
    this.items = null;
    this.picked = new Set();
    this.query = "";
    this.targets = [];
    this.into = NEW_COLLECTION;
    this.newName = "";
    this.progress = null;
    this.preview = null;
    this.collisions = null;
    this.omitted = 0;
    this.problem = null;
    this.busy = false;
  }

  /** The dialog goes: a transfer stops; an upload not applied is dropped here. */
  private discard() {
    this.abort?.abort();
    this.abort = null;
    const p = this.preview;
    if (p) void libraryPage.onCodexBox((rest) => new PackagesClient(rest).drop(p.id)).catch(() => {});
    this.reset();
  }

  /** The cards: the site's other Codexes. */
  async scan() {
    const gen = this.gen;
    this.scanning = true;
    try {
      await codexes.load();
      if (gen !== this.gen) return;
      this.sources = openSources(codexes.list, codexes.current?.serverId ?? null);
      if (codexes.problem) this.problem = codexes.problem;
    } finally {
      if (gen === this.gen) this.scanning = false;
    }
  }

  /** A card clicked: that Codex's collections (over REST, with the site key). */
  async pick(c: SiteCodex) {
    if (this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      const address = await answeringAddress(c);
      if (!address) throw new Error(`${c.name} didn't answer.`);
      const key = session.siteKey(c.serverId);
      const rest = new RestClient({ baseUrl: address, token: () => key, timeoutMs: 60_000 });
      const cols = await new CodexClient(rest).collections();
      if (gen !== this.gen) return;
      this.source = c;
      this.sourceRest = rest;
      this.collections = cols;
      this.step = "collection";
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  /** A collection clicked: its items, and this Codex's collections to put them in. */
  async pickCollection(col: CollectionSummary) {
    const rest = this.sourceRest;
    if (!rest || this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      const items = await new CodexClient(rest).items(col.collection.id);
      if (!libraryPage.collections.length) await libraryPage.loadCollections();
      if (gen !== this.gen) return;
      this.from = col;
      this.items = items;
      this.picked = new Set();
      this.query = "";
      this.targets = libraryPage.collections;
      const active = siteState.codex?.collection ?? null;
      this.into = this.targets.find((t) => t.collection.id === active)?.collection.id ?? this.targets[0]?.collection.id ?? NEW_COLLECTION;
      this.newName = col.collection.name ?? "";
      this.step = "items";
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  toggle(kind: "presentation" | "playlist", id: string) {
    const k = pickKey(kind, id);
    const next = new Set(this.picked);
    if (next.has(k)) next.delete(k);
    else next.add(k);
    this.picked = next;
  }

  isPicked(kind: "presentation" | "playlist", id: string): boolean {
    return this.picked.has(pickKey(kind, id));
  }

  /** What is picked, in words ("2 playlists and 1 presentation"). */
  get pickedText(): string {
    return pickedText(pickedRefs(this.items, this.picked));
  }

  back() {
    this.problem = null;
    if (this.step === "items") this.step = "collection";
    else {
      this.step = "source";
      this.source = null;
    }
  }

  /** The target collection's name (for the toast). */
  get intoName(): string {
    if (this.into === NEW_COLLECTION) return this.newName.trim() || this.from?.collection.name || "a new collection";
    return this.targets.find((c) => c.collection.id === this.into)?.collection.name ?? "the collection";
  }

  /** Copies the picked items: the source packages them, this Codex previews; conflicts are
   *  asked before the apply. */
  async send() {
    const src = this.source;
    const rest = this.sourceRest;
    const from = this.from;
    const refs = pickedRefs(this.items, this.picked);
    if (!src || !rest || !from || !refs.length || this.busy) return;
    const gen = this.gen;
    this.busy = true;
    this.problem = null;
    this.step = "sending";
    const abort = new AbortController();
    this.abort = abort;
    try {
      const sent = await libraryPage.onCodexBox((here, auth) =>
        sendPackage({
          source: new PackagesClient(rest),
          sourceCollection: from.collection.id,
          items: refs,
          target: new PackagesClient(here),
          targetToken: auth.token(),
          collection: this.into || null,
          transport: this.transport,
          onProgress: (p) => {
            if (gen === this.gen) this.progress = p;
          },
          signal: abort.signal,
        }),
      );
      if (gen !== this.gen) {
        void libraryPage.onCodexBox((here) => new PackagesClient(here).drop(sent.preview.id)).catch(() => {});
        return;
      }
      this.preview = sent.preview;
      this.omitted = sent.omitted;
      this.collisions = collisionState(sent.preview.items);
      this.step = "collisions";
      if (settled(this.collisions) && !this.collisions.sameName.length) await this.apply();
    } catch (e) {
      if (gen !== this.gen) return;
      this.step = "items";
      if (!isCancel(e)) this.problem = errorText(e);
    } finally {
      if (this.abort === abort) this.abort = null;
      if (gen === this.gen) {
        this.busy = false;
        this.progress = null;
      }
    }
  }

  cancelTransfer() {
    this.abort?.abort();
  }

  get ready(): boolean {
    return !!this.collisions && settled(this.collisions);
  }

  /** The apply here; the toast; the lists read again; the dialog closes. */
  async apply() {
    const p = this.preview;
    const src = this.source;
    if (!p || !src || !this.collisions || !this.ready) return;
    const gen = this.gen;
    const what = this.pickedText;
    this.busy = true;
    this.step = "applying";
    this.problem = null;
    try {
      const into = this.into ? { collection: this.into } : { name: this.newName.trim() || undefined };
      const choices = applyChoices(this.collisions);
      const r: PackageImported = await libraryPage.onCodexBox((here) => new PackagesClient(here).apply(p.id, { ...into, ...choices }));
      if (gen !== this.gen) return;
      session.conn?.pushNotice("info", openedSummary(r, what, src.name, this.intoName), `open:${p.id}`);
      this.preview = null;
      this.close();
      void libraryPage.load();
    } catch (e) {
      if (gen === this.gen) {
        this.step = "collisions";
        this.problem = errorText(e);
      }
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }
}

export const openFrom = new OpenFrom();
