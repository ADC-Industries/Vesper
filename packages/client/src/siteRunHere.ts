import type { ErrorSite } from "$protocol";

/**
 * `409 siteRunHere` in plain words: the site's server runs on that machine, so there is no other
 * server's site to leave, and what to do instead (Vesper Site Manager ▸ Security's "Join that site", once this
 * site's other machines are gone). Oriel says it for `POST /api/v1/site/leave`; the Launcher's
 * window for its Leave on the PC whose own server runs the site. Exactly the sentence of
 * `protocol::site_run_here_message` (the server's message, `vesper-launcher leave`): their
 * tests hold the same words. Without the site named, `fallback` (the answer's own words).
 */
export function siteRunHereText(site: ErrorSite | null | undefined, fallback: string): string {
  if (!site) return fallback;
  return (
    `${site.serverName} runs the site “${site.siteName}” itself, so there is no other server's site to leave. ` +
    `To make it part of another server's site, use “Join that site” under This server in Vesper Site Manager ▸ Security (this site's other machines leave or are removed first).`
  );
}
