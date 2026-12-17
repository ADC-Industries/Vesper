// Site ▸ Displays (Vesper Mosaic, docs/MOSAIC-DISPLAY-PLAN.md): the pure logic, unit tested.
// Every screen of the site's display boxes as one grid, what each shows in words and the feed
// picker's choices. The wall designer's logic (round M2) is at the end.

import { signageLabel } from "./signage";
import { productName } from "./updates";
import type { DisplayMode, IdnNodeStatus, MosaicBox, MosaicSound, MosaicSoundDevice, MosaicChannel, MosaicFeed, MosaicScreen, MosaicScreenSettings, MosaicScreenStatus, MosaicSlideshow, MosaicState, MosaicWall, MosaicWallCell, PutMosaicWall } from "$protocol";
import type { Status } from "@vesper/ui";

/** One tile of the grid: a screen of a box. */
export interface DisplayTile {
  box: MosaicBox;
  screen: MosaicScreen;
  /** Unique key (`machine/number`). */
  key: string;
}

/** Every screen of the display boxes, by box then number. */
export function displayTiles(state: MosaicState | null): DisplayTile[] {
  if (!state) return [];
  return state.boxes.flatMap((b) => b.screens.map((s) => ({ box: b, screen: s, key: `${b.machine}/${s.number}` })));
}

/** Boxes with no screen to show (not reached yet, address unknown): listed apart. */
export function boxesWithoutScreens(state: MosaicState | null): MosaicBox[] {
  return state ? state.boxes.filter((b) => b.screens.length === 0) : [];
}

/** A screen's settings as the detail panel edits them: never its wall tile, which is the
 * wall's to set (H08-1: a tile sent back after the wall went would crop the screen again). */
export function editableSettings(s: MosaicScreenSettings): MosaicScreenSettings {
  const { tile: _tile, ...rest } = s;
  return { ...rest };
}

/** A box plays a screen's sound: it said `audio` (S1). */
export function hasSound(box: Pick<MosaicBox, "capabilities">): boolean {
  return !!box.capabilities?.includes("audio");
}

/** A screen's sound when switched on: the box's default card at 0 dB. */
export function newSound(): MosaicSound {
  return { device: "default", volumeDb: 0, mute: false };
}

/** The volume slider's range, dB (the box's own limits). */
export const SOUND_DB = { min: -60, max: 12 } as const;

/** A volume for people: "0 dB", "−6.5 dB", "+3 dB". */
export function dbLabel(v: number): string {
  const r = Math.round(v * 10) / 10;
  if (r === 0) return "0 dB";
  return `${r > 0 ? "+" : "−"}${Math.abs(r)} dB`;
}

/** The sound card picker's choices: the box's default, then its cards (the default one says
 * so); a card set before that the box doesn't list now stays, marked. */
export function soundDeviceChoices(devices: readonly MosaicSoundDevice[] | null, current: string | undefined): { value: string; label: string }[] {
  const def = devices?.find((d) => d.default);
  const out = [{ value: "default", label: def ? `The box's default (${def.name})` : "The box's default" }];
  for (const d of devices ?? []) out.push({ value: d.id, label: `${d.name}${d.channels ? ` · ${d.channels} ch` : ""}` });
  if (current && current !== "default" && !out.some((o) => o.value === current)) out.push({ value: current, label: `${current} (not listed now)` });
  return out;
}

/** Two screens' settings are the same (the wall tile aside). */
export function sameSettings(a: MosaicScreenSettings, b: MosaicScreenSettings): boolean {
  const ea = editableSettings(a) as unknown as Record<string, unknown>;
  const eb = editableSettings(b) as unknown as Record<string, unknown>;
  const keys = new Set([...Object.keys(ea), ...Object.keys(eb)]);
  return [...keys].every((k) => JSON.stringify(ea[k]) === JSON.stringify(eb[k]));
}

/** What Save settings sends (H08-1): the screen's settings as the server has them now, with
 * only the fields the operator changed since the draft was copied (`base`), never a tile. A
 * change another admin made meanwhile to another field stays. */
