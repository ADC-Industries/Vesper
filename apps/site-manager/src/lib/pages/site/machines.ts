// Devices, one per machine (plain TypeScript, unit tested): what the site knows of a computer or
// a box comes in three lists (its machines `SiteDevice`, its paired PCs `SitePc`, the Vesper
// Launchers `LauncherEntry`), put together here. They are matched by what identifies them: a
// PC's id is its Launcher's machine id; a device says which PC it is (`SiteDevice.pc`); a
// Launcher names its display program's fingerprint. Only what is left is matched by name, and
// only where that name is there once in each list. Every action still goes to the entry it is of.

import type { LauncherEntry, SiteDevice, SitePc } from "$protocol";
import type { Status } from "@vesper/ui";
import { failedAdds, platformLabel, seenAgo } from "@vesper/client/site";
import { lastSeenText } from "./access";
import { HEALTH, healthText, isVesperBox } from "./logic";

export interface Machine {
  key: string;
  name: string;
  device: SiteDevice | null;
  pc: SitePc | null;
  launcher: LauncherEntry | null;
}

export interface MachineStatus {
  status: Status;
  text: string;
}

/** The name a machine goes by: a Vesper server joins as "<name> (Vesper)". */
function plain(d: Pick<SiteDevice, "kind" | "name">): string {
  return isVesperBox(d) ? d.name.slice(0, -" (Vesper)".length).trim() : d.name;
}
const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
/** The one entry of `list` named `name`, when there is exactly one. */
function only<T>(list: T[], name: string, of: (x: T) => string): T | null {
  const hits = list.filter((x) => same(of(x), name));
  return hits.length === 1 ? hits[0]! : null;
}

/** The site's machines, by name; its own services and removed devices left out. */
export function machines(devices: SiteDevice[], pcs: SitePc[], launchers: LauncherEntry[]): Machine[] {
  const devs = devices.filter((d) => !d.builtIn && d.health !== "removed");
  const usedDevs = new Set<SiteDevice>();
  const usedPcs = new Set<SitePc>();
  const out: Machine[] = launchers.map((l) => {
    const pc = pcs.find((p) => p.id === l.report.machineId) ?? null;
    if (pc) usedPcs.add(pc);
    return { key: `m-${l.report.machineId}`, name: pc?.name ?? l.report.machineName, device: null, pc, launcher: l };
  });
  for (const pc of pcs) if (!usedPcs.has(pc)) out.push({ key: `m-${pc.id}`, name: pc.name, device: null, pc, launcher: null });

  const take = (m: Machine, d: SiteDevice) => {
    m.device = d;
    usedDevs.add(d);
  };
  for (const m of out) {
    const fp = m.launcher?.report.mosaicDisplay?.fingerprint;
    const id = m.pc?.id ?? m.launcher?.report.machineId;
    const d = devs.find((x) => !usedDevs.has(x) && ((!!fp && x.fingerprint === fp) || (!!x.pc && x.pc === id)));
    if (d) take(m, d);
  }
  // By name, both ways: once among the machines, once among the devices.
  for (const d of devs) {
    if (usedDevs.has(d) || d.pc) continue;
    const m = only(out, plain(d), (x) => x.name);
    if (m && !m.device && !m.pc?.browser && only(devs, plain(d), plain) === d) take(m, d);
  }
  for (const d of devs) if (!usedDevs.has(d)) out.push({ key: `d-${d.fingerprint}`, name: plain(d), device: d, pc: null, launcher: null });
  return out.sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
}

/** What a machine is, in a few words. */
export function machineKind(m: Machine): string {
  if (m.pc?.browser) return "Web browser";
  const p = m.launcher ? platformLabel(m.launcher.report.platform) : (m.device?.machine?.os ?? null);
  const roles = m.launcher?.report.roles ?? [];
  const server = m.launcher?.report.products.some((x) => x.product === "vesper") || (!!m.device && isVesperBox(m.device));
  const display = roles.includes("display") || !!m.launcher?.report.mosaicDisplay || m.device?.kind === "output";
  const what = server ? "Vesper server" : display ? "Display" : m.device?.kind === "input" ? "Input" : m.pc || m.launcher ? "Computer" : "Device";
  return p ? `${what} · ${p}` : what;
}

/** How a machine is. One whose own report says something is wrong is told so first. A computer
 *  that is switched off is no fault; a device of the site that is out of reach is. */
export function machineStatus(m: Machine, now = Date.now()): MachineStatus {
  const d = m.device;
  const l = m.launcher;
  if (d && d.health !== "online") return { status: HEALTH[d.health]?.status ?? "off", text: healthText(d, now) };
  const wrong = l ? launcherProblem(l) : null;
  if (wrong) return { status: "warn", text: `Needs attention: ${wrong}` };
  if (d || l?.online) return { status: "ok", text: "Online" };
  if (l) return { status: "off", text: `Off · last seen ${seenAgo(l.lastSeenSeconds)}` };
  // (No Launcher reports for it: its apps' last call to the server is what is known.)
  if (m.pc?.lastSeen && now - Date.parse(m.pc.lastSeen) < 2 * 60_000) return { status: "ok", text: "Online" };
  return { status: "off", text: m.pc?.lastSeen ? `Last seen ${lastSeenText(m.pc, now)}` : "Not seen yet" };
}

/** What is wrong with a machine's programs, by its Launcher's last report. */
export function launcherProblem(l: LauncherEntry): string | null {
  const stopped = l.report.products.find((p) => p.state === "failed");
  if (stopped) return `${stopped.name} stopped`;
  const update = l.report.products.find((p) => p.lastUpdate?.result === "failed");
  if (update) return `an update of ${update.name} failed`;
  return failedAdds(l).length ? "an app couldn't be installed" : null;
}

/** The updates a machine could have now (none while one of that program is queued). */
export function readyUpdates(l: LauncherEntry | null): { product: string; name: string; version: string }[] {
  if (!l?.online) return [];
  return l.updates.flatMap((u) => {
    const p = l.report.products.find((x) => x.product === u.product);
    if (!p || l.pending.some((a) => "product" in a && a.product === u.product) || p.state === "updating" || p.state === "rollingBack") return [];
    return [{ product: u.product, name: p.name, version: u.version }];
  });
}

/** "5 devices · 3 online · 1 needs attention". */
export function machinesSummary(list: Machine[], now = Date.now()): string {
  const st = list.map((m) => machineStatus(m, now).status);
  const online = st.filter((s) => s !== "off" && s !== "error").length;
  const wrong = st.filter((s) => s === "warn").length;
  return `${list.length} device${list.length === 1 ? "" : "s"} · ${online} online${wrong ? ` · ${wrong} need${wrong === 1 ? "s" : ""} attention` : ""}`;
}
