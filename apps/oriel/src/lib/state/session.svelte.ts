// The core session (Svelte 5 runes): the show state over the connection module's link (connecting,
// pairing, keys and the server's info: `connection/`), the first load (`refreshAll`) and the `documentChanged` refetches of the core's own
// documents, the editor and undo, the playlist tree and the open playlist, the open
// presentation, looks, clear groups, global groups and inline renaming. Show state itself lives
// in the Connection's store.
//
// Each area's documents live in their own module next to it in state/, each attached once per
// connection (`begin`) to follow its own `documentChanged` kinds: media (bins, audio panel),
// showDocs (messages, props, themes), timers and stage. View state lives there too: shell (page,
// mode, dialogs), show (the Show page's view), library, screens and site.

import type {
  ClearGroupEntry,
  MacroEntry,
  CodexBox,
  Color,
  Command,
  DocumentKind,
  GlobalGroup,
  PlaylistItem,
  PlaylistItemDetail,
  Look,
  PlaylistDetail,
  PlaylistItemRef,
  PlaylistTreeNode,
  Presentation,
  ServerInfo,
} from "$protocol";
import { get } from "svelte/store";
import { ApiRequestError, CommandError, Connection, LauncherKeys, ServerLink, windowSessions, type PairingNeeded, type DocumentChangedMessage, errorText } from "@vesper/client";
import { followLink } from "../link";
import { boxName } from "../server/codexBox";
import { flattenSlides, type GridSlide } from "../model";
import { LatestLive } from "../live";
import { Editor } from "../edit/editor";
import { uuid } from "../edit/ids";
import { openFailure } from "../edit/open";
import type { UndoState } from "../edit/undo";
import type { SaveStatus } from "../edit/queue";
import { APP_NAME, CLIENT_NAME } from "../config";
import { changes } from "./events";
import { creds } from "./prefs";
import { flatPlaylists, libraryState } from "./library.svelte";
import { mediaState } from "./media.svelte";
import { screensState } from "./screens.svelte";
import { shell } from "./shell.svelte";
import { showDocsState } from "./showDocs.svelte";
import { siteState } from "./site.svelte";
import { showView } from "./show.svelte";
import { presCache } from "../pages/show/presCache.svelte";
import { stageState } from "./stage.svelte";
import { timersState } from "./timers.svelte";
import { presence } from "./presence.svelte";
import { sourcesState } from "./sources.svelte";
import { audioInputsState } from "./audioInputs.svelte";
import { contentChoices } from "./contentChoices.svelte";
import { mediaAway } from "./mediaAway.svelte";
import { deleteQuery, findTreeNode as findNode, folderTargets, holdsText } from "../contentChoices";

export type View = "connect" | "main";

export { REVOKED_TEXT, type PairingNeeded } from "@vesper/client";

/** What the centre grid shows. */
export interface OpenPresentation {
  presentation: Presentation;
  slides: GridSlide[];
  /** Set when it was opened from a playlist item: triggers then carry playlist context. */
  playlistItem: PlaylistItemRef | null;
  /** A prop or stage layout opened as a one-slide document in the Edit view (prop-document
   * mode). */
  prop?: boolean;
  /** The one-slide document is a stage layout (not a prop). */
  stageLayout?: boolean;
  /** The document is a theme: its template slides (opened like a prop). */
  theme?: boolean;
}

/** What is being renamed inline in the left column. */
export interface Renaming {
  kind: "library" | "presentation" | "playlist" | "item";
  id: string;
}

/** Playlist header colours offered by the header dialog. */
export const HEADER_COLORS: Color[] = [
  { r: 0.85, g: 0.2, b: 0.25 },
  { r: 0.95, g: 0.55, b: 0.1 },
  { r: 0.95, g: 0.8, b: 0.15 },
  { r: 0.25, g: 0.7, b: 0.35 },
  { r: 0.15, g: 0.6, b: 0.75 },
  { r: 0.2, g: 0.42, b: 0.9 },
  { r: 0.6, g: 0.35, b: 0.85 },
  { r: 0.55, g: 0.55, b: 0.55 },
];

/** IDs from the root to the node `id` (inclusive), or [] when it isn't in the tree. */
function findPath(nodes: PlaylistTreeNode[], id: string): string[] {
  for (const n of nodes) {
    if (n.id === id) return [n.id];
    const sub = findPath(n.children, id);
    if (sub.length) return [n.id, ...sub];
  }
  return [];
}

class Session {
  view = $state<View>("connect");
  conn = $state.raw<Connection | null>(null);

  /** The link to the server (connecting, pairing, keys, who the server is): the connection
   *  module's, with this session's show state opened and closed around it. */
  readonly link = new ServerLink(
    {
      open: (baseUrl, info, token) => this.begin(baseUrl, info, token),
      close: () => this.disconnect(),
    },
    creds,
    new LauncherKeys("oriel"),
  );

