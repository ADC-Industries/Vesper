// Tauri-only features. Everything here degrades to "not available" in a plain browser.

export interface DiscoveredServer {
  id: string;
  name: string;
  /** The name of the site the server runs (null: none of its own). */
  site?: string | null;
  version: string;
  protocolVersion: number;
  baseUrl: string | null;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** mDNS discovery through the shell's `discover_servers` command (empty in a browser). */
export async function discoverServers(timeoutMs = 1500): Promise<DiscoveredServer[]> {
  if (!isTauri()) return [];
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<DiscoveredServer[]>("discover_servers", { timeoutMs });
}

/** The middle of Oriel's window on the desktop in physical pixels (the server's display
 * positions are physical), from the desktop shell; null in a browser or where the window
 * system doesn't say (Wayland: no position, reported as the origin). */
export async function windowCentre(): Promise<{ x: number; y: number } | null> {
  if (!isTauri()) return null;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    const [p, s] = await Promise.all([w.outerPosition(), w.outerSize()]);
    if (p.x === 0 && p.y === 0) return null;
    return { x: p.x + s.width / 2, y: p.y + s.height / 2 };
  } catch {
    return null;
  }
}

/** A file in the user's Downloads folder (the shell's `downloads_list`). */
export interface DownloadFile {
  name: string;
  size: number;
  modifiedMs: number;
}

/** A download the shell recognised as a SongSelect song by its content. */
export interface DownloadedSong {
  name: string;
  /** The song's title, if the file has one. */
  title: string | null;
  /** The file's bytes. */
  data: number[];
}

/** The files in the user's Downloads folder (empty in a browser). */
export async function listDownloads(): Promise<DownloadFile[]> {
  if (!isTauri()) return [];
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<DownloadFile[]>("downloads_list");
}

/** A file of the Downloads folder if it is a SongSelect song (null otherwise, or in a browser). */
export async function downloadedSong(name: string): Promise<DownloadedSong | null> {
  if (!isTauri()) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<DownloadedSong | null>("downloads_song", { name });
}

/** The `vesper-oriel:` link Oriel was started with, once (null afterwards, or in a browser). */
export async function launchLink(): Promise<string | null> {
  if (!isTauri()) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string | null>("launch_link");
}

/** Calls `fn` with each `vesper-oriel:` link given to a later start of Oriel (the desktop shell
 *  passes them on: single instance). Returns the cleanup; nothing happens in a browser. */
export async function onLink(fn: (url: string) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<string>("oriel-link", (e) => fn(e.payload));
}

// ---- Import ▸ ProPresenter Library… (the shell's `ppimport`) ----------------------------------

/** One document of the ProPresenter import's picker (`pro_import::pick::PickItem`). */
export interface PpPickItem {
  kind: import("$protocol").DocumentKind;
  id: string;
  name: string;
  /** A presentation's library ID; a playlist's or bin's folder path. */
  group?: string;
}

/** One section of the picker (`pro_import::pick::PickSection`). */
export interface PpPickSection {
  key: string;
  label: string;
  /** Configuration: ticked by default only on the first import into a collection. */
  config: boolean;
  /** Why a collection can't take it (listed, not imported). */
  unavailable?: string;
  /** Goes to a Vesper server the user picks, not the collection (looks, masks). */
  server?: boolean;
  items: PpPickItem[];
}

/** One of the library's screens (`pro_import::pick::PickScreen`). */
export interface PpScreen {
  id: string;
  name: string;
  /** A stage screen (looks restyle audience screens only). */
  stage: boolean;
}

/** The screens a look restyles and the masks it uses (`pro_import::pick::LookUse`). */
export interface PpLookUse {
  look: string;
  screens: string[];
  masks: string[];
}

/** The looks, masks and audio inputs for a server (`pp_server_documents`). */
export interface PpServerDocs {
  looks: import("$protocol").Look[];
  masks: import("$protocol").Mask[];
  /** The picked audio inputs (their ProPresenter IDs). */
  audioInputs: import("$protocol").AudioInput[];
  /** The capture device each of those used in ProPresenter (not all have one). */
  audioInputDevices: import("$protocol").AudioInputBinding[];
  /** How many of the library's documents they use (their themes and media go into the package). */
  uses: number;
}

/** The conversion's report (`pro_import::ImportReport`, the parts Oriel shows). */
export interface PpReport {
  counts: Record<string, number>;
  missingMedia: { name: string; files: { path: string; references: number }[] }[];
  unsupportedActions: Record<string, number>;
  unmappedFeatures: Record<string, number>;
  fonts: { family: string; face?: string; uses: number; availability: string; substitute?: string | null }[];
  parseFailures: { file: string; error: string }[];
}

/** A ProPresenter library read (`pp_scan`). */
export interface PpScan {
  scan: string;
  folder: string;
  /** A name for a new collection. */
  name: string;
  /** The library's identity on this computer. */
  identity: string;
  sections: PpPickSection[];
  /** Its screens, in its order. */
  screens: PpScreen[];
  /** Each look's screens and masks. */
  lookUses: PpLookUse[];
  report: PpReport;
}

