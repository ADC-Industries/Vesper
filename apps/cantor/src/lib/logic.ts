// The shell's decisions, pure (unit tested): who this window acts as, what the main view shows
// (Cantor off, not allowed, the pages), the header's snapshot label, the footer's status line
// (the desk falling behind among it) and the connection badge.

import type { AuthStatus, SiteRole, SiteSession } from "$protocol";
import type { SocketPhase } from "@vesper/client";
import type { Status } from "@vesper/ui";
import type { CantorBehind, CantorStatus } from "$protocol";

/** The app's pages (the header's nav). */
export type PageId = "console" | "phones" | "recordings" | "tracks" | "config";

export const PAGES: { id: PageId; label: string; title: string }[] = [
  { id: "console", label: "Console", title: "Channels, buses, sends and the main mix" },
  { id: "phones", label: "Phones", title: "The musicians' phones: talkback, pairing and their in-ear mixes" },
  { id: "recordings", label: "Recordings", title: "Multitrack recordings and the virtual soundcheck" },
  { id: "tracks", label: "Tracks", title: "Backing tracks with a click for the in-ears: the set list and the player" },
  { id: "config", label: "Config", title: "Routing, names, colours, layers, talkback and snapshots" },
];

/** The page in a URL hash (`#phones`; `#config/routing`: Config, its Routing section), else the
 *  Console. */