  get server(): ServerInfo | null {
    return this.link.server;
  }
  set server(v: ServerInfo | null) {
    this.link.server = v;
  }
  get baseUrl(): string {
    return this.link.baseUrl;
  }
  set baseUrl(v: string) {
    this.link.baseUrl = v;
  }
  get connecting(): boolean {
    return this.link.connecting;
  }
  get connectError(): string | null {
    return this.link.connectError;
  }
  set connectError(v: string | null) {
    this.link.connectError = v;
  }
  get pairing(): PairingNeeded | null {
    return this.link.pairing;
  }
  set pairing(v: PairingNeeded | null) {
    this.link.pairing = v;
  }
  get revoked(): boolean {
    return this.link.revoked;
  }

  // Playlists
  playlistTree = $state.raw<PlaylistTreeNode[]>([]);
  playlistId = $state<string | null>(null);
  playlist = $state.raw<PlaylistDetail | null>(null);

  // Centre
  open = $state.raw<OpenPresentation | null>(null);
  openLoading = $state(false);

  // Right column
  looks = $state.raw<Look[]>([]);
  clearGroups = $state.raw<ClearGroupEntry[]>([]);
  /** The active collection's macros (the bottom bin's Macros tab; macro actions name them). */
  macros = $state.raw<MacroEntry[]>([]);
  /** What was open before a prop was opened for editing (restored when editing ends). */
  private propBefore: OpenPresentation | null = null;

  // Editing
  editor = $state.raw<Editor | null>(null);
  undoState = $state<UndoState>({ undoLabel: null, redoLabel: null, busy: false });
  globalGroups = $state.raw<GlobalGroup[]>([]);
  renaming = $state<Renaming | null>(null);
  /** Set by the Reflow editor: sends waiting typing (undo waits for it). */
  reflowFlush: (() => Promise<void>) | null = null;
  /** Set by the Reflow editor: whether its typing is saved. */
  reflowStatus: (() => SaveStatus) | null = null;

  private unsubs: (() => void)[] = [];
  private openSeq = 0;
  private reopenSeq = 0;

  /** Where to connect first (`ServerLink.defaultAddress`). */
  defaultAddress(): string {
    return this.link.defaultAddress();
  }

  /** Follows a `vesper-oriel:` link (`link.ts`): its page, connecting first if need be. */
  followLink(url: string): Promise<boolean> {
    return followLink(url, {
      connected: () => this.view === "main" && !!this.conn,
      busy: () => this.connecting || !!this.pairing,
      connect: (address) => this.connect(address, true),
      setHash: (hash) => {
        if (typeof location !== "undefined" && location.hash !== hash) location.hash = hash;
      },
    });
  }

  /** Tries the default address once at startup; stays on the connect screen if it fails. */
  async autoConnect(): Promise<void> {
    await this.connect(this.defaultAddress(), true);
  }

  /** Connects to a server (the connect screen; `ServerLink.connect`). */
  connect(address: string, quiet = false, site?: { serverId: string; token: string | null }): Promise<void> {
    return this.link.connect(address, quiet, site);
  }

  /**
   * Connects Oriel to another server from the main view (a Codex box prompt's "Connect to
   * it"). The current connection stays until the new one is made: a failure becomes a notice
   * there. When the server needs pairing, Oriel goes to the connect screen for it. `codexBox`:
   * the site's Codex box (server ID), which takes this client's site key; `returnTo`: pair only
   * for the key, then connect to this address again.
   */
  async connectFromMain(address: string, opts: { codexBox?: string; returnTo?: string } = {}): Promise<void> {
    const from = this.conn;
    const site = opts.codexBox ? { serverId: opts.codexBox, token: this.siteKey(opts.codexBox) } : undefined;
    await this.connect(address, false, site);
    if (this.conn !== from) return;
    const pairing = this.pairing;
    if (pairing) {
      this.disconnect();
      this.pairing = { ...pairing, ...(opts.returnTo ? { returnTo: opts.returnTo } : {}) };
      return;
    }
    const err = this.connectError;
    this.connectError = null;
    if (err) from?.pushNotice("error", err);
  }

  /**
   * An Oriel on a show box itself (no key: the box trusts its own machine) pairs with the
   * site's Codex box for the site key its uploads and collection admin need there, then comes
   * back to this box.
   */
  async pairWithCodexBox(box: CodexBox): Promise<void> {
    const name = boxName(box);
    const address = await shell.askText(`Pair with ${name}`, box.addresses[0] ?? "", "Connect", "Address");
    if (!address) return;
    await this.connectFromMain(address, { codexBox: box.serverId, returnTo: this.link.address || this.baseUrl });
  }

  /**
   * This client's site key: the main server's, else the one it got at the site's Codex box
   * (`codexBox`, else the one this box follows). An Oriel on a show box itself connects
   * without a key.
   */
  siteKey(codexBox?: string | null): string | null {
    const own = this.server ? creds.token(this.server.id) : null;
    if (own) return own;
    const box = codexBox ?? siteState.codex?.sync?.serverId ?? null;
    return box ? creds.token(box) : null;
  }

