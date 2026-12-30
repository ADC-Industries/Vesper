// The shell's decisions, pure (unit tested): who this window acts as, what the main view shows
// (Transept off, not allowed, the pages), the format chip and the connection badge.

import type { AuthStatus, SiteRole, SiteSession, TranseptFormat, TranseptResolution, TranseptStatus } from "$protocol";
import type { SocketPhase } from "@vesper/client";
import type { Status } from "@vesper/ui";

/** The app's pages (the top bar's nav). */
export type PageId = "switcher" | "library" | "config";

export const PAGES: { id: PageId; label: string; title: string }[] = [
  { id: "switcher", label: "Switcher", title: "Program, preview, scenes and cameras" },
  { id: "library", label: "Library", title: "Scenes, rundowns and media" },
  { id: "config", label: "Config", title: "Inputs, cameras, outputs and the format" },
];

/** The Config page's sections (the design's order, then Stream sound, Captions and this
 *  computer's Controllers). */
export type ConfigSection = "output" | "recording" | "streaming" | "sound" | "cameras" | "captions" | "controllers";

export const CONFIG_SECTIONS: { id: ConfigSection; label: string; sub: string }[] = [
  { id: "output", label: "Output", sub: "What program looks like. Applies to the stream and the recording." },
  { id: "recording", label: "Recording", sub: "How and where Transept saves the service." },
  { id: "streaming", label: "Streaming", sub: "Where the stream goes. Going live and stopping is done from the switcher." },
  { id: "sound", label: "Stream sound", sub: "What the stream and the recordings carry as sound. The room's mix isn't affected." },
  { id: "cameras", label: "Cameras", sub: "The cameras Transept switches between: their pictures, how they are moved, and their presets." },
  { id: "captions", label: "Captions", sub: "Captions in the stream and the recordings, or in the picture, from Vesper's live captions or typed by an operator." },
  { id: "controllers", label: "Controllers", sub: "This computer's Stream Decks and MIDI controllers: what their keys and pads do on the switcher. Kept on this computer only." },
];

/** The page in a URL hash (`#library`), else the Switcher. */
export function pageFromHash(hash: string): PageId {
  const id = hash.replace(/^#\/?/, "");
  return PAGES.some((p) => p.id === id) ? (id as PageId) : "switcher";
}

/**
 * The role this window acts with: the site session's (`GET /site/session`), else, when the
 * server didn't say (an older server, a read that failed), the server machine itself is its
 * admin and a paired PC an operator (the server refuses what it may not do anyway).
 */
export function effectiveRole(you: Pick<SiteSession, "role"> | null | undefined, auth: AuthStatus | undefined): SiteRole {
  if (you?.role) return you.role;
  return auth === "local" ? "admin" : "operator";
}

/** What the main view shows. */
export type MainState =
  /** Transept's status not read yet. */
  | { kind: "loading" }
  /** The server has no Transept (an older server: no `transept` capability). */
  | { kind: "unsupported" }
  /** The role can't run the switcher (a viewer). `signIn`: the site has user accounts. */
  | { kind: "notAllowed"; signIn: boolean }
  /** The setting is off on this server: an admin can turn it on. */
  | { kind: "off"; canTurnOn: boolean }
  /** On: the pages (`problem`: why the engine doesn't run; `starting`: it is about to). */
  | { kind: "on"; problem: string | null; starting: boolean };

export function mainState(opts: {
  capabilities: readonly string[];
  status: Pick<TranseptStatus, "enabled" | "running" | "problem"> | null;
  role: SiteRole;
  access: SiteSession["access"] | null;
}): MainState {
  if (!opts.capabilities.includes("transept")) return { kind: "unsupported" };
  if (opts.role === "viewer") return { kind: "notAllowed", signIn: opts.access === "users" };
  if (!opts.status) return { kind: "loading" };
  if (!opts.status.enabled) return { kind: "off", canTurnOn: opts.role === "admin" };
  const { running, problem } = opts.status;
  return { kind: "on", problem: running ? null : (problem ?? null), starting: !running && !problem };
}

/**
 * Why nothing can be switched now, as the grey buttons' tooltip (null: it can). Only the engine
 * counts: a camera that is missing, or a connection being made again, greys nothing.
 */
export function cantSwitch(t: Pick<TranseptStatus, "enabled" | "problem" | "switcher"> | null | undefined): string | null {
  if (!t || t.switcher) return null;
  return t.enabled && !t.problem ? "The switcher is starting" : "The switcher isn't running";
}

const HEIGHTS: Record<TranseptResolution, string> = {
  "1280x720": "720p",
  "1920x1080": "1080p",
  "2560x1440": "1440p",
  "3840x2160": "2160p",
  "1080x1920": "Vertical 1080p",
  "1080x1080": "Square 1080p",
};

/** `1080p30`, `720p59.94`. */
export function formatText(f: TranseptFormat): string {
  return `${HEIGHTS[f.resolution]}${f.fps}`;
}

/**
 * The top bar's format chip: the format the engine runs at, else the one set (it runs at it
 * from its next start); null before the status is read.
 */
export function formatChip(
  status: (Pick<TranseptStatus, "format" | "runningFormat"> & { vertical?: Pick<TranseptStatus["vertical"], "running"> }) | null,
): { text: string; title: string } | null {
  if (!status) return null;
  // The design's "1080p30 · + vertical" while the vertical version is made.
  const plus = status.vertical?.running ? " · + vertical" : "";
  if (status.runningFormat) return { text: formatText(status.runningFormat) + plus, title: "The program's format (click to change it)" };
  return { text: formatText(status.format) + plus, title: "The program's format, from the switcher's next start (click to change it)" };
}

/** The connection badge: its dot and words. */
export function connectionBadge(phase: SocketPhase): { status: Status; text: string } {
  switch (phase) {
    case "online":
      return { status: "ok", text: "Connected" };
    case "connecting":
      return { status: "warn", text: "Connecting…" };
    case "reconnecting":
      return { status: "warn", text: "Reconnecting…" };
    case "incompatible":
      return { status: "error", text: "Incompatible server" };
    case "revoked":
      return { status: "error", text: "Removed from the site" };
    default:
      return { status: "off", text: "Not connected" };
  }
}