export function pageFromHash(hash: string): PageId {
  const id = hash.replace(/^#\/?/, "").split("/")[0];
  return PAGES.some((p) => p.id === id) ? (id as PageId) : "console";
}

/** What follows the page in a URL hash (`#config/routing` → `routing`), else "". */
export function sectionFromHash(hash: string): string {
  return hash.replace(/^#\/?/, "").split("/")[1] ?? "";
}

/** Pages only admins change (Config: routing and setup); operators see them read-only. (Phones is the
 *  operators' too: only its talkback channel setup is the admins'; Recordings and Tracks are the
 *  sound operators' as the Console is.) */
export const adminPage = (page: PageId): boolean => page === "config";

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
  /** Cantor's status not read yet. */
  | { kind: "loading" }
  /** The server has no Cantor (an older server: no `cantor` capability). */
  | { kind: "unsupported" }
  /** The role can't mix (a viewer). `signIn`: the site has user accounts. */
  | { kind: "notAllowed"; signIn: boolean }
  /** The setting is off on this server: an admin can turn it on. */
  | { kind: "off"; canTurnOn: boolean }
  /** On: the pages (`problem`: why the desk doesn't run). */
  | { kind: "on"; problem: string | null };

export function mainState(opts: {
  capabilities: readonly string[];
  status: Pick<CantorStatus, "enabled" | "running" | "problem"> | null;
  role: SiteRole;
  access: SiteSession["access"] | null;
}): MainState {
  if (!opts.capabilities.includes("cantor")) return { kind: "unsupported" };
  if (opts.role === "viewer") return { kind: "notAllowed", signIn: opts.access === "users" };
  if (!opts.status) return { kind: "loading" };
  if (!opts.status.enabled) return { kind: "off", canTurnOn: opts.role === "admin" };
  return { kind: "on", problem: opts.status.running ? null : (opts.status.problem ?? "The sound desk isn't running.") };
}

/** What the shell reads from the desk's state (the engine's own JSON, `CantorState.desk`). */
export interface DeskInfo {
  /** Sample rate, Hz (the server runs 48 kHz). */
  sampleRate: number;
  /** Block size, samples (the server runs 64). */
  block: number;
  /** Round trip in milliseconds (the state's `latency_ms`), when told. */
  latencyMs?: number;
  /** The DSP's load, 0–100 (the state's `dsp_load_pct`). */
  dspPercent?: number;
  /** The desk's snapshots by name. */
  snapshots: string[];
  /** The snapshot recalled last, when told. */
  activeSnapshot?: string;
}

const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const str = (v: unknown): string | undefined => (typeof v === "string" && v ? v : undefined);

/**
 * The desk's format, load and snapshots, read defensively from its state (null: no state, the
 * desk doesn't run). The snapshots are those the state lists, in the desk's order (a recall
 * fade Vesper keeps for a name the desk doesn't is no snapshot).
 */
export function deskInfo(desk: unknown): DeskInfo | null {
  if (!desk || typeof desk !== "object") return null;
  const d = desk as Record<string, unknown>;
  const names = new Set<string>();
  if (Array.isArray(d.snapshots)) {
    for (const s of d.snapshots) {
      const n = str(s) ?? (s && typeof s === "object" ? str((s as Record<string, unknown>).name) : undefined);
      if (n) names.add(n);
    }
  }
  const snap = d.snapshot;
  const active = str(snap) ?? (snap && typeof snap === "object" ? str((snap as Record<string, unknown>).name) : undefined);
  // The round trip: as last measured, else as calculated (`latency`), else through the desk.
  const lat = d.latency && typeof d.latency === "object" ? (d.latency as Record<string, unknown>) : {};
  const dsp = num(d.dsp_load_pct);
  return {
    sampleRate: num(d.rate) ?? num(d.sample_rate) ?? 48000,
    block: num(d.block) ?? 64,
    latencyMs: num(lat.measured) ?? num(lat.total_ms) ?? num(d.latency_ms),
    ...(dsp !== undefined ? { dspPercent: dsp } : {}),
    snapshots: [...names],
    ...(active ? { activeSnapshot: active } : {}),
  };
}

/** Where a desk state read came from: its version, whether the desk ran, and the version of
 *  Vesper's own settings (wedges, layers, recall defaults, fades: they change without moving the
 *  desk's version; absent from an older server: 0). */
export type StateMark = Pick<CantorStatus, "version" | "running"> & { configVersion?: number };

/**
 * Whether a state just read (`got`) may replace the one shown (`have`, null: none yet): not when
 * it is older (a slow `GET` answered after a newer state arrived), by the desk's version and then
 * Vesper's settings' version. A desk started or stopped since (`running` differs) always may:
 * its version counts again from its start.
 */
export function newerState(have: StateMark | null, got: StateMark): boolean {
  if (!have || got.running !== have.running) return true;
  if (got.version !== have.version) return got.version > have.version;
  return (got.configVersion ?? 0) >= (have.configVersion ?? 0);
}

/** The header's Snapshot button: the snapshot recalled last, else a dash. */
export function snapshotLabel(info: Pick<DeskInfo, "activeSnapshot"> | null): string {
  return info?.activeSnapshot ?? "—";
}

/** `48 kHz`, `44.1 kHz`. */
export function rateText(hz: number): string {
  const k = hz / 1000;
  return `${Number.isInteger(k) ? k : k.toFixed(1)} kHz`;
}

/**
 * The footer's right-hand items: `48 kHz · 64 samples · 2.7 ms round trip` and `DSP 31%`, from
 * what the desk tells (nothing while it doesn't run).
 */
export function engineLine(e: DeskInfo | null): { format: string | null; dsp: string | null } {
  if (!e) return { format: null, dsp: null };
  const parts = [rateText(e.sampleRate), `${e.block} samples`];
  if (e.latencyMs !== undefined) parts.push(`${e.latencyMs.toFixed(1)} ms round trip`);
  return { format: parts.join(" · "), dsp: e.dspPercent !== undefined ? `DSP ${Math.round(e.dspPercent)}%` : null };
}

/** One decimal under 10 ms, whole ms above. */
function msText(ms: number): string {
  return ms < 10 ? ms.toFixed(1) : String(Math.round(ms));
}

/** A time span in words: ms under a second, else seconds (one decimal under a minute), else
 *  minutes. */
function spanText(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.round(ms / 60_000)} min`;
}

/** The footer's item for the desk falling behind real time (null: it never did since it
 *  started). While it is behind: a quiet warning with how late its blocks start; after, the
 *  last time behind's figures, greyed. `clock` shows a time of day (ms since 1970). */
export function behindLine(
  b: CantorBehind | null | undefined,
  clock: (ms: number) => string = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }),
): { status: Status; text: string; title: string } | null {
  if (!b) return null;
  const all = `Fallen behind ${b.count === 1 ? "once" : `${b.count} times`} since the desk started, ${spanText(b.totalMs)} in all; the worst block started ${msText(b.worstMs)} ms late.`;
  if (b.now)
    return {
      status: "warn",
      text: `Desk running behind — ${msText(b.lastMs)} ms`,
      title: `Since ${clock(b.sinceMs)} the desk's blocks start more than ${msText(b.thresholdMs)} ms late: the server is short of time (other programs, or a block size too small). ${all}`,
    };
  const e = b.last;
  if (!e) return null;
  return {
    status: "off",
    text: `Fell behind at ${clock(e.endedMs - e.lastedMs)} for ${spanText(e.lastedMs)} · worst ${msText(e.worstMs)} ms`,
    title: `The last time behind ended at ${clock(e.endedMs)}${e.times > 1 ? ` (late ${e.times} times in it)` : ""}. ${all}`,
  };
}

/** The footer's left-hand item: how the desk stands. */
export function deskLine(state: MainState): { status: Status; text: string } {
  switch (state.kind) {
    case "on":
      return state.problem ? { status: "error", text: state.problem } : { status: "ok", text: "The desk is running" };
    case "off":
      return { status: "off", text: "Cantor is off on this server" };
    case "loading":
      return { status: "warn", text: "Reading the desk…" };
    case "unsupported":
      return { status: "off", text: "No sound desk on this server" };
    case "notAllowed":
      return { status: "off", text: "Viewing only" };
  }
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

/** The window's title: `Vesper Cantor — <server name>`. */
export function windowTitle(appName: string, server: string | null | undefined): string {
  return server ? `${appName} — ${server}` : appName;
}
