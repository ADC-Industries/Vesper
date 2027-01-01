// The site's phones in words (plain TypeScript, unit tested): people's phones, paired once with
// the site (`/api/v1/phones…`, protocol README "The site's phones"). They are rows of Devices
// like every other (`machines.ts`); what a phone may do is given by the programs that have
// something for it (its in-ear mixes, the in-ear packs a tablet's browser sets: Cantor | Live).

import type { Phone, PhoneExpiry } from "$protocol";
import type { Status } from "@vesper/ui";
import { formatWhen } from "@vesper/client/site";

/** A phone's name, at most this many characters (the server's limit). */
export const PHONE_NAME_MAX = 64;

export const PHONE_EXPIRY: { value: PhoneExpiry; label: string }[] = [
  { value: "archive", label: "archived" },
  { value: "delete", label: "removed" },
];

/** How a phone is. A phone that is off is no fault. */
export function phoneStatus(p: Phone, now = Date.now()): { status: Status; text: string } {
  if (p.state === "archived") return { status: "off", text: "Archived" };
  if (p.state === "pending") return { status: "off", text: p.codeExpiresMs && p.codeExpiresMs > now ? "Waiting for its code" : "Its code ran out" };
  if (p.connected) return { status: "ok", text: "Connected" };
  return { status: "off", text: p.lastSeenMs ? `Last seen ${formatWhen(new Date(p.lastSeenMs).toISOString(), now)}` : "Not seen yet" };
}

/** What it is: "Phone · Android 14 / Pixel 8", "Browser · iPad · Safari". */
export function phoneKind(p: Phone): string {
  const kind = p.kind === "browser" ? "Browser" : "Phone";
  return p.model ? `${kind} · ${p.model}` : kind;
}

/** What it is given in short, for its row (null: nothing, or not known now): a phone its in-ear
 *  mixes, a browser the in-ear packs it sets. */
export const givenChip = (p: Phone): string | null => (p.kind === "browser" ? packsChip(p) : mixesChip(p));

/** The same for its details. */
export const givenText = (p: Phone): string => (p.kind === "browser" ? packsText(p) : mixesText(p));

/** The in-ear packs it sets, in short (null: none, or not known now). */
export function packsChip(p: Phone): string | null {
  if (!p.packs?.length) return null;
  return `Sets ${p.packs.map((k) => k.name).join(", ")}`;
}

/** The in-ear packs it sets, for its details. */
export function packsText(p: Phone): string {
  if (!p.packs) return "In-ear packs: not known now, the sound desk isn't running.";
  if (!p.packs.length) return "No in-ear pack yet: Cantor | Live gives it the packs it may set.";
  return `${packsChip(p)} (given in Cantor | Live).`;
}

/** Its in-ear mixes in short, for its row (null: none, or not known now). */
export function mixesChip(p: Phone): string | null {
  if (!p.mixes?.length) return null;
  return `In-ear mix${p.mixes.length === 1 ? "" : "es"}: ${p.mixes.map((m) => m.name).join(", ")}`;
}

/** Its in-ear mixes, for its details: who gives them, and why they may not be known. */
export function mixesText(p: Phone): string {
  if (!p.mixes) return "In-ear mixes: not known now, the sound desk isn't running.";
  if (!p.mixes.length) return "No in-ear mixes yet: they are given in Cantor | Live.";
  return `${mixesChip(p)} (given in Cantor | Live).`;
}

/** What a new code does, asked first; null: nothing to ask (no phone uses it). */
export function newCodeWarning(p: Pick<Phone, "name" | "state" | "kind">): string | null {
  if (p.state !== "active") return null;
  const [what, its] = p.kind === "browser" ? ["browser", "packs"] : ["phone", "mixes"];
  return `The ${what} paired as ${p.name} stops working at once. The next ${what} that types the new code takes its place, with its name and its ${its}.`;
}

/** Where a browser goes to type its code: its link without the code. */
export const pageOf = (link: string): string => link.split("#")[0]!;

/** How an archived phone comes back: on again as it was, or (it never paired) with a new code. */
export const comesBackWithCode = (p: Pick<Phone, "pairedMs">): boolean => !p.pairedMs;

/** Who may make a phone's new code: operators for one that never paired, else the admins. */
export const mayMakeCode = (p: Pick<Phone, "state" | "pairedMs">, admin: boolean): boolean => admin || (p.state === "pending" && !p.pairedMs);

/** The phone `id` once it paired with the code shown (null: it still waits, or is gone). */
export function pairedNow(phones: readonly Phone[], id: string): Phone | null {
  return phones.find((p) => p.id === id && p.state === "active") ?? null;
}

/** A date input's value (`YYYY-MM-DD`, local) for `ms`; "" for none. */
export function dateValue(ms: number | null | undefined): string {
  if (!ms) return "";
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** The expiry for a date input's value: the end of that day, local (null for ""; undefined for
 *  a date that isn't one). */
export function expiryOf(value: string): number | null | undefined {
  if (!value) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return undefined;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 23, 59, 59);
  return Number.isNaN(d.getTime()) ? undefined : d.getTime();
}
