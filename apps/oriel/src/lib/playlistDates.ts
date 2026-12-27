// A playlist's date and which servers keep its media ("Keep downloaded"), in words. Plain
// functions, unit tested (playlistDates.test.ts). A date is a calendar date without a time zone:
// it is never turned into a moment, so it reads the same on every computer.

import type { KeepDownloaded, ServiceDate, SiteServer } from "$protocol";

/** What a playlist's "Date and Downloads…" sets. */
export interface PlaylistSettings {
  serviceDate: ServiceDate | null;
  keep: KeepDownloaded;
}

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const LONG_DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** The date's parts as a local Date at noon (only its calendar fields are used); null: unreadable. */
function day(d: ServiceDate): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(d.date);
  if (!m) return null;
  const t = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 12);
  return t.getMonth() === Number(m[2]) - 1 ? t : null;
}

/** Beside the name: "Today", "Sun 27 Dec", with the year when it is half a year away or more. */
export function dateNote(d: ServiceDate | null | undefined, now = new Date()): string | null {
  const t = d ? day(d) : null;
  if (!t) return null;
  if (t.toDateString() === now.toDateString()) return "Today";
  const near = Math.abs(t.getTime() - now.getTime()) < 182 * 86_400_000;
  return `${DAYS[t.getDay()]} ${t.getDate()} ${MONTHS[t.getMonth()]}${near ? "" : ` ${t.getFullYear()}`}`;
}

/** The tooltip: "Sunday 27 Dec 2026, 10:00". */
export function dateText(d: ServiceDate | null | undefined): string | null {
  const t = d ? day(d) : null;
  if (!d || !t) return null;
  return `${LONG_DAYS[t.getDay()]} ${t.getDate()} ${MONTHS[t.getMonth()]} ${t.getFullYear()}${d.time ? `, ${d.time}` : ""}`;
}

/** "Kept downloaded on every server", "Kept downloaded on Chapel, Hall"; null: not marked. */
export function keepText(k: KeepDownloaded | null | undefined): string | null {
  if (k?.on === "everywhere") return "Kept downloaded on every server";
  if (k?.on === "servers") return `Kept downloaded on ${k.servers.map((s) => s.name || "a server").join(", ")}`;
  return null;
}

/** A server in the dialog's list. */
export interface ServerRow {
  id: string;
  name: string;
  /** It holds this library, so it has every file anyway. */
  holds: boolean;
  /** Chosen, but no longer in the site. */
  gone: boolean;
  note: string | null;
}

/**
 * The site's servers to choose from, then those chosen that aren't among them. `library`: the
 * server that holds the library shown. `complete`: the list is the whole site's (else a missing
 * server may just not be listed).
 */
export function serverRows(servers: readonly SiteServer[], chosen: readonly { id: string; name?: string }[], library: string | null, complete: boolean): ServerRow[] {
  const rows: ServerRow[] = servers.map((s) => {
    const holds = s.serverId === library;
    return { id: s.serverId, name: s.name || "A server", holds, gone: false, note: holds ? "Holds the library: always has everything" : library && s.shows && s.shows !== library ? "Shows another library now" : null };
  });
  for (const c of chosen) {
    if (rows.some((r) => r.id === c.id)) continue;
    rows.push({ id: c.id, name: c.name || "A server", holds: false, gone: complete, note: complete ? "No longer in this site" : "Can't be checked now" });
  }
  return rows;
}

/** The mark for the choice made in the dialog (no server chosen: off). */
export function keepOf(on: "off" | "everywhere" | "servers", ids: ReadonlySet<string>, rows: readonly ServerRow[]): KeepDownloaded {
  if (on === "everywhere") return { on };
  const servers = rows.filter((r) => ids.has(r.id)).map((r) => ({ id: r.id, name: r.name }));
  return on === "servers" && servers.length ? { on, servers } : { on: "off" };
}
