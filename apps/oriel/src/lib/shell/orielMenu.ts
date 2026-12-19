// The Oriel menu's content (the canvas's two-pane menu: File, Edit, View, Import, Export,
// Settings, Help), built from what Oriel and the server can do. Plain TypeScript, unit tested;
// OrielMenu.svelte renders it. No Open, Save or Save As: the server saves every edit. Items for
// later features are shown disabled with "coming later", never as a mock.
//
// Every command of the old menu bar and toolbar is here, on the header or on a page: Search is
// the Library page (Ctrl+F), Look is the header's Look picker, Status is the connection pill,
// the stage screens' themes (and making and editing them) are in each look on the Screens &
// Looks page, the stage message on the Show page's Stage tab.

import type { MenuDef, MenuItem } from "./menu";
import { PAGES, type Mode, type Route } from "./pages";
import { shortcutLabel, type AppActionId } from "./shortcuts";
import { EDIT_KEYS, type EditCommand } from "./editTargets.svelte";

export const LATER = "coming later";
/** Why the imports that write into the Library are off while it is read only. */
export const LIBRARY_READ_ONLY = "The Library is read only now: the Codex can't be reached or isn't ready yet";

/** What the menu shows (state) and runs (actions). */
export interface OrielMenuContext {
  appName: string;
  desktop: boolean;
  route: Route;
  /** True when the server can show this route (capabilities). */
  available: (r: Route) => boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  undoBusy: boolean;
  audienceOn: boolean;
  stageOn: boolean;
  continuous: boolean;
  slideView: "grid" | "text" | "list";
  mediaVisible: boolean;
  /** The Edit menu's Cut … Select All on the focused view (`editTargets`). */
  edit: { can: (cmd: EditCommand) => boolean; run: (cmd: EditCommand) => void };
  /** The server has the update channel (Site ▸ Updates, with the Launcher). */
  updates: boolean;
  /** Why this user may not back up the Codex / import Codex export files (the Codex's package
   *  settings and the user's site role), or null. */
  packageRefusal?: { backup: string | null; import: string | null };
  /** The Library is read only here now (the Library's connection card: not connected, the
   *  site's Codex unreachable or this box still joining it): the imports that write into it
   *  are refused. */
  libraryReadOnly?: boolean;
  act: {
    app: (id: AppActionId) => void;
    newPlaylistFolder: () => void;
    newLibrary: () => void;
    setSlideView: (v: "grid" | "text" | "list") => void;
    toggleContinuous: () => void;
    liveOutput: () => void;
    fullScreen: () => void;
    resetLayout: () => void;
    settings: (section: string) => void;
    shortcuts: () => void;
    diagnostics: () => void;
    about: () => void;
    disconnect: () => void;
    /** Import ▸ PowerPoint / Keynote / Google Slides…. */
    importSlides: () => void;
    /** Import ▸ Media Files…: the Library's media import. */
    importMedia: () => void;
    /** Settings ▸ Check for Updates…: Site ▸ Updates. */
    checkUpdates: () => void;
    /** Vesper packages: Back Up Codex…, Package Playlist…, Import ▸ Codex Export File…. */
    packages: (what: "collection" | "playlist" | "import") => void;
    /** File ▸ Send to…: the open playlist to another Vesper's Codex. */
    sendTo: () => void;
    /** File ▸ Open from…: items from another Codex of the site into this one. */
    openFrom: () => void;
    /** Import ▸ ProPresenter Library… (desktop only): a ProPresenter library on this computer
     *  into a Codex (`state/ppImport`). `collectionName`: the collection to import into (an
     *  existing one of that name, else a new one so named; the setup wizard's). */
    importProPresenter: (opts?: { collectionName?: string }) => void;
    /** File ▸ Print… and Export's slides and order of service (the export dialog). */
    exportDialog: (kind: "pdf" | "images" | "order" | "print") => void;
  };
}

/** What the Import menu needs: the Oriel menu's Import pane, and the Library's Import button
 * (`importItems`, the one source of both). */
export type ImportMenuContext = Pick<OrielMenuContext, "desktop" | "available" | "packageRefusal" | "libraryReadOnly"> & {
  act: Pick<OrielMenuContext["act"], "app" | "importSlides" | "importMedia" | "packages" | "importProPresenter">;
};

type Item = Extract<MenuItem, { type: "item" }>;
const sep: MenuItem = { type: "separator" };
const header = (label: string): MenuItem => ({ type: "header", label });

/** The item makers both menus use. */
function makers(c: { desktop: boolean; act: { app: (id: AppActionId) => void } }) {
  const item = (id: string, label: string, opts: Partial<Item> = {}): MenuItem => ({ type: "item", id, label, ...opts });
  const later = (id: string, label: string): MenuItem => item(id, label, { disabled: true, note: LATER, title: `${label.replace(/…$/, "")}: ${LATER}` });
  const app = (id: string, label: string, action: AppActionId, opts: Partial<Item> = {}): MenuItem =>
    item(id, label, { shortcut: shortcutLabel(action, c.desktop), run: () => c.act.app(action), ...opts });
  /** A package item refused to this user: disabled, with the reason and a short note. */
  const refused = (why: string | null | undefined): Partial<Item> =>
    why ? { disabled: true, title: why, note: why.startsWith("Only the site's admins") ? "admins only" : "not for viewers" } : {};
  return { item, later, app, refused };
}