export function settingsToSave(base: MosaicScreenSettings, draft: MosaicScreenSettings, current: MosaicScreenSettings): MosaicScreenSettings {
  const b = editableSettings(base) as unknown as Record<string, unknown>;
  const d = editableSettings(draft) as unknown as Record<string, unknown>;
  const out = editableSettings(current) as unknown as Record<string, unknown>;
  for (const k of new Set([...Object.keys(b), ...Object.keys(d)])) {
    if (JSON.stringify(b[k]) === JSON.stringify(d[k])) continue;
    if (d[k] === undefined) delete out[k];
    else out[k] = d[k];
  }
  const s = out as unknown as MosaicScreenSettings;
  return { ...s, rotation: Number(s.rotation) };
}

/** A screen's name for people: "Lobby Display · 2 HDMI-1". */
export function screenLabel(t: Pick<DisplayTile, "box" | "screen">): string {
  return `${t.box.name} · ${t.screen.number}${t.screen.name ? ` ${t.screen.name}` : ""}`;
}

/** What a feed is, in words. */
export function feedLabel(feed: MosaicFeed, channels: readonly MosaicChannel[]): string {
  switch (feed.kind) {
    case "none":
      return "Nothing (desktop)";
    case "source":
      return feed.source;
    case "channel": {
      const c = channels.find((x) => x.id === feed.channel);
      return c ? `Channel ${c.name}${c.source ? ` · ${c.source}` : " · no source"}` : "A deleted channel";
    }
  }
}

const STATUS: Record<MosaicScreenStatus, { label: string; status: Status }> = {
  showing: { label: "Showing", status: "ok" },
  connecting: { label: "Connecting", status: "info" },
  lost: { label: "Feed lost · last picture", status: "warn" },
  fallback: { label: "Fallback", status: "warn" },
  idle: { label: "Idle", status: "off" },
  offline: { label: "Offline", status: "error" },
  error: { label: "Error", status: "error" },
  unknown: { label: "Unknown state", status: "off" },
};

/** Words for a screen whose box is away with a change kept for it (`MosaicScreen.waiting`). */
export const WAITING_TEXT = "Waiting for the box: your change is kept and goes to it when it's back";

/** A screen's state in words and colour (a test pattern up says so; a change kept for a box
 * that is away: "waiting for the box"). */
export function screenStatus(s: Pick<MosaicScreen, "status" | "testPattern" | "problem" | "waiting">): { label: string; status: Status; title?: string } {
  const base = STATUS[s.status] ?? { label: s.status, status: "off" as Status };
  if (s.waiting) return { label: `${base.label} · change waiting`, status: "warn", title: [WAITING_TEXT, s.problem].filter((x) => x).join("\n") };
  const label = s.testPattern ? `${base.label} · test pattern` : base.label;
  return { label, status: s.testPattern && base.status === "ok" ? "info" : base.status, title: s.problem ?? undefined };
}

/** The feed picker's value for a feed: `none`, `s:<source>`, `c:<channel id>`. */
export function feedValue(feed: MosaicFeed): string {
  return feed.kind === "none" ? "none" : feed.kind === "source" ? `s:${feed.source}` : `c:${feed.channel}`;
}

/** The feed a picker value names. */
export function parseFeed(v: string): MosaicFeed {
  if (v.startsWith("s:")) return { kind: "source", source: v.slice(2) };
  if (v.startsWith("c:")) return { kind: "channel", channel: v.slice(2) };
  return { kind: "none" };
}

/** The feed picker's choices: nothing, every channel, every source on the network (and the
 * current source when it isn't listed now); a signage channel's source reads "Signage: Lobby". */
export function feedChoices(sources: readonly string[], channels: readonly MosaicChannel[], current?: MosaicFeed): { value: string; label: string }[] {
  const out = [{ value: "none", label: "Nothing (desktop)" }];
  for (const c of channels) out.push({ value: `c:${c.id}`, label: `Channel: ${c.name}` });
  const names = [...sources];
  if (current?.kind === "source" && !names.includes(current.source)) names.unshift(current.source);
  for (const s of names) out.push({ value: `s:${s}`, label: signageLabel(s) ?? s });
  return out;
}

/** The sources a channel can point at (OMT sources are the server's own to receive, not a
 * display box's: a box shows IDN sources). */
export function displaySources(names: readonly string[]): string[] {
  return names.filter((n) => !n.startsWith("omt:"));
}

