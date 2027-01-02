// The display machines' upkeep under Devices (plain TypeScript, unit tested): what a machine
// runs, where its address came from, what its IDN Node did with its sites. What each screen
// shows, walls, sound and power are Vesper Oriel's (Screens).

import type { DiagReport, MosaicBox, MosaicState, PutMosaicBox } from "$protocol";
import type { RestClient } from "@vesper/client";
import { plural } from "../format";

const enc = encodeURIComponent;

/** The part of the server's `/mosaic` this app uses. */
export const displaysApi = {
  state: (rest: RestClient) => rest.get<MosaicState>("/mosaic"),
  /** A machine's address set by hand (`""`: the site's own again; admins). */
  putBox: (rest: RestClient, machine: string, body: PutMosaicBox) => rest.request<MosaicState>("PUT", `/mosaic/boxes/${enc(machine)}`, body),
  /** Its screens show who they are. */
  identify: (rest: RestClient, machine: string, seconds: number) => rest.request<void>("POST", `/mosaic/boxes/${enc(machine)}/identify`, { seconds }),
  /** A machine's diagnostics, fetched from it now (operators; `idnPending`: ask again soon). */
  diagnostics: (rest: RestClient, machine: string) => rest.request<DiagReport>("GET", `/mosaic/boxes/${enc(machine)}/diagnostics`, undefined, undefined, { timeoutMs: 20_000 }),
};

/** A display machine in a line, under its name in Devices: "Display machine · 2 screens". */
export function boxSummary(b: Pick<MosaicBox, "reachable" | "problem" | "screens">): string {
  if (!b.reachable) return `Display machine: ${b.problem || "not reached yet"}`;
  return `Display machine · ${plural(b.screens.length, "screen")}`;
}

/** The program a display machine runs, in words. */
export function boxProduct(b: Pick<MosaicBox, "version" | "viaSite">): string {
  if (b.viaSite) return "Display driven through the site";
  return b.version ? `Vesper Mosaic ${b.version}` : "Vesper Mosaic";
}

/** Where a machine's address came from, in words: an admin's overrides the site's. */
export function addressNote(b: Pick<MosaicBox, "addressFrom">): string {
  switch (b.addressFrom) {
    case "admin":
      return "set here (it overrides where the site sees the machine)";
    case "site":
      return "where the site sees its IDN Node";
    case "join":
      return "where it asked to join from";
    case "launcher":
      return "where its Vesper Launcher reports from";
    default:
      return "not known yet";
  }
}

/** The address field's text: the one set here, else empty (the site's own is the placeholder). */
export function addressDraft(b: Pick<MosaicBox, "address" | "addressFrom">): string {
  return b.addressFrom === "admin" ? (b.address ?? "") : "";
}

/** Machines whose screens were never read: no answer at their address, or none known (a display
 * driven through the site has none to set). */
export function notReached(state: MosaicState | null): MosaicBox[] {
  return state ? state.boxes.filter((b) => !b.viaSite && !b.reachable && b.screens.length === 0) : [];
}

/**
 * What the machine's IDN Node last did with its sites: "Switched to Example Church (auto)" when
 * it came back by itself, a site that revoked it, and the other sites it remembers. `null`:
 * nothing to say.
 */
export function boxSiteText(b: Pick<MosaicBox, "siteNotice" | "otherSites">): string | null {
  const parts: string[] = [];
  const n = b.siteNotice;
  if (n) {
    const site = n.site || "another site";
    if (n.kind === "switched") parts.push(`Switched to ${site}${n.auto ? " (auto)" : ""}${n.auto && n.from ? `: ${n.from} was out of reach` : ""}.`);
    else if (n.kind === "revoked") parts.push(`${site} revoked this machine.`);
    else if (n.kind === "tooMany") parts.push(`It remembers too many sites${n.max ? ` (at most ${n.max})` : ""}: forget one on the machine.`);
    else if (n.text) parts.push(n.text);
  }
  const others = b.otherSites ?? [];
  if (others.length) parts.push(`Also remembers ${others.join(", ")}.`);
  return parts.length ? parts.join(" ") : null;
}