  /** The name this computer pairs with. */
  computerName(): string {
    return this.link.computerName();
  }

  /** Remembers the name this computer pairs with (empty: the default again). */
  setComputerName(name: string): void {
    this.link.setComputerName(name);
  }

  /** Pairs with the code shown on the server, or (`null`) asks a site admin's approval. */
  pair(code: string | null): Promise<void> {
    return this.link.pair(code);
  }

  /** Stops waiting for approval and goes back to typing the code (after a wrong one). */
  retryCode() {
    this.link.retryCode();
  }

  cancelPairing() {
    this.link.cancelPairing();
  }

  disconnect() {
    for (const u of this.unsubs.splice(0)) u();
    this.conn?.stop();
    this.conn = null;
    presCache.use(null);
    this.editor = null;
    shell.reset();
    this.view = "connect";
    this.open = null;
    this.playlist = null;
    mediaState.reset();
  }

  /** Forget this server's token and go back to the connect screen. */
  forgetServer() {
    this.link.forgetServer();
  }

  /** Opens the connection (the link reached a server with a working key). */
  private begin(baseUrl: string, info: ServerInfo, token: string | null) {
    this.disconnect();
    // This window's site session at this server (an unlock or a sign-in), sent with the key.
    const conn = new Connection({ baseUrl, clientName: CLIENT_NAME, appName: APP_NAME, token, session: () => windowSessions.get(info.id) });
    this.conn = conn;
    const editor = new Editor(conn.rest);
    editor.notice = (text) => conn.pushNotice("info", text, "undo:putBack");
    this.editor = editor;
    // The slide or announcement triggered last (live moves on into announcement items too).
    const latest = new LatestLive();
    this.unsubs.push(
      // The Show page's documents: kept current for the whole connection.
      presCache.attach(conn),
      editor.undo.subscribe((s) => (this.undoState = s)),
      // A reconnect, or events the server dropped for this client (`resync`): read again.
      conn.onSynced((reconnect) => {
        if (reconnect) void this.refreshAll(true);
      }),
      conn.onDocumentChanged((kind, id, msg) => changes.emit({ type: "documentChanged", kind, id, msg })),
      conn.onCodexChanged((m) => changes.emit({ type: "codexChanged", parts: m.parts, collection: m.collection })),
      conn.onSiteChanged((m) => changes.emit({ type: "siteChanged", parts: m.parts })),
      conn.onSiteEvent((m) => changes.emit({ type: "siteEvent", event: m.event })),
      changes.on("documentChanged", (e) => void this.documentChanged(e.kind, e.id, e.msg)),
      siteState.attach(),
      mediaState.attach(),
      showDocsState.attach(),
      timersState.attach(),
      stageState.attach(),
      presence.attach(),
      sourcesState.attach(),
      audioInputsState.attach(),
      contentChoices.attach(),
      mediaAway.attach(),
      conn.status.subscribe((s) => {
        // The site removed this computer (its key revoked; the socket closed with 4003).
        if (s.phase === "revoked") queueMicrotask(() => this.conn === conn && void this.link.keyRevoked());
        // A token revoked while we were offline: the socket can never come back.
        if (s.phase === "reconnecting" && s.attempt > 0 && s.attempt % 4 === 0) void this.checkAuth();
      }),
      conn.show.subscribe((v) => this.followLive(latest.update(v?.state ?? null))),
    );
    conn.start();
    this.view = "main";
    void this.refreshAll(false);
  }

  private async checkAuth() {
    const conn = this.conn;
    if (!conn) return;
    try {
      const info = await conn.rest.serverInfo();
      if (info.auth === "unpaired" && this.conn === conn) await this.link.unpaired(info);
    } catch {
      /* still offline */
    }
  }

  // ---------------------------------------------------------------- documents

