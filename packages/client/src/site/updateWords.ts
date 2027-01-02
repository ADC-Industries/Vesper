// Updates (G10): the words and numbers the tab shows for each machine's Launcher and the
// update channel's packages. Pure functions (tested in updates.test.ts).

import { NONE_ACKED, installKey, isOpen, stoppedKey, updateKey, type Acked, type Alert } from "./alerts";
import type { Tone } from "./words";
import type { CatalogueProduct, FailedInstall, GithubReleases, LauncherAction, LauncherEntry, LauncherProduct, MachineHealth, ProductState, UpdateOutcome, UpdatePackage } from "$protocol";

const STATE: Record<ProductState, string> = {
  running: "Running",
  stopped: "Stopped",
  starting: "Starting",
  updating: "Updating",
  rollingBack: "Rolling back",
  failed: "Not running",
  installed: "Installed",
  needsClose: "Waiting to update",
  unknown: "Unknown state",
};

/** A product's state in words. */
export function stateLabel(s: ProductState): string {
  return STATE[s] ?? s;
}

/** The state's status dot: green running, amber busy, red not running, grey stopped or installed (an app people open). */
export function stateTone(s: ProductState): Tone {
  if (s === "running") return "ok";
  if (s === "starting" || s === "updating" || s === "rollingBack" || s === "needsClose") return "warn";
  if (s === "failed") return "error";
  return "off";
}

/** The last update in words ("Updated 1.0.0 → 1.1.0", "1.2.0 didn't start: back on 1.1.0"). */
export function outcomeText(o: UpdateOutcome): string {
  const from = o.from ?? "nothing";
  if (o.result === "installed") return o.message === "rolled back by hand" ? `Rolled back ${from} → ${o.to}` : `Updated ${from} → ${o.to}`;
  if (o.result === "rolledBack") return `${o.to} didn't come up healthy: back on ${o.from ?? "the previous version"}`;
  if (o.result === "unknown") return `${o.to}: unknown outcome${o.message ? `: ${o.message}` : ""}`;
  return `${o.to} failed${o.message ? `: ${o.message}` : ""}`;
}

/**
 * An app's update waiting until the app is closed on its PC, in words ("Vesper Oriel is open on
 * FRONT-PC. Close it to update."; null: none waits). Update again asks on the PC again.
 */
export function waitingText(e: LauncherEntry, p: LauncherProduct): string | null {
  const w = p.waiting;
  if (!w) return null;
  const name = p.name.startsWith("Vesper") ? p.name : `Vesper ${p.name}`;
  if (w.closing) return `${w.to}: closing ${name} on ${e.report.machineName} to update`;
  return `${w.to}: ${name} is open on ${e.report.machineName}. Close it to update.${w.later ? " (Later was chosen there.)" : ""}`;
}

/** The newer version in the channel for a machine's product, if any. */
export function updateFor(e: LauncherEntry, product: string): string | null {
  return e.updates.find((u) => u.product === product)?.version ?? null;
}

/** A queued action for a product, in words ("Update to 1.1.0 queued: its Launcher takes it within 30 seconds"). */
export function pendingFor(e: LauncherEntry, product: string): string | null {
  const a = e.pending.find((p: LauncherAction) => p.type !== "unknown" && p.product === product);
  if (!a || a.type === "unknown") return null;
  const when = ": its Launcher takes it within 30 seconds";
  return a.type === "update" ? `Update to ${a.version} queued${when}` : a.type === "install" ? `Adding ${a.version} queued${when}` : `Roll back queued${when}`;
}

/** A product can be acted on: its machine is online and nothing is queued or running for it. */
export function canAct(e: LauncherEntry, p: LauncherProduct): boolean {
  return e.online && !pendingFor(e, p.product) && p.state !== "updating" && p.state !== "rollingBack";
}