/** The Import menu: every import Oriel has (the Oriel menu's Import pane and the Library's
 * Import button show exactly these). */
export function importItems(c: ImportMenuContext): MenuItem[] {
  const { item, later, app, refused } = makers(c);
  /** A row that writes into the Library, while it is read only: disabled, with the reason. */
  const writes = (): Partial<Item> => (c.libraryReadOnly ? { disabled: true, title: LIBRARY_READ_ONLY } : {});
  return [
    app("lyrics", "Lyrics from Text…", "newPresentation", { shortcut: undefined, title: "A new presentation opens in Reflow: type or paste the lyrics", ...writes() }),
    app("chordpro", "ChordPro Song…", "importChordPro", { title: "A song with chords from a .cho / .chordpro / .pro file or pasted text", ...writes() }),
    item("media-files", "Media Files…", {
      disabled: false,
      title: "Images, videos and sounds into the Codex (the Library's media import)",
      run: c.act.importMedia,
      ...writes(),
      ...(c.available("library") ? {} : { disabled: true, title: PAGES[1]!.missing }),
    }),
    item("codex-import", "Codex Export File…", { title: "A .vespercollection or .vesperplaylist file: checked, previewed, then imported", run: () => c.act.packages("import"), ...refused(c.packageRefusal?.import) }),
    // Desktop only: it reads the library's files on this computer.
    ...(c.desktop
      ? [
          item("propresenter", "ProPresenter Library…", {
            title: "A ProPresenter library on this computer: pick what to bring over, with its media, into a Codex",
            run: () => c.act.importProPresenter(),
            ...refused(c.packageRefusal?.import),
          }),
        ]
      : []),
    sep,
    app("songselect", "Song from SongSelect…", "importSongSelect", { title: "Songs downloaded from CCLI SongSelect (lyrics .txt, ChordPro, .usr) or pasted SongSelect lyrics", ...writes() }),
    later("word", "Lyrics from Word…"),
    item("pptx", "PowerPoint / Keynote / Google Slides…", {
      title: "A .pptx into the Codex, editable where possible (Keynote and Google Slides: export as .pptx first)",
      run: c.act.importSlides,
      ...writes(),
    }),
    later("pdf", "PDF…"),
    later("other-app", "Library from Another App…"),
    later("bible-import", "Bible Translation…"),
  ];
}