  async refreshAll(reconnect: boolean) {
    const conn = this.conn;
    if (!conn) return;
    const r = conn.rest;
    const results = await Promise.allSettled([
      r.libraries(),
      r.playlists(),
      r.looks(),
      r.clearGroups(),
      r.screens(),
      r.serverInfo(),
      r.mediaBins(),
      r.globalGroups(),
      r.macros(),
    ]);
    if (this.conn !== conn) return;
    const [libs, pls, looks, cgs, screens, info, bins, groups, macros] = results;
    if (macros.status === "fulfilled") this.macros = macros.value;
    if (groups.status === "fulfilled") this.globalGroups = groups.value;
    if (bins.status === "fulfilled") mediaState.setBins(bins.value);
    if (libs.status === "fulfilled") {
      libraryState.setLibraries(libs.value, true);
      void libraryState.loadLibrary();
    }
    if (pls.status === "fulfilled") {
      this.playlistTree = pls.value;
      const id = this.playlistId;
      // (After a collection switch the old playlist isn't there: not asked for again.)
      if (id && flatPlaylists(pls.value).some((p) => p.id === id)) void this.selectPlaylist(id, true);
      else if (id) {
        this.playlistId = null;
        this.playlist = null;
      }
    }
    if (bins.status === "fulfilled" || pls.status === "fulfilled") mediaState.pickAudioSource();
    void showDocsState.load();
    void timersState.load();
    void stageState.load(true);
    if (looks.status === "fulfilled") this.looks = looks.value;
    if (cgs.status === "fulfilled") this.clearGroups = cgs.value;
    if (screens.status === "fulfilled") {
      screensState.setScreens(screens.value);
    }
    if (info.status === "fulfilled") this.server = info.value;
    if (reconnect) void siteState.loadCodex();
    if (reconnect) void presCache.refreshAll();
    if (reconnect && this.open) void this.reopen();
    if (!reconnect) void this.revealLive();
    const failed = results.filter((x) => x.status === "rejected").length;
    if (failed && conn.socket.isOnline) conn.pushNotice("warning", `Could not load ${failed} list(s) from the server.`);
  }

  /**
   * Runs a `documentChanged` refetch (the core's, or an area module's) with the connection of
   * now. A failure becomes a notice (one per kind) instead of an unhandled rejection; `fn` drops
   * an answer that comes after a switch of server (`session.conn !== conn`).
   */
  async refetch(kind: DocumentKind, fn: (conn: Connection) => Promise<void>) {
    const conn = this.conn;
    if (!conn) return;
    try {
      await fn(conn);
    } catch (e) {
      // Called with `void`: a failed refetch must not become an unhandled rejection.
      if (this.conn === conn && conn.socket.isOnline)
        conn.pushNotice("warning", `Could not reload a changed ${kind} from the server: ${errorText(e)}`, `refetch:${kind}`);
    }
  }

  private documentChanged(kind: DocumentKind, id: string, msg?: DocumentChangedMessage) {
    return this.refetch(kind, (conn) => this.refetchChanged(conn, kind, id, msg));
  }

  /** Presentations this Oriel is deleting (their removal needs no notice). */
  private deleting = new Set<string>();

  /** Says why the open presentation went away when the removal named no client: the box shows
   *  another collection now, else it was deleted (on a show box, the Codex's deletions come
   *  through its mirror without the client). */
  private async removedNotice(conn: Connection, name: string | undefined, collection: string | null) {
    await siteState.loadCodex();
    if (this.conn !== conn) return;
    const now = siteState.codex?.collection ?? null;
    const what = `“${name ?? "The presentation"}”`;
    if (collection && now && now !== collection) conn.pushNotice("info", `${what} was closed: it isn't in the collection this box shows now.`);
    else conn.pushNotice("info", `${what} was deleted by another operator.`);
  }

  /** While this Oriel switches the box's collection: the old collection's libraries,
   * presentations and playlists aren't asked for again (they are gone); `fn`'s own refresh
   * reads the new ones once. */
  private switchingCollection = false;

  async collectionSwitch<T>(fn: () => Promise<T>): Promise<T> {
    this.switchingCollection = true;
    try {
      return await fn();
    } finally {
      this.switchingCollection = false;
    }
  }

  /** `documentChanged`'s refetch of the core's documents (the area modules refetch their own).
   * An answer that comes after a switch of server is dropped. */
  private async refetchChanged(conn: Connection, kind: DocumentKind, id: string, msg?: DocumentChangedMessage) {
    const fresh = async <T,>(p: Promise<T>): Promise<T | undefined> => {
      const v = await p;
      return this.conn === conn ? v : undefined;
    };
    switch (kind) {
      case "presentation":
        if (msg?.change === "removed") {
          const wasOpen = this.open?.presentation.id === id;
          const name = this.open?.presentation.name;
          this.forgetPresentation(id);
          // An edit names its client. A removal without one is the box showing another
          // collection now, or (on a show box) a deletion the Codex mirror passed on.
          if (wasOpen && !this.deleting.has(id)) {
            if (msg.clientId && msg.clientId !== this.editor?.clientId)
              conn.pushNotice("info", `“${name ?? "The presentation"}” was deleted by another operator.`);
            else if (!msg.clientId) void this.removedNotice(conn, name, msg.collection ?? null);
          }
        } else if (this.open?.presentation.id === id) void this.reopen();
        if (this.switchingCollection) break;
        void libraryState.loadLibrary();
        if (this.playlistId) void this.selectPlaylist(this.playlistId, true);
        break;
      case "library": {
        if (this.switchingCollection) break;
        const libs = await fresh(conn.rest.libraries());
        if (!libs) return;
        libraryState.libraries = libs;
        if (libraryState.libraryId && !libraryState.libraries.some((l) => l.id === libraryState.libraryId)) libraryState.libraryId = libraryState.libraries[0]?.id ?? null;
        void libraryState.loadLibrary();
        break;
      }
      case "playlistNode": {
        if (this.switchingCollection) break;
        const tree = await fresh(conn.rest.playlists());
        if (!tree) return;
        this.playlistTree = tree;
        if (this.playlistId) void this.selectPlaylist(this.playlistId, true);
        mediaState.playlistsChanged(id);
        break;
      }
      case "globalGroup": {
        const groups = await fresh(conn.rest.globalGroups());
        if (groups) this.globalGroups = groups;
        break;
      }
      case "look": {
        const looks = await fresh(conn.rest.looks());
        if (looks) this.looks = looks;
        break;
      }
      case "clearGroup": {
        const cgs = await fresh(conn.rest.clearGroups());
        if (cgs) this.clearGroups = cgs;
        break;
      }
      case "macro": {
        const ms = await fresh(conn.rest.macros());
        if (ms) this.macros = ms;
        break;
      }
      case "screen": {
        const screens = await fresh(conn.rest.screens());
        if (screens) screensState.setScreens(screens);
        break;
      }
      // timer, message, prop, theme, stageLayout, mediaBin, mediaAsset: their area modules.
    }
  }

