// Site ▸ Pairing codes ▸ Off-site join: an IDN join token (`IDNJ1-…`) with which a machine
// outside the site's network asks to join; it joins once someone approves it in Pairings
// (README "Off-site join"). The logic (plain TypeScript, unit
// tested): the lives offered, each token's state in words, and why one can't be made here.

import type { OffSiteJoin, RemoteAccess } from "$protocol";
import type { Status } from "@vesper/ui";
import { formatWhen } from "./logic";

/** The lives offered (the server takes 1 to 168 hours). */
export const OFFSITE_HOURS: { value: string; label: string }[] = [
  { value: "1", label: "1 hour" },
  { value: "24", label: "1 day" },
  { value: "72", label: "3 days" },
  { value: "168", label: "7 days" },
];

/** Why no token can be made here now (null: one can). */
export function offSiteBlocked(ra: RemoteAccess | null): string | null {
  if (!ra) return "Remote access can't be read here: off-site joins need it.";
  if (!ra.status.running) return "The site's link isn't running on this server: an off-site join goes over it.";
  if (!ra.status.publicUrls.length)
    return "Set up remote access first (Remote access: a public address). Without one, a machine outside the site's network can't reach the site with the token.";
  return null;
}

/** A token's line: its state, its name and its end (or when it was used). */
export function offSiteLine(j: OffSiteJoin, now = Date.now()): { text: string; status: Status } {
  const who = j.name ? `“${j.name}”` : "Any name";
  switch (j.state) {
    case "waiting":
      return { text: `${who} · unused · ends ${formatWhen(j.expiresAt, now)}`, status: "info" };
    case "asking":
      return { text: `${who} · a machine asks to join with it: approve or deny it in Pairings`, status: "warn" };
    case "used":
      return { text: `${who} · used: a machine joined with it`, status: "ok" };
    case "refused":
      return { text: `${who} · the machine that asked with it was refused`, status: "off" };
    default:
      return { text: `${who} · ran out ${formatWhen(j.expiresAt, now)}, unused`, status: "off" };
  }
}
