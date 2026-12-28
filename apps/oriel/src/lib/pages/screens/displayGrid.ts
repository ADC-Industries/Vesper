// Screens ▸ Displays: the one grid of every screen the operator has (unit tested): the displays
// plugged into this server (Vesper's own outputs, set up on the Screens tab) first, then the
// display boxes' screens (Vesper Mosaic Display, mosaic.ts). What each shows and how it is doing,
// in words.

import type { DisplayInfo, OutputState, ScreenState } from "$protocol";
import type { Status } from "@vesper/ui";
import type { DisplayTile } from "./mosaic";

/** An output that drives one of this server's displays. */
export interface OwnOutput {
  id: string;
  name: string;
  /** Its screen's id and name. */
  screen: string;
  screenName: string;
  /** The part of the screen it shows (0 first; absent: the whole screen). */
  part?: number;
  /** The output as it runs now (absent: it or its screen is switched off). */
  state?: OutputState;
  /** Its screen isn't switched off (a screen that is off sends black). */
  screenOn: boolean;
  testPattern: boolean;
}

/** A display plugged into this server. */
export interface OwnTile {
  kind: "own";
  key: string;
  display: DisplayInfo;
  name: string;
  outputs: OwnOutput[];
}

/** One tile of the grid. */
export type GridTile = OwnTile | ({ kind: "box" } & DisplayTile);

/** This server's displays with what drives them. A connector with nothing plugged in is listed
 * only while an output is meant for it. */
export function ownTiles(
  displays: readonly DisplayInfo[],
  outputs: readonly { id: string; name?: string; screen: string; tile?: number | null }[],
  screens: readonly { id: string; name?: string }[],
  live: readonly Pick<ScreenState, "id" | "enabled" | "testPattern" | "outputs">[],
): OwnTile[] {
  return displays
    .filter((d) => d.connected || d.boundTo.length > 0)
    .map((d) => ({
      kind: "own" as const,
      key: `own/${d.id}`,
      display: d,
      name: d.name || d.id,
      outputs: d.boundTo.map((id) => {
        const o = outputs.find((x) => x.id === id);
        const run = live.find((s) => s.outputs.some((x) => x.binding === id));
        const screen = o?.screen ?? run?.id ?? "";
        return {
          id,
          name: o?.name || "Output",
          screen,
          screenName: screens.find((s) => s.id === screen)?.name || "A screen",
          ...(o?.tile != null ? { part: o.tile } : {}),
          ...(run ? { state: run.outputs.find((x) => x.binding === id)! } : {}),
          screenOn: run?.enabled ?? false,
          testPattern: !!run?.testPattern,
        };
      }),
    }));
}

/** Every tile: this server's displays, then the display boxes' screens. */
export function gridTiles(own: readonly OwnTile[], boxes: readonly DisplayTile[]): GridTile[] {
  return [...own, ...boxes.map((t) => ({ kind: "box" as const, ...t }))];
}

/** What one of this server's displays shows, in words. */
export function ownShows(t: Pick<OwnTile, "outputs">): string {
  if (!t.outputs.length) return "No screen uses it";
  return t.outputs.map((o) => `${o.screenName}${o.part != null ? ` · part ${o.part + 1}` : ""}`).join(", ");
}

/** Where it is plugged in and its size: "This server · HDMI-A-1 · 1920×1080". */
export function ownPlace(t: Pick<OwnTile, "display" | "outputs">): string {
  const run = t.outputs.find((o) => o.state)?.state ?? t.display.preferred ?? t.display.modes[0];
  return ["This server", t.display.id, ...(t.display.connected && run ? [`${run.width}×${run.height}`] : [])].join(" · ");
}

/** How one of this server's displays is doing. */
export function ownStatus(t: Pick<OwnTile, "display" | "outputs">): { label: string; status: Status; title?: string } {
  if (!t.display.connected) return { label: "Nothing plugged in", status: "warn" };
  if (!t.outputs.length) return { label: "Not used", status: "off" };
  const bad = t.outputs.find((o) => o.state && o.state.status !== "ok");
  if (bad) return { label: bad.state!.status === "error" ? "Error" : "Not showing", status: "error", ...(bad.state!.detail ? { title: bad.state!.detail } : {}) };
  const running = t.outputs.filter((o) => o.state);
  if (!running.length) return { label: "Switched off", status: "off" };
  if (running.some((o) => o.testPattern)) return { label: "Showing · test pattern", status: "info" };
  if (running.every((o) => !o.screenOn)) return { label: "Black · its screens are off", status: "off" };
  return { label: "Showing", status: "ok" };
}

/** The screens a test pattern on these displays goes to (each once). A pattern is the screen's:
 * its other outputs show it too. */
export function ownScreens(tiles: readonly OwnTile[]): string[] {
  return [...new Set(tiles.filter((t) => t.display.connected).flatMap((t) => t.outputs.filter((o) => o.state).map((o) => o.screen)))];
}

const n = (k: number, one: string, many = `${one}s`) => `${k} ${k === 1 ? one : many}`;

/** "2 displays on this server · 6 screens on 4 display boxes". */
export function gridSummary(own: number, screens: number, boxes: number): string {
  const parts = [n(own, "display") + " on this server"];
  if (boxes) parts.push(`${n(screens, "screen")} on ${n(boxes, "display box", "display boxes")}`);
  return parts.join(" · ");
}

/** The one line about display boxes never reached (`null`: none). */
export function notReachedLine(count: number): string | null {
  if (!count) return null;
  return count === 1
    ? "1 display box hasn't been reached yet. Set its address in Vesper Site Manager."
    : `${count} display boxes haven't been reached yet. Set their address in Vesper Site Manager.`;
}