/** A one-line summary of a box's screens for Site ▸ Devices: "2 screens · Main, Idle". */
export function boxSummary(b: MosaicBox, channels: readonly MosaicChannel[]): string {
  if (!b.reachable) return b.problem ? `Displays: ${b.problem}` : "Displays: not reached yet";
  const n = b.screens.length;
  const what = b.screens.map((s) => (s.feed.kind === "none" ? "idle" : feedLabel(s.feed, channels).replace(/ · .*$/, ""))).join(", ");
  return `${n} screen${n === 1 ? "" : "s"}${n ? ` · ${what}` : ""}`;
}

/** One of this server's own displays, read-only here: what drives it (Vesper's outputs). */
export interface OwnDisplay {
  id: string;
  name: string;
  connected: boolean;
  /** "Stage output → Stage screen" for each output on it. */
  drivenBy: string[];
}

/** This server's own displays with the outputs (and their screens) that drive them. */
export function ownDisplays(
  displays: readonly { id: string; name: string; connected: boolean; boundTo: readonly string[] }[],
  outputs: readonly { id: string; name?: string; screen: string }[],
  screens: readonly { id: string; name?: string }[],
): OwnDisplay[] {
  return displays.map((d) => ({
    id: d.id,
    name: d.name && d.name !== d.id ? `${d.name} (${d.id})` : d.id,
    connected: d.connected,
    drivenBy: d.boundTo.map((oid) => {
      const o = outputs.find((x) => x.id === oid);
      const s = o && screens.find((x) => x.id === o.screen);
      return o ? `${o.name || "Output"}${s?.name ? ` → ${s.name}` : ""}` : "An output";
    }),
  }));
}

// ---- Video walls (round M2): the wall designer's pure logic. ----

/** The drag type of a display screen (`machine/number`): from the Displays grid or the
 * designer's list into a wall's cell. */
export const SCREEN_DRAG = "application/x-vesper-mosaic-screen";

/** A wall being designed (`PutMosaicWall` with its cells always listed). */
export type WallDraft = Omit<PutMosaicWall, "cells" | "feed"> & { cells: MosaicWallCell[]; feed: MosaicFeed };

/** A new wall: 1 × 2, no bezels, nothing shown. */
export function emptyWall(name = ""): WallDraft {
  return { name, rows: 1, columns: 2, bezelMm: [0, 0], feed: { kind: "none" }, cells: [] };
}

/** A wall as a draft to edit. */
export function draftOf(w: MosaicWall): WallDraft {
  return {
    name: w.name,
    rows: w.rows,
    columns: w.columns,
    bezelMm: [...w.bezelMm] as [number, number],
    ...(w.screenMm ? { screenMm: [...w.screenMm] as [number, number] } : {}),
    feed: w.feed,
    cells: w.cells.map((c) => ({ ...c })),
  };
}

/** What Save wall sends (H08-2): the draft, but while the designer's own feed picker wasn't
 * changed (`feedChanged`), the feed the wall shows now: a feed changed meanwhile (the card's
 * Shows, another Oriel) isn't reverted by a change of geometry or cells. */
export function wallBody(d: WallDraft, live: Pick<MosaicWall, "feed"> | undefined, feedChanged: boolean): WallDraft {
  const body: WallDraft = { ...d, name: d.name.trim(), feed: !feedChanged && live ? live.feed : d.feed };
  if (!body.screenMm || !(body.screenMm[0] > 0 && body.screenMm[1] > 0)) delete body.screenMm;
  return body;
}

