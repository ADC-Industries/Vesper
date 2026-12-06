// File ▸ Send to… and a playlist's context menu (server/sendTo): a card per other Vesper this
// Oriel holds a key for (found on the network, or added with "Another Vesper…"), then that
// Codex's collections, then the transfer with its progress and Cancel, the collision dialog
// (each conflict asked, Replace highlighted) and the apply; a toast says what came of it.

import type { CollectionSummary, PackageImported, PackagePreview, ServerInfo } from "$protocol";
import { groupServers, type ListedServer } from "../connectList";
import { DEFAULT_PORT } from "../config";
import { applyChoices, collisionState, settled, type CollisionState } from "../server/collisions";
import { PackagesClient, sentSummary } from "../server/packages";
import { normaliseBaseUrl, RestClient } from "../server/rest";
import { isCancel, readRemembered, remember, REMEMBERED_PREF, sendPackage, sendTargets, xhrTransport, type SendProgress, type SendTarget, type Transport } from "../server/sendTo";
import { discoverServers } from "../tauri";
import { errorText } from "./errors";
import { libraryPage } from "./library.svelte";
import { creds } from "./prefs";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { siteState } from "./site.svelte";
import { codexes } from "./codexes.svelte";

/** The dialog's steps. */
export type SendStep = "target" | "collection" | "sending" | "collisions" | "applying";

/** The value of "New collection…" among the collections. */
export const NEW_COLLECTION = "";

interface TreeNode {
  id: string;
  name: string;
  kind?: string;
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

/** GET /server of `baseUrl` (no key), or null. */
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

class SendTo {
  step = $state<SendStep>("target");
  /** The playlist sent. */
  playlist = $state.raw<{ id: string; name: string } | null>(null);
  targets = $state.raw<SendTarget[]>([]);
  scanning = $state(false);
  target = $state.raw<SendTarget | null>(null);
  collections = $state.raw<CollectionSummary[]>([]);
  /** The collection chosen (NEW_COLLECTION: a new one, named `newName`). */
  collection = $state<string>(NEW_COLLECTION);
  newName = $state("");
  progress = $state.raw<SendProgress | null>(null);
  preview = $state.raw<PackagePreview | null>(null);
  collisions = $state.raw<CollisionState | null>(null);
  omitted = $state(0);
  problem = $state<string | null>(null);
  busy = $state(false);
  /** The transport (tests put their own). */
  transport: Transport = xhrTransport;
  private abort: AbortController | null = null;
  private gen = 0;

  constructor() {
    shell.onDialogsClosed(() => {
      if (shell.showSendTo) this.discard();
    });
  }

  /** Opens the selector for `playlist` (default: the open playlist). */
  open(playlist?: string, name?: string) {
    if (!shell.closeDialogs()) return;
    this.reset();
    const id = playlist ?? session.playlistId;
    const node = id ? findNode(session.playlistTree as readonly TreeNode[], id) : null;
    shell.showSendTo = true;
    if (!id || (!node && !name) || node?.kind === "folder") {
      this.problem = "Open a playlist first: Send to sends the open playlist.";
      return;
    }
    this.playlist = { id, name: name ?? node?.name ?? "Playlist" };
    void this.scan();
  }

  close() {
    this.discard();
    shell.showSendTo = false;
  }

  private reset() {
    this.gen++;
    this.step = "target";
    this.playlist = null;
    this.target = null;
    this.collections = [];
    this.collection = NEW_COLLECTION;
    this.newName = "";
    this.progress = null;
    this.preview = null;
    this.collisions = null;
    this.omitted = 0;
    this.problem = null;
    this.busy = false;
  }

  /** The dialog goes: a transfer stops; an upload not applied is dropped on the target. */
  private discard() {
    this.abort?.abort();
    this.abort = null;
    const p = this.preview;
    const t = this.target;
    if (p && t) void this.client(t).drop(p.id).catch(() => {});
    this.reset();
  }

  private client(t: SendTarget): PackagesClient {
    const key = keyFor(t);
    return new PackagesClient(new RestClient({ baseUrl: t.baseUrl ?? "", token: () => key, timeoutMs: 60_000 }));
  }

  /** The cards: the linked servers on the network and the remembered ones, each asked. */
  async scan() {
    const gen = this.gen;
    this.scanning = true;
    try {
      const found = await discoverServers().catch(() => []);
      const remembered = readRemembered(creds.pref(REMEMBERED_PREF));
      const candidates: ListedServer[] = found.map((s) => ({ id: s.id, name: s.name, baseUrl: s.baseUrl, version: s.version, site: s.site ?? null }));
      const answered = new Set<string>();
      // Each one asked: online, and its site (a server of this site shares this Codex).
      const asked = await Promise.all(
        [...candidates, ...remembered.map((r) => ({ id: r.id, name: r.name, baseUrl: r.baseUrl, version: "", siteId: r.siteId ?? null, remembered: true }))].map(
          async (s): Promise<ListedServer> => {
            const info = s.baseUrl ? await probe(s.baseUrl) : null;
            if (info && info.id === s.id) {
              answered.add(s.id);
              return { ...s, name: info.name || s.name, siteId: info.siteId ?? null };
            }
            return s;
          },
        ),
      );
      await codexes.load();
      const fromNet = asked.filter((s) => !s.remembered);
      const linked = groupServers(null, fromNet, null, creds).linked;
      const saved = asked.filter((s) => s.remembered).map((s) => ({ id: s.id, name: s.name, baseUrl: s.baseUrl ?? "", siteId: s.siteId ?? null }));
      if (gen !== this.gen) return;
      this.targets = sendTargets(linked, saved, answered, {
        ids: [session.server?.id, siteState.codex?.sync?.serverId, codexes.current?.serverId],
        siteId: session.server?.siteId ?? null,
        siteCodexes: codexes.site?.codexes ?? [],
      });
    } finally {
      if (gen === this.gen) this.scanning = false;
    }
  }