  // ---------------------------------------------------------------- props and stage layouts

  /** Shows a prop or stage layout in the Edit view as a one-slide document (prop-document
   * mode); what was open comes back when editing ends (`closeProp`). */
  showOneSlide(p: Presentation, stageLayout = false, theme = false) {
    if (!this.open?.prop) this.propBefore = this.open;
    this.openSeq++;
    this.open = { presentation: p, slides: flattenSlides(p), playlistItem: null, prop: true, ...(stageLayout ? { stageLayout: true } : {}), ...(theme ? { theme: true } : {}) };
    shell.go("edit");
  }

  /** A prop or stage layout changed (after its list was reloaded): the one open in the Edit
   * view is reloaded, or closed when it was removed. */
  oneSlideChanged(id: string, msg?: DocumentChangedMessage) {
    if (!this.open?.prop || this.open.presentation.id !== id) return;
    if (msg?.change === "removed") this.closeProp();
    else void this.reopen();
  }

  /** Ends prop editing: the presentation that was open comes back. */
  closeProp() {
    if (!this.open?.prop) return;
    const before = this.propBefore;
    this.propBefore = null;
    this.open = before;
    if (shell.route === "edit") shell.go("show");
    if (before) void this.reopen();
  }

  // ---------------------------------------------------------------- playlists and presentations

  async selectPlaylist(id: string, keepOpen = false) {
    const conn = this.conn;
    if (!conn) return;
    if (!keepOpen) showView.listSource = "playlist";
    this.playlistId = id;
    try {
      const p = await conn.rest.playlist(id);
      if (this.playlistId === id) this.playlist = p;
      // Another campus's version waits for a choice: ask, the first time it is opened.
      if (this.playlistId === id && !keepOpen) contentChoices.opened(id);
    } catch (e) {
      if (e instanceof ApiRequestError && e.code === "notFound") {
        this.playlistId = null;
        this.playlist = null;
      } else conn.pushNotice("error", `Could not load the playlist: ${errorText(e)}`);
    }
  }

/**
   * Opens a presentation in the grid (does not trigger anything). `quiet`: no notices (and no
   * dialog). `ask`: the operator opened it by hand (the library, Edit or Reflow), so another
   * campus's version that waits for a choice asks, the first time. Live following and a slide
   * click don't ask: the dialog would take the show keys mid-service; the badge stays.
   */
  async openPresentation(id: string, playlistItem: PlaylistItemRef | null = null, opts: { quiet?: boolean; ask?: boolean } = {}) {
    const conn = this.conn;
    if (!conn) return;
    const quiet = !!opts.quiet;
    const ask = !quiet && !!opts.ask;
    const seq = ++this.openSeq;
    if (this.open?.prop) this.propBefore = null;
    showView.selectedPresentationId = playlistItem ? null : id;
    showView.selectedItemId = playlistItem?.item ?? null;
    if (this.open?.presentation.id === id) {
      this.open = { ...this.open, playlistItem };
      if (ask) contentChoices.opened(id);
      return;
    }
    this.openLoading = true;
    try {
      const p = await conn.rest.presentation(id);
      if (seq !== this.openSeq) return;
      this.open = { presentation: p, slides: flattenSlides(p), playlistItem };
      if (ask) contentChoices.opened(id);
    } catch (e) {
      if (seq !== this.openSeq) return;
      // A newer Vesper's document can't be read here: say so (opened by hand).
      if (ask && contentChoices.of(id)?.type === "held") return void contentChoices.show(id);
      const f = openFailure(e, quiet);
      if (f.missing) this.forgetPresentation(id);
      if (f.notice) conn.pushNotice(f.notice.level, f.notice.message);
    } finally {
      if (seq === this.openSeq) this.openLoading = false;
    }
  }

