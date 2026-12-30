// The Launcher's home (plain TypeScript, unit tested): every app this PC can have, each with
// one button that says what a click does (Install, Open, Running), the programs that run in
// the background, and the one line about updates.

import type { LauncherProduct } from "$protocol";
import * as L from "./logic";
import type { MachineProduct, MachineView, Overview } from "./types";

/** What home calls them and what each is for, in the order shown. */
const APPS: [string, string, string][] = [
  ["oriel", "Oriel", "Run the service"],
  ["transept", "Transept", "Cameras and livestream"],
  ["cantor", "Cantor | Live", "Mix the sound"],
  ["site-manager", "Site Manager", "Look after the site"],
];
const BACKGROUND: [string, string, string][] = [
  ["server", "Vesper server", "Sends slides and media to your screens"],
  ["display", "Mosaic Display", "Makes this PC drive a TV or projector"],
];

/** What a click on an app's button does (null: nothing now). */
export type HomeAct = "install" | "installNow" | "open" | "start" | null;

/** The question before "Install now" while something is on (the Launcher's `confirm`). */
export const INSTALL_ASK = "A service or a recording is on right now. The server keeps running, but installing can make this PC slower for a minute or two.";

export interface HomeItem {
  key: string;
  product: string;
  name: string;
  what: string;
  installed: boolean;
  /** The button: its words, its look, what it does, and how far the work is (0–100). */
  button: string;
  look: "primary" | "plain" | "running" | "work";
  act: HomeAct;
  percent: number | null;
  /** What went wrong, or why it can't be had here. */
  problem: string;
  /** Why the server here goes without it for now, and what happens by itself ("" otherwise). */
  later: string;
}

export interface HomeUi {
  inTray: boolean;
  openApps: readonly string[] | null;
  /** A card's own work in progress, by product (`cardUi`). */
  busy: Record<string, { busy?: string; dismissed?: boolean; tried?: boolean; asking?: boolean } | undefined>;
}

function item([key, name, what]: [string, string, string], app: boolean, ov: Overview, m: MachineProduct, ui: HomeUi): HomeItem {
  const product = m.product ?? "";
  const p: LauncherProduct | undefined = ov.status.products.find((x) => x.product === product);
  const base = { key, product, name, what, installed: m.installed, percent: null, problem: "", later: "" };
  const missing = m.installed ? undefined : ov.run?.missing?.find((x) => x.key === key);
  if (missing) {
    const c = L.missingCard(missing, ov.run, ui.busy[product] ?? {});
    if (c.busy) return { ...base, button: c.pct ? c.state : "Waiting…", look: "work", act: null, percent: c.pct };
    return { ...base, what: "Installs by itself at night", button: c.failed ? "Try again" : "Install", look: "plain", act: "installNow", problem: c.failed ? "It couldn't be installed" : "", later: missing.note };
  }
  const run = ov.run?.products?.find((x) => x.key === key);
  const under = ov.run?.state === "applying" && run && run.phase !== "done";
  if (under && run.phase !== "failed") {
    const g = L.progress(run);
    return { ...base, button: run.action === "remove" ? "Removing…" : run.phase === "waiting" ? "Waiting…" : g.text, look: "work", act: null, percent: g.pct };
  }
  if (!m.installed) {
    if (!m.available) return { ...base, button: "Install", look: "plain", act: null, problem: m.note ?? "Not for this kind of PC." };
    const failed = run?.phase === "failed";
    return { ...base, button: failed ? "Try again" : "Install", look: "plain", act: "install", problem: failed ? (run.message ?? "It couldn't be installed.") : "" };
  }
  const busy = ui.busy[product]?.busy;
  if (busy || p?.state === "updating" || p?.state === "rollingBack" || p?.waiting?.closing) return { ...base, button: busy ?? "Updating…", look: "work", act: null };
  if (app) {
    const open = L.isOpen(ui.openApps, product);
    const o = L.openApp(ov, { product, name, state: p?.state ?? "installed" }, ui.inTray, false, open);
    // (A browser can't start a program: it is opened from the desktop.)
    if (!o.show) return { ...base, button: "Installed", look: "plain", act: null };
    return { ...base, button: open ? "Running" : "Open", look: open ? "running" : "primary", act: "open", problem: open ? "" : o.problem };
  }
  switch (p?.state) {
    case "running":
      return { ...base, button: "Running", look: "running", act: null };
    case "failed":
      return { ...base, button: "Restart", look: "primary", act: "start", problem: "Stopped by itself" };
    case "starting":
      return { ...base, button: "Starting…", look: "work", act: null };
    default:
      return { ...base, button: "Start", look: "primary", act: "start" };
  }
}

export interface Home {
  apps: HomeItem[];
  background: HomeItem[];
}

/** Home's tiles and rows. A box behind a TV shows its display alone. */
export function home(ov: Overview, machine: MachineView | null, ui: HomeUi): Home {
  const list = (defs: [string, string, string][], app: boolean) =>
    defs.flatMap((d) => {
      const m = machine?.products.find((x) => x.key === d[0]);
      return m ? [item(d, app, ov, m, ui)] : [];
    });
  if (machine?.role === "display") return { apps: [], background: list(BACKGROUND, false).filter((x) => x.installed || x.key === "display") };
  return { apps: list(APPS, true), background: list(BACKGROUND, false) };
}

export interface UpdateLine {
  text: string;
  /** What the update closes meanwhile, asked before it starts. */
  ask: string;
  /** It can be started here (else the site's admin starts it). */
  local: boolean;
}