/** A cell's place in the wall's picture, as fractions of the whole (0 to 1). */
export interface CellBox {
  row: number;
  column: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The wall's picture: its aspect (width / height, bezels included) and each cell's box. A
 * screen without a size is taken as 16:9; bezels then count as millimetres of a 1000 mm wide
 * screen. */
export function wallLayout(w: Pick<PutMosaicWall, "rows" | "columns" | "bezelMm" | "screenMm">): { aspect: number; cells: CellBox[] } {
  const rows = Math.max(1, w.rows);
  const cols = Math.max(1, w.columns);
  const [sw, sh] = w.screenMm && w.screenMm[0] > 0 && w.screenMm[1] > 0 ? w.screenMm : [1000, 562.5];
  const bh = Math.max(0, w.bezelMm[0] || 0);
  const bv = Math.max(0, w.bezelMm[1] || 0);
  const W = cols * sw + (cols - 1) * bh;
  const H = rows * sh + (rows - 1) * bv;
  const cells: CellBox[] = [];
  for (let r = 0; r < rows; r++)
    for (let c = 0; c < cols; c++) cells.push({ row: r, column: c, x: (c * (sw + bh)) / W, y: (r * (sh + bv)) / H, w: sw / W, h: sh / H });
  return { aspect: W / H, cells };
}

/** Puts a screen in a cell (`null`: empties it). A screen already elsewhere in the wall moves;
 * whoever was in the cell leaves. */
export function placeScreen(cells: readonly MosaicWallCell[], row: number, column: number, screen: { machine: string; screen: number } | null): MosaicWallCell[] {
  const out = cells.filter((c) => !(c.row === row && c.column === column) && !(screen && c.machine === screen.machine && c.screen === screen.screen));
  if (screen) out.push({ row, column, machine: screen.machine, screen: screen.screen });
  return out.sort((a, b) => a.row - b.row || a.column - b.column);
}

/** The draft with another size: cells outside it leave. A size that isn't a number (an
 * emptied field) keeps the current one (H08-3). */
export function resizeWall(d: WallDraft, rows: number, columns: number): WallDraft {
  const size = (v: number, cur: number) => (Number.isFinite(v) ? Math.min(16, Math.max(1, Math.round(v))) : cur);
  const r = size(rows, d.rows);
  const c = size(columns, d.columns);
  return { ...d, rows: r, columns: c, cells: d.cells.filter((x) => x.row < r && x.column < c) };
}

/** What's wrong with a draft before it is sent (the server checks again), or null. */
export function wallProblem(d: WallDraft, walls: readonly MosaicWall[], editing: string | null): string | null {
  const name = d.name.trim();
  if (!name) return "Give the wall a name";
  if ([...name].length > 48) return "The name is at most 48 characters";
  if (walls.some((w) => w.id !== editing && w.name.toLowerCase() === name.toLowerCase())) return "A wall has that name";
  if (d.rows < 1 || d.rows > 16 || d.columns < 1 || d.columns > 16) return "1 to 16 rows and columns";
  if (d.bezelMm.some((b) => !(b >= 0 && b <= 10000))) return "Bezels: 0 to 10000 mm";
  const hasSize = !!d.screenMm && d.screenMm[0] > 0 && d.screenMm[1] > 0;
  if ((d.bezelMm[0] > 0 || d.bezelMm[1] > 0) && !hasSize) return "With bezels, give the screens' visible size";
  return null;
}

/** The screens a wall may use: every display screen not in another wall. */
export function freeScreens(tiles: readonly DisplayTile[], editing: string | null): DisplayTile[] {
  return tiles.filter((t) => !t.screen.wall || t.screen.wall === editing);
}

/** A wall cell's screen as a key (`machine/number`), or "" for none. */
export function cellKey(cells: readonly MosaicWallCell[], row: number, column: number): string {
  const c = cells.find((x) => x.row === row && x.column === column);
  return c ? `${c.machine}/${c.screen}` : "";
}

/** A wall cell's screen that no box lists now (its box was removed, or doesn't list it). */
export function unlistedScreenLabel(screen: number): string {
  return `Screen ${screen} (not listed now)`;
}

/** A designer cell's picker: Empty, then every free screen ("(moves here)" when it is in
 * another cell). The cell's own screen stays listed and selected even when no box lists it now
 * (R1-5), so Save keeps it: the server doesn't check a wall's screens against their boxes again. */
export function cellChoices(cells: readonly MosaicWallCell[], row: number, column: number, free: readonly DisplayTile[]): { value: string; label: string }[] {
  const cur = cellKey(cells, row, column);
  const placed = new Set(cells.map((c) => `${c.machine}/${c.screen}`));
  const out = [{ value: "", label: "Empty" }];
  const p = cur ? parseKey(cur) : null;
  if (p && !free.some((t) => t.key === cur)) out.push({ value: cur, label: unlistedScreenLabel(p.screen) });
  for (const t of free) out.push({ value: t.key, label: screenLabel(t) + (placed.has(t.key) && t.key !== cur ? " (moves here)" : "") });
  return out;
}

/** The screen a key names. */
export function parseKey(key: string): { machine: string; screen: number } | null {
  const i = key.lastIndexOf("/");
  if (i <= 0) return null;
  const n = Number(key.slice(i + 1));
  return Number.isInteger(n) && n >= 1 ? { machine: key.slice(0, i), screen: n } : null;
}

/** A wall's state in words and colour: its tiles' worst, and whether they are in step. */
export function wallStatus(w: Pick<MosaicWall, "status" | "synced" | "cells" | "delayMs" | "lateRecently">): { label: string; status: Status } {
  if (!w.cells.length) return { label: "No screens yet", status: "off" };
  const base = STATUS[w.status] ?? { label: w.status, status: "off" as Status };
  if (w.status !== "showing") return base;
  if (!w.synced) return { label: w.lateRecently ? "Showing · out of step" : "Showing · not in sync", status: "warn" };
  return { label: `In step${w.delayMs != null ? ` · ${Math.round(w.delayMs)} ms` : ""}`, status: "ok" };
}

/** One tile's frame sync on a wall card: its cell, its screen, the box's figures in words, and
 * whether it is in step (in the wall's group, no late pictures lately). */
export interface TileSync {
  cell: string;
  screen: string;
  text: string;
  ok: boolean;
}

/** Every tile's frame sync, by row then column (D5): the sync group's mode and delay and the
 * pictures dropped late, as each box reports them; a tile not showing says so. */
export function tileSyncs(w: Pick<MosaicWall, "name" | "cells">, tiles: readonly DisplayTile[]): TileSync[] {
  const group = `wall:${w.name}`;
  return [...w.cells]
    .sort((a, b) => a.row - b.row || a.column - b.column)
    .map((c) => {
      const t = tiles.find((x) => x.box.machine === c.machine && x.screen.number === c.screen);
      const cell = `R${c.row + 1} C${c.column + 1}`;
      const screen = t ? screenLabel(t) : unlistedScreenLabel(c.screen);
      if (!t || t.screen.status !== "showing") {
        return { cell, screen, text: t ? (STATUS[t.screen.status]?.label ?? t.screen.status) : "Not listed now", ok: false };
      }
      const y = t.screen.sync;
      if (!y) return { cell, screen, text: "No frame sync", ok: false };
      const late = `${y.late} late${y.lateRecently ? ` (${y.lateRecently} lately)` : ""}`;
      const parts = [y.mode, `${Math.round(y.delayMs)} ms`, late];
      if (y.group !== group) parts.push(`in ${y.group || "no group"}`);
      return { cell, screen, text: parts.join(" · "), ok: y.group === group && !y.lateRecently };
    });
}

/** The source a feed shows now (a channel resolved; "" none). */
export function feedSource(feed: MosaicFeed, channels: readonly MosaicChannel[]): string {
  if (feed.kind === "source") return feed.source;
  if (feed.kind === "channel") return channels.find((c) => c.id === feed.channel)?.source ?? "";
  return "";
}

/** "Row 1, column 2". */
export function cellName(row: number, column: number): string {
  return `Row ${row + 1}, column ${column + 1}`;
}

/** Where a box's address came from, in words (M3-2): an admin's overrides the site's. */
export function addressNote(b: Pick<MosaicBox, "address" | "addressFrom" | "name" | "reachable">): string {
  const from =
    b.addressFrom === "admin"
      ? "set here (it overrides where the site sees the box)"
      : b.addressFrom === "site"
        ? "where the site sees its IDN Node"
        : b.addressFrom === "join"
          ? "where it asked to join from"
          : b.addressFrom === "launcher"
            ? "where its Vesper Launcher reports from"
            : "not known yet";
  return b.reachable ? `Address ${from}` : `${b.name} isn't answering · address ${from}`;
}

/** The application carrying a machine's IDN Node (its release product, `vesper`), which
 *  installs the machine's updates; `null`: none reported. */
export function updatesNote(b: { updateManagedBy?: string | null }): string | null {
  return b.updateManagedBy ? `Carried by ${productName(b.updateManagedBy)}` : null;
}

/** How many boxes have the logo on their screens, in words. */
export function logoNote(state: MosaicState | null): string {
  const boxes = state?.boxes ?? [];
  if (!state?.logo) return "No logo: boxes show their own, or black.";
  const on = boxes.filter((b) => b.logoState === "onBox").length;
  const failed = boxes.filter((b) => b.logoState === "failed").length;
  const notKept = boxes.filter((b) => b.logoState === "notKept").length;
  const more = [failed ? `${failed} failed` : "", notKept ? `${notKept} can't keep one yet` : ""].filter(Boolean).join(", ");
  return `${state.logo.width} × ${state.logo.height} · on ${on} of ${boxes.length} display box${boxes.length === 1 ? "" : "es"}${more ? ` (${more})` : ""}`;
}

/** A box's logo state in words (`notKept`: a note, not a problem). */
export function boxLogoNote(b: Pick<MosaicBox, "logoState">): string {
  switch (b.logoState) {
    case "onBox":
      return "On the box";
    case "failed":
      return "Failed";
    case "notKept":
      return "This box's version doesn't keep a logo yet";
    default:
      return "Not sent yet";
  }
}

/**
 * This server's IDN Node in words (`SiteStatus.idnNode`): hosted in the server, a client of a
 * Node already installed on the machine, or none (the channels then can't be routers: each
 * screen gets the channel's source itself). `problem`: shown as a problem (also when the server
 * stopped opening the site's approval window for it: `admissionProblem`).
 */
export function idnNodeNote(n: IdnNodeStatus | null | undefined): { text: string; problem: boolean } | null {
  if (!n) return null;
  const site = n.siteState ? ` · site: ${n.siteState === "none" ? "not joined" : n.siteState.replace(/_/g, " ")}` : "";
  const clock = n.clockLocked === undefined ? "" : n.clockLocked ? " · site clock locked" : " · site clock not locked";
  switch (n.mode) {
    case "hosted":
      if (n.admissionProblem) return { text: `This server's IDN Node runs inside Vesper${site} · ${n.admissionProblem}`, problem: true };
      return { text: `This server's IDN Node runs inside Vesper${site}${clock}`, problem: false };
    case "client":
      if (n.admissionProblem) return { text: `This server uses the IDN Node already running on this machine · ${n.admissionProblem}`, problem: true };
      return { text: `This server uses the IDN Node already running on this machine${clock}`, problem: false };
    default: {
      const why = n.reason ? ` (${n.reason})` : "";
      return { text: `This server has no IDN Node${why}: each screen gets the channel's source itself`, problem: true };
    }
  }
}

/** The program a display box runs, in words (D3): Vesper Mosaic Display and its version. */
/**
 * What the box's IDN Node last did with its sites, for the box's panel: "Switched to Example
 * Church (auto)" when it came back by itself, a site that revoked it, and the other sites it
 * remembers. `null`: nothing to say.
 */
export function boxSiteText(b: Pick<MosaicBox, "siteNotice" | "otherSites">): string | null {
  const parts: string[] = [];
  const n = b.siteNotice;
  if (n) {
    const site = n.site || "another site";
    if (n.kind === "switched") parts.push(`Switched to ${site}${n.auto ? " (auto)" : ""}${n.auto && n.from ? `: ${n.from} was out of reach` : ""}.`);
    else if (n.kind === "revoked") parts.push(`${site} revoked this box.`);
    else if (n.kind === "tooMany") parts.push(`It remembers too many sites${n.max ? ` (at most ${n.max})` : ""}: forget one on the box.`);
    else if (n.text) parts.push(n.text);
  }
  const others = b.otherSites ?? [];
  if (others.length) parts.push(`Also remembers ${others.join(", ")}.`);
  return parts.length ? parts.join(" ") : null;
}

export function boxProduct(b: Pick<MosaicBox, "version">): string {
  return b.version ? `Vesper Mosaic Display ${b.version}` : "Vesper Mosaic Display";
}

/** A display mode in words: "1920×1080 · 59.94 Hz". */
export function modeLabel(m: DisplayMode): string {
  const hz = m.refreshMhz / 1000;
  const rate = Number.isInteger(hz) ? String(hz) : hz.toFixed(2).replace(/0+$/, "");
  return `${m.width}×${m.height} · ${rate} Hz`;
}

/** A mode as a select's value ("" for the display's preferred one). */
export function modeValue(m: DisplayMode | null | undefined): string {
  return m ? `${m.width}x${m.height}@${m.refreshMhz}` : "";
}

/** A select's value back as a mode (`null`: the display's preferred one). */
export function parseMode(v: string): DisplayMode | null {
  const m = /^(\d+)x(\d+)@(\d+)$/.exec(v);
  return m ? { width: Number(m[1]), height: Number(m[2]), refreshMhz: Number(m[3]) } : null;
}

/** The modes a screen can be set to: its display's preferred one first, then the display's
 *  own (and the one set, should the display no longer offer it). */
export function modeChoices(s: Pick<MosaicScreen, "modes" | "mode">): { value: string; label: string }[] {
  const out = [{ value: "", label: "The display's preferred mode" }];
  const modes = [...(s.modes ?? [])];
  if (s.mode && !modes.some((m) => modeValue(m) === modeValue(s.mode))) modes.push(s.mode);
  for (const m of modes) out.push({ value: modeValue(m), label: modeLabel(m) });
  return out;
}

/** A size in bytes for people (`3.2 MB`). */
function bytesText(n: number): string {
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(n / 1024))} KB`;
}

/** A screen's fallback slideshow in words, with its dot: the signage its feed shows, rendered
 * as stills the box plays when the feed is lost (D9). */
export function slideshowNote(s: MosaicSlideshow): { status: Status; label: string } {
  if (!s.supported) return { status: "off", label: "This box's version doesn't keep a slideshow yet" };
  if (!s.on) return { status: "off", label: "Off" };
  if (s.problem) return { status: "error", label: s.problem };
  if (!s.channel) return { status: "off", label: "Its feed shows no signage channel: nothing to put on the box" };
  if (!s.images) return { status: "info", label: `${s.channel}: being put on the box` };
  const stills = `${s.images} still${s.images === 1 ? "" : "s"}, ${bytesText(Number(s.bytes))}`;
  return { status: s.playing ? "warn" : "ok", label: `${s.channel}: ${stills} on the box${s.playing ? " · playing now (the feed is lost)" : ""}` };
}

/** The words the box shows in the corner while it plays the slideshow (O1). */
export const OFFLINE_MARK_TEXT = "Offline · showing saved slides";

/** What the "offline" mark switch does, in words (O1). */
export function offlineMarkNote(s: Pick<MosaicSlideshow, "on" | "mark" | "supported">): string {
  if (!s.supported || !s.on) return "With the slideshow";
  return s.mark ? `“${OFFLINE_MARK_TEXT}” in the corner while the stills play` : "The stills play without a mark";
}

// ---- Keep in step (lane screens) -------------------------------------------------------------

/** The host part of a source's name ("BOOTH (Front)" → "BOOTH"). */
export function sourceHost(source: string): string {
  const i = source.lastIndexOf(" (");
  return (i > 0 ? source.slice(0, i) : source).trim();
}

/** A screen's "Keep in step" group with the edit applied (`""` or spaces: none). */
export function withStepGroup(s: MosaicScreenSettings, value: string): MosaicScreenSettings {
  const { stepGroup: _old, ...rest } = s;
  const g = value.trim();
  return g ? { ...rest, stepGroup: g } : rest;
}

/** A screen's "Keep in step" state for its panel: the group, the other screens in it, and how
 * it is going (`null`: not kept in step, or a wall's tile, which keeps its wall's). */
export function stepInfo(
  t: DisplayTile,
  tiles: readonly DisplayTile[],
  channels: readonly MosaicChannel[],
): { group: string; others: string[]; status: Status; text: string } | null {
  const g = t.screen.settings.stepGroup?.trim();
  if (!g || t.screen.wall) return null;
  const mates = tiles.filter((x) => x.key !== t.key && !x.screen.wall && x.screen.settings.stepGroup?.trim() === g);
  const others = mates.map(screenLabel);
  const out = (status: Status, text: string) => ({ group: g, others, status, text });
  if (!t.box.capabilities?.includes("walls") || !t.box.capabilities.includes("sync")) return out("warn", "This box's version can't keep screens in step: update it.");
  const hosts = [...new Set([t, ...mates].map((x) => feedSource(x.screen.feed, channels)).filter(Boolean).map(sourceHost))];
  if (hosts.length > 1)
    return out("warn", `Screens kept in step need their feeds from one Vesper server whose outputs are in the group “${g}”; these come from ${hosts.join(", ")}.`);
  const y = t.screen.sync;
  if (!y) return out("off", t.screen.status === "showing" ? "No frame sync reported yet." : "In step once it shows its feed.");
  if (y.group !== `step:${g}`) return out("warn", `In another sync group (${y.group}).`);
  const late = y.lateRecently ? ` · ${y.lateRecently} picture${y.lateRecently === 1 ? "" : "s"} late lately` : "";
  return out(y.lateRecently ? "warn" : "ok", `In step · shared delay ${Math.round(y.delayMs)} ms${late}`);
}