  /** A presentation is gone: drop the selection and the open view that point at it. */
  private forgetPresentation(id: string) {
    if (showView.selectedPresentationId === id) showView.selectedPresentationId = null;
    const item = this.playlist?.items.find((i) => i.id === showView.selectedItemId);
    if (item?.kind.type === "presentation" && item.kind.presentation.id === id) showView.selectedItemId = null;
    if (this.open?.presentation.id === id) {
      this.open = null;
      if (shell.route === "edit" || shell.route === "reflow") shell.go("show");
    }
  }

  /** Refetches the open presentation (after an edit). */
  async reopen() {
    const conn = this.conn;
    const cur = this.open;
    if (!conn || !cur) return;
    // Overlapping refetches (an edit's, then its documentChanged's): the last one asked for
    // wins, even when an earlier one answers after it.
    const seq = ++this.reopenSeq;
    try {
      const p = await conn.rest.presentation(cur.presentation.id);
      if (seq !== this.reopenSeq || this.conn !== conn) return;
      if (this.open?.presentation.id === p.id) this.open = { ...this.open, presentation: p, slides: flattenSlides(p) };
    } catch (e) {
      // Deleted meanwhile: let go of it quietly. Offline: keep what we have.
      if (openFailure(e, true).missing) this.forgetPresentation(cur.presentation.id);
    }
  }

  /**
   * On startup, show what is live: open its presentation and, when it came from a playlist,
   * open that playlist (and the folders around it) in the sidebar.
   */
  private async revealLive() {
    const conn = this.conn;
    if (!conn || this.open) return;
    if (!conn.show.current) await new Promise<void>((r) => setTimeout(r, 300));
    const slide = new LatestLive().update(conn.show.current?.state ?? null);
    if (!slide || this.open || this.conn !== conn) return;
    if (slide.playlist) {
      const path = findPath(this.playlistTree, slide.playlist.playlist);
      for (const id of path.slice(0, -1)) showView.expandedFolders[id] = true;
      if (path.length) {
        showView.listSource = "playlist";
        await this.selectPlaylist(slide.playlist.playlist, true);
      }
    }
    // Quiet: the live slide may belong to a presentation deleted while it was on screen.
    await this.openPresentation(slide.presentation, slide.playlist, { quiet: true });
  }

  private lastLivePresentation: string | null = null;

  /**
   * When the live slide moves on to another presentation of the playlist the grid shows
   * (next past the last slide), follow it, as operators expect.
   */
  private followLive(slide: { presentation: string; playlist: PlaylistItemRef | null } | null) {
    const prev = this.lastLivePresentation;
    this.lastLivePresentation = slide?.presentation ?? null;
    if (!slide || slide.presentation === prev) return;
    // Not while the operator edits it (Edit, Reflow, a song in Edit on the Library page): the
    // editor follows the open presentation and would jump to the next song mid-typing.
    if (shell.route === "edit" || shell.route === "reflow" || shell.pageEditing) return;
    const open = this.open;
    if (!open || !slide.playlist || open.presentation.id !== prev) return;
    if (open.playlistItem?.playlist !== slide.playlist.playlist) return;
    if (open.presentation.id !== slide.presentation) void this.openPresentation(slide.presentation, slide.playlist);
  }

  // ---------------------------------------------------------------- commands

  /** Sends a command; failures become a toast instead of an exception. */
  async run(c: Command): Promise<boolean> {
    const conn = this.conn;
    if (!conn) return false;
    try {
      await conn.command(c);
      return true;
    } catch (e) {
      if (e instanceof CommandError && e.code === "conflict" && (c.type === "next" || c.type === "prev")) {
        conn.pushNotice("info", c.type === "next" ? "Nothing to go to next. Click a slide first." : "Nothing before this slide.");
      } else if (e instanceof CommandError && e.code === "notImplemented") {
        conn.pushNotice("info", "This server does not support that yet.");
      } else {
        conn.pushNotice("error", errorText(e));
      }
      return false;
    }
  }

  triggerSlide(s: GridSlide) {
    const open = this.open;
    if (!open) return;
    return this.run({
      type: "triggerSlide",
      presentation: open.presentation.id,
      slide: s.id,
      ...(open.playlistItem ? { playlistItem: open.playlistItem } : {}),
    });
  }

  /** Switches audience or stage screens on or off (toolbar toggles, Ctrl+1 / Ctrl+2). */
  toggleScreens(role: "audience" | "stage") {
    const on = this.showState?.screensEnabled?.[role] ?? true;
    return this.run({ type: "setScreensEnabled", role, enabled: !on });
  }

  // ---------------------------------------------------------------- editing

  /** Runs an edit; a failure becomes a toast. */
  async edit<T>(what: string, fn: (e: Editor) => Promise<T>): Promise<T | null> {
    const e = this.editor;
    const conn = this.conn;
    if (!e || !conn) return null;
    try {
      return await fn(e);
    } catch (err) {
      conn.pushNotice("error", `${what} failed: ${errorText(err)}`);
      return null;
    }
  }