/** "Update ready: Oriel 0.5.25", or null while there is none. */
export function updateLine(ov: Overview): UpdateLine | null {
  const ready = Object.entries(ov.available ?? {}).flatMap(([product, version]) => {
    const p = ov.status.products.find((x) => x.product === product);
    const own = [...APPS, ...BACKGROUND].find(([key]) => product === (key === "server" ? "vesper" : key === "display" ? "vesper-mosaic-display" : `vesper-${key}`));
    return p && p.state !== "updating" ? [{ product, name: own?.[1] ?? p.name, version }] : [];
  });
  if (!ready.length) return null;
  const text = ready.length <= 2 ? `Update ready: ${ready.map((r) => `${r.name} ${r.version}`).join(", ")}` : `${ready.length} updates are ready`;
  const names = ready.length === 1 ? ready[0]!.name : "What is updated";
  return { text, ask: `${names} closes for about a minute. Don't update during a service.`, local: L.localUpdates(ov) };
}

/** One row of the Programs table (behind the gear). */
export interface ProgramRow {
  key: string;
  product: string;
  name: string;
  installed: boolean;
  /** The version here ("" while it isn't installed). */
  current: string;
  /** The newest version known ("" while nobody looked yet, or it can't be had here). */
  newest: string;
  /** The newest version is a button that updates to it. */
  update: boolean;
  /** What is happening to it now ("Updating…", "Downloading 46%"): its buttons wait. */
  busy: string;
  /** Open, or Start and Stop for the program that runs in the background. */
  open: { label: string; act: "open" | "start" | "stop"; on: boolean } | null;
  change: "install" | "installNow" | "uninstall" | null;
  /** The version Go back returns to, after an update. */
  back: string;
  /** The line under the row: what is wrong or waits, and whether its log says more. */
  note: string;
  bad: boolean;
  log: boolean;
}

export interface Newest {
  /** What can be added, with its versions (the catalogue). */
  add: readonly { product: string; stable?: string | null; beta?: string | null }[] | null;
}

/** The Programs table: every program this PC has or can have, the Launcher last. */
export function programs(ov: Overview, machine: MachineView | null, ui: HomeUi, news: Newest, now = Date.now()): ProgramRow[] {
  const local = L.localUpdates(ov);
  const looked = Object.keys(ov.available ?? {}).length > 0 || !!L.updateSource(ov, now)?.upToDate;
  const here = home(ov, machine, ui);
  const row = (key: string, product: string, name: string, m: MachineProduct | undefined): ProgramRow => {
    const p = ov.status.products.find((x) => x.product === product);
    const installed = m ? m.installed : !!p;
    const i = [...here.apps, ...here.background].find((x) => x.key === key);
    const avail = ov.available?.[product] ?? "";
    const current = installed ? (p?.version ?? m?.version ?? "") : "";
    const own = ui.busy[product]?.busy;
    const state = p?.state === "updating" ? "Updating…" : p?.state === "rollingBack" ? "Going back…" : p?.waiting?.closing ? "Closing…" : "";
    const busy = own ?? (state || (i?.look === "work" ? i.button : ""));
    const base = { key, product, name, installed, current, busy, log: false, bad: false, note: "" };
    if (!installed) {
      const v = L.addVersion(news.add?.find((x) => x.product === product), ov.releaseChannel?.channel);
      return { ...base, newest: v?.version ?? "", update: false, open: null, change: i?.act === "installNow" ? "installNow" : i?.act === "install" || (m?.available && !!machine?.role) ? "install" : null, back: "", note: i?.later || (i?.problem ?? (m && !m.available ? (m.note ?? "") : "")), bad: i?.button === "Try again" };
    }
    const crashed = !!p && L.card(ov, p).crashed;
    const lu = p?.lastUpdate;
    const undone = !!lu && lu.result !== "installed" && !ui.busy[product]?.dismissed;
    let open: ProgramRow["open"] = null;
    if (p && L.isApp(ov, product) && product !== "vesper-launcher") {
      const c = L.card(ov, p);
      open = { label: crashed ? "Start again" : c.stop ? "Stop" : "Start", act: c.stop ? "stop" : "start", on: c.stop };
    } else if (i?.act === "open") {
      open = { label: i.look === "running" ? "Running" : "Open", act: "open", on: i.look === "running" };
    }
    const note = crashed
      ? "Stopped by itself."
      : undone
        ? `The update didn't work, so nothing changed: ${lu.message}`
        : p?.waiting && !p.waiting.closing
          ? L.waitingLine(p, ov.status.machineName)
          : (i?.problem ?? "");
    return {
      ...base,
      newest: avail || (looked ? current : ""),
      update: !!avail && local,
      open,
      change: m ? "uninstall" : null,
      back: lu?.result === "installed" && p?.previous && local ? p.previous : "",
      note,
      bad: crashed || undone || !!i?.problem,
      log: (crashed || undone) && L.hasLog(ov, product),
    };
  };
  const defs = [...APPS, ...BACKGROUND];
  const rows = defs.flatMap(([key, name]) => {
    const m = machine?.products.find((x) => x.key === key);
    return m ? [row(key, m.product ?? "", name, m)] : [];
  });
  // What the Launcher looks after beside those: itself.
  for (const p of ov.status.products) if (!rows.some((r) => r.product === p.product)) rows.push(row(p.product, p.product, p.name, undefined));
  return rows;
}