export function orielMenu(c: OrielMenuContext): MenuDef[] {
  const { item, later, app, refused } = makers(c);
  const edit = (id: string, label: string, cmd: EditCommand): MenuItem => {
    const ok = c.edit.can(cmd);
    return item(id, label, { shortcut: EDIT_KEYS[cmd], disabled: !ok, title: ok ? undefined : `Nothing to ${label.toLowerCase()} here`, run: () => c.edit.run(cmd) });
  };
  const mode = (m: Mode, label: string, action: AppActionId) => app(`v-${m}`, label, action, { checked: c.route === m });
  const page = (id: (typeof PAGES)[number]["id"], label: string) => {
    const def = PAGES.find((p) => p.id === id)!;
    const ok = c.available(id);
    return app(`p-${id}`, label, def.action, { checked: c.route === id, disabled: !ok, title: ok ? undefined : def.missing });
  };

  return [
    {
      id: "file",
      label: "File",
      items: [
        app("new-pres", "New Presentation…", "newPresentation"),
        app("new-playlist", "New Playlist…", "newPlaylist"),
        item("new-folder", "New Playlist Folder…", { run: c.act.newPlaylistFolder }),
        item("new-library", "New Library…", { run: c.act.newLibrary }),
        sep,
        item("package", "Package Playlist…", { title: "The open playlist with its presentations and media in one file", run: () => c.act.packages("playlist") }),
        item("send-to", "Send to…", { title: "The open playlist with what it uses, to another Vesper's Codex", run: c.act.sendTo }),
        item("open-from", "Open from…", { title: "Presentations and playlists from another Codex of the site, copied into this one", run: c.act.openFrom }),
        item("print", "Print…", { title: "The open presentation's slides or the playlist's order of service", run: () => c.act.exportDialog("print") }),
        sep,
        item("disconnect", "Disconnect / Switch Server", { run: c.act.disconnect }),
      ],
    },
    {
      id: "edit",
      label: "Edit",
      items: [
        app("undo", c.undoLabel ? `Undo ${c.undoLabel}` : "Undo", "undo", {
          disabled: !c.undoLabel || c.undoBusy,
          title: c.undoLabel ? undefined : "Nothing to undo",
        }),
        app("redo", c.redoLabel ? `Redo ${c.redoLabel}` : "Redo", "redo", {
          disabled: !c.redoLabel || c.undoBusy,
          title: c.redoLabel ? undefined : "Nothing to redo",
        }),
        sep,
        edit("cut", "Cut", "cut"),
        edit("copy", "Copy", "copy"),
        edit("paste", "Paste", "paste"),
        edit("duplicate", "Duplicate", "duplicate"),
        edit("delete", "Delete", "delete"),
        edit("select-all", "Select All", "selectAll"),
        sep,
        app("find", "Find in Library…", "findInLibrary", { disabled: !c.available("library"), title: c.available("library") ? undefined : PAGES[1]!.missing }),
      ],
    },
    {
      id: "view",
      label: "View",
      items: [
        mode("show", "Show", "viewShow"),
        mode("edit", "Edit", "viewEdit"),
        mode("reflow", "Reflow", "viewReflow"),
        sep,
        page("bible", "Bible"),
        page("library", "Library"),
        page("timers", "Timers"),
        page("screens", "Screens & Looks"),
        page("site", "Site Management"),
        sep,
        app("media-bin", "Media Bin", "toggleMediaBin", { checked: c.mediaVisible }),
        app("larger", "Larger Thumbnails", "thumbLarger"),
        app("smaller", "Smaller Thumbnails", "thumbSmaller"),
        header("Slides as"),
        item("sv-grid", "Grid", { checked: c.slideView === "grid", run: () => c.act.setSlideView("grid") }),
        item("sv-text", "Text", { checked: c.slideView === "text", run: () => c.act.setSlideView("text") }),
        item("sv-list", "List", { checked: c.slideView === "list", run: () => c.act.setSlideView("list") }),
        sep,
        item("continuous", "Continuous Playlist", {
          checked: c.continuous,
          title: "At the end of a presentation, Next moves on to the next playlist item",
          run: c.act.toggleContinuous,
        }),
        app("audience", "Audience Screens", "toggleAudience", { checked: c.audienceOn }),
        app("stage", "Stage Screens", "toggleStage", { checked: c.stageOn }),
        item("live", "Live Output…", { run: c.act.liveOutput }),
        sep,
        item("fullscreen", "Full Screen", { shortcut: "F11", run: c.act.fullScreen }),
        item("reset-layout", "Reset Panel Sizes", { run: c.act.resetLayout }),
      ],
    },
    {
      id: "import",
      label: "Import",
      items: importItems(c),
    },
    {
      id: "export",
      label: "Export",
      items: [
        item("codex-backup", "Back Up Codex…", { title: "The collection this Vesper shows, with its media, in one file", run: () => c.act.packages("collection"), ...refused(c.packageRefusal?.backup) }),
        sep,
        item("pdf-out", "Presentation as PDF…", { run: () => c.act.exportDialog("pdf") }),
        item("images-out", "Presentation as Images…", { run: () => c.act.exportDialog("images") }),
        later("video-out", "Presentation as Video…"),
        sep,
        item("order", "Playlist as Order of Service…", { run: () => c.act.exportDialog("order") }),
        item("package-out", "Package Playlist…", { title: "The open playlist with its presentations and media in one file", run: () => c.act.packages("playlist") }),
      ],
    },
    {
      id: "settings",
      label: "Settings",
      items: [
        item("s-general", "General…", { shortcut: shortcutLabel("settings", c.desktop), run: () => c.act.settings("General") }),
        page("screens", "Screens & Looks…"),
        item("s-audio", "Audio…", { run: () => c.act.settings("Audio") }),
        item("s-captions", "Captions…", { run: () => c.act.settings("Captions") }),
        item("s-keyboard", "Keyboard Shortcuts…", { run: c.act.shortcuts }),
        item("s-network", "Network & IDN…", { run: () => c.act.settings("Network") }),
        item("s-streaming", "Recording & Streaming…", { run: () => c.act.settings("Streaming") }),
        item("s-media", "Media Preparation…", { run: () => c.act.settings("Media") }),
        later("s-labels", "Slide Labels…"),
        item("s-ccli", "Licenses (CCLI)…", { run: () => c.act.settings("Ccli") }),
        item("s-packages", "Backup & Import…", { title: "Who may back up the Codex and import Codex export files", run: () => c.act.settings("Packages") }),
        sep,
        item("updates", "Check for Updates…", {
          disabled: !c.updates || !c.available("site"),
          title: c.updates && c.available("site") ? "Site ▸ Updates" : "Updates come through the Vesper Launcher: this server has no update channel",
          run: c.act.checkUpdates,
        }),
      ],
    },
    {
      id: "reports",
      label: "Reports",
      items: [item("r-ccli", "CCLI Usage…", { run: () => c.act.settings("Reports") })],
    },
    {
      id: "help",
      label: "Help",
      items: [
        item("h-shortcuts", "Keyboard Shortcuts", { shortcut: "?", run: c.act.shortcuts }),
        item("h-diagnostics", "Diagnostics…", { run: c.act.diagnostics }),
        later("h-help", `${c.appName} Help`),
        sep,
        item("h-about", `About ${c.appName}`, { run: c.act.about }),
      ],
    },
  ];
}