  /**
   * Sends the Reflow editor's waiting typing (waiting up to `ms`) and says whether all of it is
   * saved: "offline", "locked" or "conflict" keep it waiting, "saving" took longer than `ms`.
   * Before Oriel closes itself (Close and update).
   */
  async saveEdits(ms = 5_000): Promise<SaveStatus> {
    const flush = this.reflowFlush;
    if (!flush) return "saved";
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([flush().catch(() => {}), new Promise<void>((r) => (timer = setTimeout(r, ms)))]);
    clearTimeout(timer);
    return this.reflowStatus?.() ?? "saved";
  }

  async undo() {
    await this.reflowFlush?.().catch(() => {});
    const conn = this.conn;
    const e = this.editor;
    if (!e || !conn) return;
    try {
      await e.undo.undo();
    } catch (err) {
      conn.pushNotice("error", `Could not undo: ${errorText(err)}`);
    }
  }

  async redo() {
    await this.reflowFlush?.().catch(() => {});
    const conn = this.conn;
    const e = this.editor;
    if (!e || !conn) return;
    try {
      await e.undo.redo();
    } catch (err) {
      conn.pushNotice("error", `Could not redo: ${errorText(err)}`);
    }
  }

  /** File ▸ New Presentation: asks for a name, creates it in the selected library, opens Reflow. */
  async newPresentation() {
    if (!shell.closeDialogs()) return;
    const name = await shell.askText("New Presentation", "Untitled", "Create");
    if (!name) return;
    let library = libraryState.libraryId ?? libraryState.libraries[0]?.id ?? null;
    if (!library) {
      const l = await this.edit("New library", (e) => e.createLibrary("Library"));
      library = l?.id ?? null;
    }
    const r = await this.edit("New presentation", (e) => e.createPresentation(name, library));
    if (!r) return;
    if (library) await libraryState.selectLibrary(library);
    await this.openPresentation(r.id);
    shell.setMode("reflow");
  }

  async newLibrary() {
    shell.closeDialogs();
    const r = await this.edit("New library", (e) => e.createLibrary("New Library"));
    if (!r) return;
    libraryState.libraries = (await this.conn?.rest.libraries()) ?? libraryState.libraries;
    await libraryState.selectLibrary(r.id);
    this.renaming = { kind: "library", id: r.id };
  }

  async newPlaylist(folder = false, parent: string | null = null) {
    shell.closeDialogs();
    const r = await this.edit(folder ? "New folder" : "New playlist", (e) =>
      e.createPlaylist(folder ? "New Folder" : "New Playlist", folder, parent),
    );
    if (!r) return;
    this.playlistTree = (await this.conn?.rest.playlists()) ?? this.playlistTree;
    if (parent) showView.expandedFolders[parent] = true;
    if (!folder) await this.selectPlaylist(r.id);
    this.renaming = { kind: "playlist", id: r.id };
  }

  /** Commits an inline rename. */
  async rename(r: Renaming, from: string, to: string) {
    this.renaming = null;
    const name = to.trim();
    if (!name || name === from) return;
    switch (r.kind) {
      case "library":
        await this.edit("Rename", (e) => e.renameLibrary(r.id, from, name));
        break;
      case "presentation":
        await this.edit("Rename", (e) => e.renamePresentation(r.id, name));
        break;
      case "playlist":
        await this.edit("Rename", (e) => e.renamePlaylist(r.id, from, name));
        break;
      case "item": {
        const pl = this.playlist;
        const it = pl?.items.find((i) => i.id === r.id);
        if (!pl || !it) return;
        await this.edit("Rename", (e) => e.editPlaylist(pl.id, "Rename", [{ type: "setItem", item: it.id, name }]));
        break;
      }
    }
  }

  async deleteLibrary(id: string) {
    const l = libraryState.libraries.find((x) => x.id === id);
    if (!l) return;
    if (l.presentationCount > 0) {
      this.conn?.pushNotice("info", `“${l.name}” still holds ${l.presentationCount} presentation(s). Delete or move them first.`);
      return;
    }
    const a = await shell.askDelete({ title: "Delete Library", message: `Delete the library “${l.name}”?`, campuses: contentChoices.syncedTo() });
    if (!a) return;
    await this.edit("Delete library", (e) => e.deleteLibrary(id, deleteQuery(a)));
  }

  async deletePresentation(id: string, name: string) {
    const a = await shell.askDelete({
      title: "Delete Presentation",
      message: `Delete “${name}”? Playlist items that use it will show it as missing.`,
      campuses: contentChoices.syncedTo(),
    });
    if (!a) return;
    this.deleting.add(id);
    const ok = await this.edit("Delete presentation", (e) => e.deletePresentation(id, deleteQuery(a))).finally(() => setTimeout(() => this.deleting.delete(id), 5000));
    if (ok !== null && this.open?.presentation.id === id) {
      this.open = null;
      shell.setMode("show");
    }
  }