/** Bytes for people (1 decimal from MB up). */
export function bytes(n: number | undefined | null): string {
  if (n == null) return "–";
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

/** The machine's numbers in one line ("CPU 12 % of 8 · memory 5.1 GB free of 16 GB · disk …"). */
export function healthLine(h: MachineHealth): string {
  const parts: string[] = [];
  parts.push(h.cpuPercent != null ? `CPU ${Math.round(h.cpuPercent)} % of ${h.cpus}` : `${h.cpus} CPUs`);
  if (h.memoryTotal != null) parts.push(`memory ${bytes(h.memoryAvailable)} free of ${bytes(h.memoryTotal)}`);
  if (h.diskTotal != null) parts.push(`disk ${bytes(h.diskFree)} free of ${bytes(h.diskTotal)}`);
  if (h.gpus.length) parts.push(`GPU ${h.gpus.join(", ")}`);
  return parts.join(" · ");
}

/** "just now", "2 min ago", "3 h ago". */
export function seenAgo(seconds: number): string {
  if (seconds < 45) return "just now";
  if (seconds < 3600) return `${Math.round(seconds / 60)} min ago`;
  if (seconds < 86400) return `${Math.round(seconds / 3600)} h ago`;
  return `${Math.round(seconds / 86400)} d ago`;
}

/** Platform names for people. */
export function platformLabel(p: string): string {
  const [os, arch] = p.split("-");
  const o = os === "linux" ? "Linux" : os === "windows" ? "Windows" : os === "macos" ? "macOS" : (os ?? p);
  return arch ? `${o} (${arch})` : o;
}

/** Something wrong with a machine's programs. */
export interface LauncherAlert extends Alert {
  /** The same after "Needs attention:". */
  brief: string;
  program: string;
  since?: string;
}

/** What is wrong with a machine's programs, by its Launcher's last report: one that stopped, an
 * update that failed, an app that couldn't be installed. */
export function launcherAlerts(e: LauncherEntry): LauncherAlert[] {
  const id = e.report.machineId;
  const stopped = e.report.products
    .filter((p) => p.state === "failed")
    .map((p) => ({ key: stoppedKey(id, p.product), text: `${p.name} has stopped.`, brief: `${p.name} stopped`, program: p.name }));
  const updates = e.report.products.flatMap((p) => {
    const u = p.lastUpdate;
    if (u?.result !== "failed") return [];
    return [{ key: updateKey(id, p.product, u.at), text: `The update to ${outcomeText(u)}`, brief: `an update of ${p.name} failed`, program: p.name, since: u.at }];
  });
  const installs = openInstalls(e).map((f) => ({ key: installKey(id, f.product, f.outcome.at), text: failedAddText(f), brief: "an app couldn't be installed", program: f.name || productName(f.product), since: f.outcome.at }));
  return [...stopped, ...updates, ...installs];
}

/** Machines needing attention: offline, or with something wrong that nobody acknowledged. */
export function attentionCount(entries: LauncherEntry[], acked: Acked = NONE_ACKED): number {
  return entries.filter((e) => !e.online || launcherAlerts(e).some((a) => isOpen(a, acked))).length;
}

/** Packages grouped by product, newest first within each (as the server lists them). */
export function byProduct(packages: UpdatePackage[]): [string, UpdatePackage[]][] {
  const m = new Map<string, UpdatePackage[]>();
  for (const p of packages) m.set(p.product, [...(m.get(p.product) ?? []), p]);
  return [...m.entries()];
}

const ROLES: Record<string, string> = {
  presentation: "presentation server",
  display: "display box",
  siteManager: "Site Manager",
  codex: "Codex",
  mixer: "mixer",
  switcher: "switcher",
  intercom: "intercom station",
};

/** A machine's role for people. */
export function roleLabel(r: string): string {
  return ROLES[r] ?? r;
}

const PRODUCTS: Record<string, string> = {
  vesper: "Vesper",
  oriel: "Vesper Oriel",
  "vesper-oriel": "Vesper Oriel",
  "vesper-site-manager": "Vesper Site Manager",
  "vesper-transept": "Vesper Transept",
  "vesper-cantor": "Vesper Cantor | Live",
  launcher: "Vesper Launcher",
  "vesper-launcher": "Vesper Launcher",
  "mosaic-display": "Vesper Mosaic",
  "vesper-mosaic-display": "Vesper Mosaic",
  // Retired in 0.2.0 (the server hosts the machine's IDN Node): old packages in the channel and
  // boxes that still have it are listed, nothing offers it.
  "vesper-idn-node": "IDN Node (retired)",
  // Retired after 0.2.0: the vesper-launcher package carries the tray (Linux); old packages in
  // the channel are listed, nothing offers them.
  "vesper-launcher-tray": "Vesper Launcher tray (retired)",
};

/** A package's product for people. */
export function productName(p: string): string {
  return PRODUCTS[p] ?? p;
}

/** "Add app" queued on a machine, in words ("Adding Vesper Oriel 0.2.0 (queued)"). */
export function queuedAdds(e: LauncherEntry): string[] {
  return e.pending.flatMap((a) => (a.type === "install" ? [`Adding ${productName(a.product)} ${a.version} (queued)`] : []));
}

/** "Add app" installs that failed on a machine, with the Launcher's reason; not one queued
 * again or installed since. */
function openInstalls(e: LauncherEntry): FailedInstall[] {
  return (e.report.failedInstalls ?? [])
    .filter((f) => !e.pending.some((a) => a.type === "install" && a.product === f.product))
    .filter((f) => !e.report.products.some((p) => p.product === f.product && p.version));
}

function failedAddText({ product, name, outcome: o }: FailedInstall): string {
  const why = o.result === "rolledBack" ? "it didn't come up healthy and was taken out again" : o.message || "the Launcher gave no reason";
  return `Adding ${name || productName(product)} ${o.to} failed: ${why}`;
}

/** A "Brought in lately" line from GitHub (`<product> <version> for <platform>`) with the
 * product's and the platform's names. */
export function broughtIn(line: string): string {
  const m = /^(\S+) (\S+) for (\S+)$/.exec(line);
  return m ? `${productName(m[1]!)} ${m[2]} for ${platformLabel(m[3]!)}` : line;
}

/** The version "Add app" installs: the newest stable, else the beta. */
export function addVersion(c: CatalogueProduct): string | null {
  return c.stable ?? c.beta ?? null;
}

/** Where a product comes from, in words ("the update channel or GitHub"). */
export function sourcesText(c: CatalogueProduct): string {
  return c.sources.map((s) => (s === "channel" ? "the update channel" : s === "github" ? "GitHub" : s)).join(" or ");
}

/** Where a package came from: "GitHub" or "Uploaded". */
export function packageSource(p: UpdatePackage): string {
  return p.source === "github" ? "GitHub" : "Uploaded";
}

/** The GitHub check in one line ("Checked 10:02 · next 16:02", "Off", the last error). */
export function githubLine(g: GithubReleases, when: (iso: string) => string): string {
  if (!g.settings.enabled) return "Off: new releases aren't looked for.";
  if (g.checking) return "Checking GitHub now…";
  const parts: string[] = [];
  if (g.lastSuccess) parts.push(`Last checked ${when(g.lastSuccess)}`);
  else if (!g.lastCheck) parts.push("Not checked yet");
  if (g.nextCheck) parts.push(`next ${when(g.nextCheck)}`);
  return parts.join(" · ");
}