  /** "Another Vesper…": its address; with a key for it, it becomes a card; else Oriel pairs
   *  with it (the connect screen) and comes back here. */
  async another() {
    const address = await shell.askText("Send to another Vesper", "", "Next", "Address");
    if (!address) return;
    let baseUrl: string;
    try {
      baseUrl = normaliseBaseUrl(address, DEFAULT_PORT);
    } catch (e) {
      this.problem = errorText(e);
      return;
    }
    const info = await probe(baseUrl);
    if (!info) {
      this.problem = `No Vesper answered at ${address}.`;
      return;
    }
    if (info.id === session.server?.id) {
      this.problem = "That is the Vesper Oriel is connected to.";
      return;
    }
    const saved = { id: info.id, name: info.name, baseUrl, siteId: info.siteId ?? null };
    creds.setPref(REMEMBERED_PREF, JSON.stringify(remember(readRemembered(creds.pref(REMEMBERED_PREF)), saved)));
    if (keyFor(saved)) {
      void this.scan();
      return;
    }
    // Not paired yet: the normal pairing flow, then back to this server.
    shell.showSendTo = false;
    await session.connectFromMain(baseUrl, { returnTo: session.baseUrl });
  }

  /** A card clicked: that Codex's collections. */
  async pick(t: SendTarget) {
    if (this.busy) return;
    const gen = this.gen;
    this.problem = null;
    this.busy = true;
    try {
      if (!t.baseUrl) throw new Error(`${t.name} announced no address.`);
      if (!keyFor(t)) throw new Error(`Oriel holds no key for ${t.name}: pair with it first (Another Vesper…).`);
      const cols = await this.client(t).rest.get<CollectionSummary[]>("/codex/collections");
      if (gen !== this.gen) return;
      this.target = t;
      this.collections = cols;
      this.collection = cols[0]?.collection.id ?? NEW_COLLECTION;
      this.newName = this.playlist?.name ?? "";
      this.step = "collection";
    } catch (e) {
      if (gen === this.gen) this.problem = errorText(e);
    } finally {
      if (gen === this.gen) this.busy = false;
    }
  }

  /** Back to the cards. */
  backToTargets() {
    this.target = null;
    this.step = "target";
    this.problem = null;
  }

  /** The collection's name (for the toast). */
  get collectionName(): string {
    if (this.collection === NEW_COLLECTION) return this.newName.trim() || this.playlist?.name || "a new collection";
    return this.collections.find((c) => c.collection.id === this.collection)?.collection.name ?? "the collection";
  }

  /** Sends: the package moves, the target previews it; conflicts asked before the apply. */
  async send() {
    const t = this.target;
    const pl = this.playlist;
    if (!t || !pl || this.busy) return;
    const gen = this.gen;
    this.busy = true;
    this.problem = null;
    this.step = "sending";
    const abort = new AbortController();
    this.abort = abort;
    try {
      const target = this.client(t);
      const sourceCollection = siteState.codex?.collection ?? null;
      const sent = await libraryPage.onCodexBox((rest) =>
        sendPackage({
          source: new PackagesClient(rest),
          sourceCollection,
          playlist: pl.id,
          target,
          targetToken: keyFor(t),
          collection: this.collection || null,
          transport: this.transport,
          onProgress: (p) => {
            if (gen === this.gen) this.progress = p;
          },
          signal: abort.signal,
        }),
      );
      if (gen !== this.gen) {
        void target.drop(sent.preview.id).catch(() => {});
        return;
      }
      this.preview = sent.preview;
      this.omitted = sent.omitted;
      this.collisions = collisionState(sent.preview.items);
      this.step = "collisions";
      // Nothing to ask: straight on.
      if (settled(this.collisions) && !this.collisions.sameName.length) await this.apply();
    } catch (e) {
      if (gen !== this.gen) return;
      this.step = "collection";
      if (!isCancel(e)) this.problem = errorText(e);
    } finally {
      if (this.abort === abort) this.abort = null;
      if (gen === this.gen) {
        this.busy = false;
        this.progress = null;
      }
    }
  }

  /** Cancel during the transfer: back to the collections (the dialog stays). */
  cancelTransfer() {
    this.abort?.abort();
  }

  /** Every conflict answered (Send may go). */
  get ready(): boolean {
    return !!this.collisions && settled(this.collisions);
  }

  /** The apply on the target; the toast; the dialog closes. */
  async apply() {
    const t = this.target;
    const p = this.preview;
    const pl = this.playlist;
    if (!t || !p || !pl || !this.collisions || !this.ready) return;
    const gen = this.gen;
    this.busy = true;
    this.step = "applying";
    this.problem = null;
    try {
      const into = this.collection ? { collection: this.collection } : { name: this.newName.trim() || undefined };
      const r: PackageImported = await this.client(t).apply(p.id, { ...into, ...applyChoices(this.collisions) });
      if (gen !== this.gen) return;
      const collection = this.collection ? this.collectionName : (this.newName.trim() || pl.name);
      session.conn?.pushNotice("info", sentSummary(r, pl.name, t.name, collection), `send:${p.id}`);
      this.preview = null;
      this.close();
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

export const sendTo = new SendTo();