  async movePresentation(id: string, from: string | null, to: string) {
    await this.edit("Move", (e) => e.movePresentation(id, from, to));
  }

  async duplicatePresentation(id: string) {
    await this.edit("Duplicate", (e) => e.duplicatePresentation(id));
  }

  /** Deletes a playlist or folder. A folder holding anything asks what happens to it (up a
   * level, the trash with it, or into another folder); synced playlists (their own switch, apart
   * from the collection's songs and media) ask only here or everywhere. */
  async deletePlaylist(id: string, name: string, folder: boolean) {
    const node = folder ? findNode(this.playlistTree, id) : null;
    const kids = node?.children ?? [];
    const a = await shell.askDelete({
      title: folder ? "Delete Folder" : "Delete Playlist",
      message: folder ? `Delete the folder “${name}”?` : `Delete the playlist “${name}”?`,
      campuses: contentChoices.playlistsSyncedTo(),
      ...(kids.length ? { contents: { holder: "playlistFolder" as const, what: `It holds ${holdsText(kids)}.`, targets: folderTargets(this.playlistTree, id) } } : {}),
    });
    if (!a) return;
    await this.edit("Delete", (e) => e.deletePlaylist(id, folder, deleteQuery(a)));
    if (this.playlistId === id) {
      this.playlistId = null;
      this.playlist = null;
    }
  }

  async duplicatePlaylist(id: string) {
    await this.edit("Duplicate", (e) => e.duplicatePlaylist(id));
  }

  /** Adds a presentation to a playlist after `after` (undefined = at the end). */
  async addToPlaylist(playlistId: string, p: { id: string; name: string }, after?: string | null) {
    let at = after;
    if (at === undefined) {
      const items = playlistId === this.playlist?.id ? this.playlist.items : (await this.conn?.rest.playlist(playlistId))?.items;
      at = items?.[items.length - 1]?.id ?? null;
    }
    const item: PlaylistItem = { id: uuid(), kind: { type: "presentation", presentation: { id: p.id, name: p.name } } };
    await this.edit("Add to playlist", (e) =>
      e.editPlaylist(playlistId, "Add to Playlist", [{ type: "addItem", item, ...(at ? { after: at } : {}) }]),
    );
  }

  async addHeader(playlistId: string, after?: string | null) {
    const h = await shell.askHeader("Add Header", "Header");
    if (!h) return;
    let at = after;
    if (at === undefined) at = this.playlist?.items[this.playlist.items.length - 1]?.id ?? null;
    const item: PlaylistItem = { id: uuid(), kind: { type: "header", name: h.name, color: h.color } };
    await this.edit("Add header", (e) => e.editPlaylist(playlistId, "Add Header", [{ type: "addItem", item, ...(at ? { after: at } : {}) }]));
  }

  async editHeader(it: PlaylistItemDetail) {
    const pl = this.playlist;
    if (!pl || it.kind.type !== "header") return;
    const h = await shell.askHeader("Edit Header", it.kind.name ?? "", it.kind.color ?? undefined);
    if (!h) return;
    await this.edit("Edit header", (e) => e.editPlaylist(pl.id, "Edit Header", [{ type: "setItem", item: it.id, name: h.name, color: h.color }]));
  }

  async moveItem(itemId: string, after: string | null) {
    const pl = this.playlist;
    if (!pl || itemId === after) return;
    await this.edit("Move", (e) => e.editPlaylist(pl.id, "Move", [{ type: "moveItem", item: itemId, ...(after ? { after } : {}) }]));
  }

  async removeItem(it: PlaylistItemDetail) {
    const pl = this.playlist;
    if (!pl) return;
    if (!(await shell.confirm("Remove Item", `Remove “${it.displayName}” from “${pl.name}”?`, "Remove"))) return;
    await this.edit("Remove", (e) => e.editPlaylist(pl.id, "Remove from Playlist", [{ type: "removeItem", item: it.id }]));
  }

  async duplicateItem(it: PlaylistItemDetail) {
    const pl = this.playlist;
    if (!pl) return;
    const item: PlaylistItem = { id: uuid(), kind: it.kind, enabled: it.enabled, ...(it.name ? { name: it.name } : {}) };
    await this.edit("Duplicate", (e) => e.editPlaylist(pl.id, "Duplicate", [{ type: "addItem", after: it.id, item }]));
  }

  /** Shows a playlist item's presentation in its library. */
  async revealInLibrary(presentationId: string) {
    const p = (await this.conn?.rest.presentations())?.find((x) => x.id === presentationId);
    if (!p?.library) {
      this.conn?.pushNotice("info", "That presentation is not in a library.");
      return;
    }
    await libraryState.selectLibrary(p.library);
    showView.selectedPresentationId = p.id;
    void this.openPresentation(p.id);
  }

  /** The show state right now (no subscription). */
  get showState() {
    return this.conn ? get(this.conn.show)?.state ?? null : null;
  }
}

export const session = new Session();
