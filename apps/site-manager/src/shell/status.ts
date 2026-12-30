// The System pages' words (plain TypeScript, unit tested):
// the outputs as `GET /outputs/status` lists them, the machine's GPU, network and storage
// (`GET /server/machine`, admins) and the logs (`GET /server/log`, the Launcher's through
// `GET /server-machine/log`). README, "The server's machine (for Vesper Site Manager)".

import type { CantorState, GpuDetails, ListenPort, LogTail, MachineDetails, NetInterface, OutputReport, ProgramStatus, TranseptStatus, VolumeInfo } from "$protocol";
import type { RestClient } from "@vesper/client";
import type { Status } from "@vesper/ui";
import { formatBytes } from "../lib/format";

/** What the status pages read. */
export const statusApi = {
  outputs: (rest: RestClient) => rest.get<OutputReport[]>("/outputs/status"),
  machine: (rest: RestClient) => rest.get<MachineDetails>("/server/machine"),
  programs: (rest: RestClient) => rest.get<ProgramStatus[]>("/server/programs"),
  cantor: (rest: RestClient) => rest.get<CantorState>("/cantor").then((c) => c.status),
  transept: (rest: RestClient) => rest.get<TranseptStatus>("/transept"),
  serverLog: (rest: RestClient, maxBytes: number) => rest.get<LogTail>("/server/log", { maxBytes }),
  launcherLog: (rest: RestClient, maxBytes: number) => rest.get<LogTail>("/server-machine/log", { maxBytes }),
};

/** How much of a log the page shows (bytes), and what a download takes (the server keeps 4 MiB). */
export const LOG_SHOWN = 256 * 1024;
export const LOG_DOWNLOAD = 4 * 1024 * 1024;

// ---- outputs -------------------------------------------------------------------------------

/** How an output sends, for people. */
export function transportText(t: string): string {
  switch (t) {
    case "idn":
      return "IDN Open Protocol (compatible with NDI®)";
    case "omt":
      return "OMT";
    case "display":
      return "Display (full screen)";
    case "window":
      return "Display (window)";
    case "sdi":
      return "SDI";
    case "png":
      return "PNG frames (development)";
    case "preview":
      return "Preview window (development)";
    case "placeholder":
      return "Placeholder (no hardware yet)";
    default:
      return "Not set up";
  }
}

/** An output's state: its dot and its words. */
export function outputState(o: OutputReport): { tone: Status; label: string } {
  if (!o.enabled) return { tone: "off", label: "Switched off" };
  const l = o.live;
  if (!l) return { tone: "off", label: o.transport === "placeholder" ? "Placeholder" : "Not running" };
  if (l.status === "unavailable") return { tone: "error", label: "Unavailable" };
  if (l.status === "error") return { tone: "warn", label: "Errors" };
  return { tone: "ok", label: o.screenEnabled ? "Sending" : "Sending black (screen off)" };
}

/** `29.97`, `30`, `59.94` */
function rateLabel(num: number, den: number): string {
  const r = num / Math.max(1, den);
  return Number.isInteger(r) ? String(r) : r.toFixed(2);
}

/** `1920×1080 · 59.94 fps`, with its video delay. */
export function modeText(o: OutputReport): string {
  const l = o.live;
  if (!l) return "–";
  const delay = l.delayFrames ? ` · delay ${l.delayFrames} frames` : "";
  return `${l.width}×${l.height} · ${rateLabel(l.frameRate.num, l.frameRate.den)} fps${delay}`;
}

/** `183 402 sent · 3 dropped · 1 error`. */
export function framesText(o: OutputReport): string {
  const l = o.live;
  if (!l) return "–";
  const n = (v: number) => v.toLocaleString("en-US").replace(/,/g, " ");
  const parts = [`${n(l.framesSent)} sent`];
  if (l.framesDropped) parts.push(`${n(l.framesDropped)} dropped`);
  if (l.errors) parts.push(`${n(l.errors)} ${l.errors === 1 ? "error" : "errors"}`);
  return parts.join(" · ");
}

/** How many outputs send, how many have problems. */
export function outputsSummary(list: OutputReport[]): string {
  if (!list.length) return "No outputs set up.";
  const tones = list.map((o) => outputState(o).tone);
  const sending = tones.filter((t) => t === "ok").length;
  const bad = tones.filter((t) => t === "error" || t === "warn").length;
  const off = list.length - sending - bad;
  const parts = [`${sending} of ${list.length} sending`];
  if (bad) parts.push(`${bad} with problems`);
  if (off) parts.push(`${off} off`);
  return parts.join(" · ");
}

