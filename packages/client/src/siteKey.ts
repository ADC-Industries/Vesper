// A site API key's site, and the key to use for a server of a given site.
//
// A key is `idn1.<base64url(claims)>.<base64url(signature)>`, its claims a JSON object whose
// `site` is the site's id (16 hex digits of its CA fingerprint). Read here WITHOUT checking
// anything (IDN's `trust::token::site_of`): only to choose among the keys this client holds,
// one per site; the server checks the key it is sent.

/** The site a key names (`null`: not a site key, or unreadable). */
export function siteOf(token: string): string | null {
  const [head, body, sig, ...rest] = token.split(".");
  if (head !== "idn1" || !body || !sig || rest.length || body.length > 4096) return null;
  try {
    const b64 = body.replace(/-/g, "+").replace(/_/g, "/");
    const padded = b64 + "=".repeat((4 - (b64.length % 4)) % 4);
    const bin = atob(padded);
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    const claims = JSON.parse(new TextDecoder().decode(bytes)) as { site?: unknown };
    return typeof claims.site === "string" && claims.site.trim() ? claims.site.trim() : null;
  } catch {
    return null;
  }
}

/**
 * The key to connect to a server with: of the keys this client holds for it (`candidates`, in
 * order of preference: the one saved for this server, the one saved for its site, …), the
 * first whose site is the server's site (`siteId`, from `GET /api/v1/server`). A server that
 * doesn't say its site (an older one, or no site running), or none matching: the first key held,
 * as before (the server says whether it takes it).
 */
export function keyForSite(siteId: string | null | undefined, candidates: (string | null | undefined)[]): string | null {
  const held = candidates.filter((c): c is string => !!c);
  if (siteId) {
    const match = held.find((k) => siteOf(k) === siteId);
    if (match) return match;
  }
  return held[0] ?? null;
}
