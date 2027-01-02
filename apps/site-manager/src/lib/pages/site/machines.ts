// Devices, one per machine (plain TypeScript, unit tested): what the site knows of a computer or
// a box comes in three lists (its machines `SiteDevice`, its paired PCs `SitePc`, the Vesper
// Launchers `LauncherEntry`), put together here. They are matched by what identifies them: a
// PC's id is its Launcher's machine id; a device says which PC it is (`SiteDevice.pc`); a
// Launcher names its display program's fingerprint. Only what is left is matched by name, and
// only where that name is there once in each list. Every action still goes to the entry it is of.
// The site's phones (`Phone`) are rows of the same list, each on its own (`phones.ts`).
// What somebody acknowledged (`acked`: the keys) no longer makes a machine need attention.

import type { LauncherEntry, Phone, SiteDevice, SitePc } from "$protocol";
import type { Status } from "@vesper/ui";
import { NONE_ACKED, isOpen, launcherAlerts, offlineKey, platformLabel, seenAgo, type Acked } from "@vesper/client/site";
import { lastSeenText } from "./access";
import { deviceProblems, machineCounts } from "./faults";
import { HEALTH, healthText, isSiteDisplay, isVesperBox } from "./logic";
import { phoneKind, phoneStatus } from "./phones";

export interface Machine {
  key: string;
  name: string;
  device: SiteDevice | null;
  pc: SitePc | null;
  launcher: LauncherEntry | null;
  phone: Phone | null;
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

/** The Vesper server among a Launcher's products: its services are parts of it. */
export const SERVER_PRODUCT = "vesper";

/** The site's machines and phones, by name; its own services and removed devices left out. */
export function machines(devices: SiteDevice[], pcs: SitePc[], launchers: LauncherEntry[], phones: Phone[] = []): Machine[] {
  const devs = devices.filter((d) => !d.builtIn && d.health !== "removed");
  const usedDevs = new Set<SiteDevice>();
  const usedPcs = new Set<SitePc>();
  const out: Machine[] = launchers.map((l) => {
    const pc = pcs.find((p) => p.id === l.report.machineId) ?? null;
    if (pc) usedPcs.add(pc);
    return { key: `m-${l.report.machineId}`, name: pc?.name ?? l.report.machineName, device: null, pc, launcher: l, phone: null };
  });
  for (const pc of pcs) if (!usedPcs.has(pc)) out.push({ key: `m-${pc.id}`, name: pc.name, device: null, pc, launcher: null, phone: null });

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
  for (const d of devs) if (!usedDevs.has(d)) out.push({ key: `d-${d.fingerprint}`, name: plain(d), device: d, pc: null, launcher: null, phone: null });
  // (Last: nothing is matched with a phone by its name.)
  for (const p of phones) out.push({ key: `p-${p.id}`, name: p.name, device: null, pc: null, launcher: null, phone: p });
  return out.sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
}

/** The server this app is connected to, as its machine is found among the rows. */
export interface OwnServer {
  /** Its own IDN Node's fingerprint (`SiteStatus.idnNode`), when it has one. */
  fingerprint: string | null;
  name: string | null;
}

/** The machine runs a Vesper server: its Launcher or its name in the site says so. */
export function isServer(m: Machine): boolean {
  return !!m.launcher?.report.products.some((x) => x.product === "vesper" && !!x.version) || (!!m.device && isVesperBox(m.device));
}

/** The row of the server this app is connected to: by its Node's fingerprint, else (it has no
 *  device in the site) a server of its name; null: it has none. */
export function ownServer(list: Machine[], own: OwnServer): Machine | null {
  const byNode = own.fingerprint ? list.find((m) => m.device?.fingerprint === own.fingerprint) : null;
  return byNode ?? only(list.filter((m) => isServer(m) && !m.device), own.name ?? "", (m) => m.name);
}

/** It is there to show a screen. */
function isDisplay(m: Machine): boolean {
  const r = m.launcher?.report;
  return !!r?.roles.includes("display") || !!r?.mosaicDisplay || m.device?.kind === "output" || (!!m.device && isSiteDisplay(m.device));
}

export type Group = "servers" | "computers" | "screens" | "phones" | "other";
const GROUP_NAME: Record<Group, string> = { servers: "Servers", computers: "Computers", screens: "Screens", phones: "Phones & tablets", other: "Other" };

/** Under which filter of the list a machine is (a computer that also runs a server is a server;
 *  "other": what belongs to no Vesper program, such as a camera of the site). */
export function machineGroup(m: Machine, server = isServer(m)): Group {
  if (m.phone) return "phones";
  if (server) return "servers";
  if (isDisplay(m)) return "screens";
  return m.pc || m.launcher ? "computers" : "other";
}

export interface GroupFilter {
  value: Group | "all";
  label: string;
  /** The worst of its machines' states, when something is wrong there. */
  dot?: "warn" | "error";
  title?: string;
}

/** The filters above the list: All and each group there is one of; none when there is only one
 *  group. `own`: the row known to be a server (`ownServer`). */
export function groupFilters(list: Machine[], own: Machine | null, now = Date.now(), acked: Acked = NONE_ACKED): GroupFilter[] {
  const groups = (Object.keys(GROUP_NAME) as Group[]).flatMap((g): GroupFilter[] => {
    const of = list.filter((m) => machineGroup(m, m === own || isServer(m)) === g);
    if (!of.length) return [];
    const states = of.map((m) => {
      const { errors, warnings } = machineCounts(m, acked);
      const st = machineStatus(m, now, acked).status;
      return st === "error" || errors > 0 ? "error" : st === "warn" || warnings > 0 ? "warn" : null;
    });
    const wrong = states.filter(Boolean).length;
    const dot = states.includes("error") ? "error" : wrong ? "warn" : undefined;
    return [{ value: g, label: `${GROUP_NAME[g]} ${of.length}`, dot, title: wrong ? `${wrong} need${wrong === 1 ? "s" : ""} attention` : undefined }];
  });
  return groups.length > 1 ? [{ value: "all", label: `All ${list.length}` }, ...groups] : [];
}

/** What a machine is, in a few words (`server`: known to be a Vesper server). */
export function machineKind(m: Machine, server = isServer(m)): string {
  if (m.phone) return phoneKind(m.phone);
  if (m.pc?.browser) return "Web browser";
  const p = m.launcher ? platformLabel(m.launcher.report.platform) : (m.device?.machine?.os ?? null);
  const what = server ? "Vesper server" : isDisplay(m) ? "Display" : m.device?.kind === "input" ? "Input" : m.pc || m.launcher ? "Computer" : "Device";
  return p ? `${what} · ${p}` : what;
}

/** How a machine is. One whose own report says something is wrong is told so first. A computer
 *  that is switched off is no fault; a device of the site that is out of reach is, until
 *  somebody acknowledges it. */
export function machineStatus(m: Machine, now = Date.now(), acked: Acked = NONE_ACKED): MachineStatus {
  if (m.phone) return phoneStatus(m.phone, now);
  const d = m.device;
  const l = m.launcher;
  const known = d?.health === "needsAttention" ? deviceProblems(d) : [];
  const open = known.filter((p) => isOpen(p, acked));
  const seen = (d?.health === "needsAttention" && known.length > 0 && !open.length) || (d?.health === "offline" && acked.has(offlineKey(d.fingerprint, d.lastSeen)));
  if (d && d.health !== "online" && !seen) {
    // (The site's reason may be one that is acknowledged.)
    const reason = !open.length || open.some((p) => p.text === d.reason) ? d.reason : open[0]!.text;
    return { status: HEALTH[d.health]?.status ?? "off", text: healthText({ ...d, reason }, now) };
  }
  const wrong = l ? launcherProblem(l, acked) : null;
  if (wrong) return { status: "warn", text: `Needs attention: ${wrong}` };
  if (d?.health === "offline") return { status: "off", text: healthText(d, now) };
  if (d || l?.online) return { status: "ok", text: "Online" };
  if (l) return { status: "off", text: `Off · last seen ${seenAgo(l.lastSeenSeconds)}` };
  // (No Launcher reports for it: its apps' last call to the server is what is known.)
  if (m.pc?.lastSeen && now - Date.parse(m.pc.lastSeen) < 2 * 60_000) return { status: "ok", text: "Online" };
  return { status: "off", text: m.pc?.lastSeen ? `Last seen ${lastSeenText(m.pc, now)}` : "Not seen yet" };
}

/** What is wrong with a machine's programs, by its Launcher's last report: the first of it. */
export const launcherProblem = (l: LauncherEntry, acked: Acked = NONE_ACKED): string | null => launcherAlerts(l).find((a) => isOpen(a, acked))?.brief ?? null;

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
export function machinesSummary(list: Machine[], now = Date.now(), acked: Acked = NONE_ACKED): string {
  const st = list.map((m) => machineStatus(m, now, acked).status);
  const online = st.filter((s) => s !== "off" && s !== "error").length;
  const wrong = st.filter((s) => s === "warn").length;
  return `${list.length} device${list.length === 1 ? "" : "s"} · ${online} online${wrong ? ` · ${wrong} need${wrong === 1 ? "s" : ""} attention` : ""}`;
}