// ---- GPU -----------------------------------------------------------------------------------

/** The GPU's lines: name, backend and driver, memory, video decoding. */
export function gpuLines(g: GpuDetails): { label: string; value: string }[] {
  if (!g.name) return [{ label: "GPU", value: "The renderer isn't running yet." }];
  const type = (g.deviceType ?? "").replace(/Gpu$/, " GPU").replace(/^Cpu$/, "CPU (software)");
  const out = [
    { label: "GPU", value: g.name + (g.software ? " (software rendering: too slow for a service)" : "") },
    { label: "Backend", value: [g.backend, type].filter(Boolean).join(" · ") || "–" },
    { label: "Driver", value: g.driver ?? "–" },
  ];
  if (g.vramTotal != null) {
    const used = g.vramUsed != null ? `${formatBytes(g.vramUsed)} used of ` : "";
    out.push({ label: "Video memory", value: `${used}${formatBytes(g.vramTotal)}` });
  }
  out.push({
    label: "Video decoding",
    value: g.softwareDecode ? "Software (asked for)" : g.videoDecoder ? `On the GPU (${g.videoDecoder})` : "Software: no GPU decoder found",
  });
  return out;
}

// ---- network -------------------------------------------------------------------------------

/** What listens on a port, for people. */
export function portText(p: ListenPort): string {
  const what: Record<string, string> = {
    api: "Vesper (its apps and this page)",
    siteDiscovery: "Site discovery (IDN)",
    siteManager: "Site service (IDN)",
    remoteCompat: "Remote API compatibility",
    launcher: "Vesper Launcher (this machine only)",
  };
  return what[p.what] ?? p.what;
}

/** `0.0.0.0` / `::` → every interface. */
export function bindText(address: string): string {
  return address === "0.0.0.0" || address === "::" ? "every interface" : address;
}

/** The interfaces to list: those with addresses, up ones first, loopback last. */
export function shownInterfaces(list: NetInterface[]): NetInterface[] {
  return [...list].sort((a, b) => Number(a.loopback) - Number(b.loopback) || Number(b.up) - Number(a.up));
}

// ---- storage -------------------------------------------------------------------------------

/** A folder's name for people. */
export function folderText(what: string): string {
  return ({ data: "Data folder", codex: "Codex", mediaLibrary: "Media library", media: "Media" } as Record<string, string>)[what] ?? what;
}

/** A volume's use: share used (0..1), its words and its tone (amber below 10 % free, red below 5 %). */
export function volumeUse(v: VolumeInfo): { used: number; text: string; tone: Status } {
  const used = v.total > 0 ? Math.min(1, Math.max(0, 1 - v.available / v.total)) : 0;
  const free = 1 - used;
  return {
    used,
    text: `${formatBytes(v.available)} free of ${formatBytes(v.total)}`,
    tone: free < 0.05 ? "error" : free < 0.1 ? "warn" : "ok",
  };
}

// ---- logs ----------------------------------------------------------------------------------

/** Which log the Logs page shows: this server's, the server machine's Launcher's, or a site machine's IDN Node snapshots. */
export type LogChoice = { kind: "server" } | { kind: "launcher" } | { kind: "node"; fingerprint: string };

/** The `<select>` value of a choice, and back. */
export function logValue(c: LogChoice): string {
  return c.kind === "node" ? `node:${c.fingerprint}` : c.kind;
}
export function logChoice(v: string): LogChoice {
  if (v.startsWith("node:")) return { kind: "node", fingerprint: v.slice(5) };
  return v === "launcher" ? { kind: "launcher" } : { kind: "server" };
}

/** Where a log came from, in a line. */
export function logSourceText(t: LogTail): string {
  const kept = t.truncated ? `the last ${formatBytes(new TextEncoder().encode(t.text).length)} shown` : "all of it shown";
  switch (t.source) {
    case "memory":
      return `Since the server started · ${kept}`;
    case "file":
      return `${t.path ?? "Its log file"} · ${formatBytes(t.size)} · ${kept}`;
    case "journal":
      return `systemd's journal · ${kept}`;
    default:
      return t.note ?? "No log to read.";
  }
}

/** The download's file name: `vesper-2026-12-02-0915.log`, `vesper-launcher-….log`. */
export function logFileName(kind: "server" | "launcher", now: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  const stamp = `${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}-${p(now.getHours())}${p(now.getMinutes())}`;
  return `${kind === "server" ? "vesper" : "vesper-launcher"}-${stamp}.log`;
}