/** Where `pp_send` sends: a Codex box, with Oriel's key there and this window's session. */
export interface PpTarget {
  baseUrl: string;
  token: string | null;
  session: string | null;
}

/** One step's progress of `pp_send`. */
export interface PpProgress {
  phase: "hash" | "have" | "write" | "upload";
  done: number;
  total: number;
}

/** What `pp_send` did: the Codex's preview of the package. */
export interface PpSent {
  preview: import("$protocol").PackagePreview;
  omitted: number;
  missing: { name: string; reason: string }[];
}

async function invokeShell<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

/** `Documents/ProPresenter` when it is there (null in a browser). */
export async function ppDefaultFolder(): Promise<string | null> {
  if (!isTauri()) return null;
  return invokeShell<string | null>("pp_default_folder");
}

/** The system's folder picker (null: closed, or a browser). */
export async function ppPickFolder(start: string | null): Promise<string | null> {
  if (!isTauri()) return null;
  return invokeShell<string | null>("pp_pick_folder", { start });
}

/** Reads (converts) the ProPresenter library in `folder`. */
export async function ppScan(folder: string): Promise<PpScan> {
  return invokeShell<PpScan>("pp_scan", { folder });
}

/** The picked looks on the matched screens (the library's screen ID → the server's, or null:
 *  not used) and the masks, for the server the user chose. */
export async function ppServerDocuments(scan: string, picked: string[], matched: Record<string, string | null>): Promise<PpServerDocs> {
  return invokeShell<PpServerDocs>("pp_server_documents", { scan, picked, matched });
}

/** Packages the picked documents of a scan and uploads the package to `target`: its preview.
 *  `remap`: looks whose ID changed on their server (the package's macros follow). */
export async function ppSend(
  scan: string,
  picked: string[],
  target: PpTarget,
  onProgress: (p: PpProgress) => void,
  remap: Record<string, string> = {},
): Promise<PpSent> {
  const { Channel, invoke } = await import("@tauri-apps/api/core");
  const ch = new Channel<PpProgress>();
  ch.onmessage = onProgress;
  return invoke<PpSent>("pp_send", { scan, picked, remap, target, onProgress: ch });
}

/** Stops a `ppSend` under way. */
export async function ppCancel(): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("pp_cancel");
}

/** Save report…: the save dialog, then the file written; its path, or null. */
export async function ppSaveReport(text: string, name: string): Promise<string | null> {
  return invokeShell<string | null>("pp_save_report", { text, name });
}

// ---- Settings ▸ Controllers (the shell's `controllers`) ----------------------------------------

/** The connected Stream Decks and MIDI inputs (`controllers::Snapshot`). */
export interface ControllersSnapshot {
  decks: import("./controllers/mapping").DeckInfo[];
  /** MIDI inputs; `feedback`: an output of the same name lights its pads; `listening`: Oriel
   *  has it open (see `midiListen`). */
  midi: { name: string; feedback: boolean; listening: boolean }[];
  /** Why Stream Decks can't be used (a deck found but not opened). */
  deckProblem: string | null;
  midiProblem: string | null;
}

/** The controllers connected now (the shell starts looking for them on the first call); null
 *  in a browser. */
export async function controllersList(): Promise<ControllersSnapshot | null> {
  if (!isTauri()) return null;
  return invokeShell<ControllersSnapshot>("controllers_list");
}

/** Follows the shell's controller events. Returns the cleanup; nothing happens in a browser. */
export async function onControllers(on: {
  changed: (s: ControllersSnapshot) => void;
  key: (e: { device: string; key: number; down: boolean }) => void;
  midi: (e: { port: string; message: import("./controllers/mapping").MidiMessage }) => void;
}): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  const offs = await Promise.all([
    listen<ControllersSnapshot>("controllers-changed", (e) => on.changed(e.payload)),
    listen<{ device: string; key: number; down: boolean }>("streamdeck-key", (e) => on.key(e.payload)),
    listen<{ port: string; message: import("./controllers/mapping").MidiMessage }>("midi-message", (e) => on.midi(e.payload)),
  ]);
  return () => offs.forEach((off) => off());
}

/** What a deck's keys show (the shell redraws only the keys that changed). */
export async function streamdeckSetKeys(device: string, keys: import("./controllers/mapping").KeyFace[]): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("streamdeck_set_keys", { device, keys });
}

/** A deck's brightness, 0–100 %. */
export async function streamdeckBrightness(device: string, percent: number): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("streamdeck_brightness", { device, percent: Math.round(percent) });
}

/** The MIDI inputs Oriel opens (null: every input). On Windows an open input is Oriel's alone,
 *  so only the inputs the mappings use are opened, or every one while Settings ▸ Controllers is
 *  open. */
export async function midiListen(ports: string[] | null): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("midi_listen", { ports });
}

/** A note on or control change for the MIDI output named `port` (pad lights). */
export async function midiSend(port: string, bytes: number[]): Promise<void> {
  if (!isTauri()) return;
  await invokeShell<void>("midi_send", { port, bytes });
}

/** Export…: the save dialog, then the file written; its path, or null (closed). */
export async function controllersSave(text: string, name: string): Promise<string | null> {
  return invokeShell<string | null>("controllers_save", { text, name });
}
