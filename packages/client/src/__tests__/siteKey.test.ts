import { describe, expect, it } from "vitest";
import { Credentials, type KVStore } from "../storage";
import { keyForSite, siteOf } from "../siteKey";

/** A synthetic site key (signature not checked here) naming site `site`. */
function key(site: string, sub = "oriel-test"): string {
  const b64 = (s: string) => btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  const claims = JSON.stringify({ v: 1, site, sub, aud: { engine: "app:vesper", machine: "*" }, scope: "control", iat: 1, exp: 2, jti: "0123456789abcdef" });
  return `idn1.${b64(claims)}.${b64("x".repeat(64))}`;
}

const A = "00112233aabbccdd";
const B = "ffeeddccbbaa9988";

function memStore(): KVStore {
  const data = new Map<string, string>();
  return { getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

describe("site keys", () => {
  it("reads a key's site without checking it", () => {
    expect(siteOf(key(A))).toBe(A);
    expect(siteOf(key(B))).toBe(B);
    expect(siteOf("idn1.claims.signature")).toBeNull();
    expect(siteOf("not a key")).toBeNull();
    expect(siteOf("")).toBeNull();
  });

  it("chooses the key of the server's site among two sites' keys", () => {
    const [ka, kb] = [key(A), key(B)];
    expect(keyForSite(A, [kb, ka])).toBe(ka);
    expect(keyForSite(B, [kb, ka])).toBe(kb);
    // The server doesn't say its site (older, or no site running): the first held, as before.
    expect(keyForSite(undefined, [kb, ka])).toBe(kb);
    // None matches: the first held (the server refuses it, and Oriel pairs again).
    expect(keyForSite("0000000000000000", [null, kb])).toBe(kb);
    expect(keyForSite(A, [null, undefined])).toBeNull();
  });

  it("keeps a key by its site, so another server of the site finds it", () => {
    const c = new Credentials({ prefix: "oriel." }, memStore());
    const [ka, kb] = [key(A), key(B)];
    c.setToken("server-1", ka, A);
    c.setToken("server-2", kb, B);
    expect(c.siteToken(A)).toBe(ka);
    expect(c.siteToken(B)).toBe(kb);
    // A new server of site A: no key saved for it, the site's key is found.
    expect(keyForSite(A, [c.token("server-3"), c.siteToken(A)])).toBe(ka);
    // Forgetting the server's key forgets it for its site too.
    c.setToken("server-1", null);
    expect(c.siteToken(A)).toBeNull();
    expect(c.siteToken(B)).toBe(kb);
  });

  it("keeps a key by its site only when the server that gave it is of that site (R12 B5-3)", () => {
    const c = new Credentials({ prefix: "oriel." }, memStore());
    const [ka, kb] = [key(A), key(B)];
    c.setToken("server-1", ka, A);
    // A server of site B (or one not saying its site) hands over a key naming site A.
    const forged = key(A, "rogue");
    c.setToken("rogue-1", forged, B);
    c.setToken("rogue-2", forged, null);
    expect(c.token("rogue-1")).toBe(forged);
    expect(c.siteToken(A)).toBe(ka);
    c.setToken("server-2", kb, B);
    expect(c.siteToken(B)).toBe(kb);
  });

  it("a server that moved to another site keeps the old site's key for that site", () => {
    const c = new Credentials({ prefix: "oriel." }, memStore());
    const [ka, kb] = [key(A), key(B)];
    c.setToken("server-1", ka, A);
    c.setToken("server-1", kb, B);
    expect(c.siteToken(A)).toBe(ka);
    expect(c.siteToken(B)).toBe(kb);
    // Replaced by a newer key of the same site: the old one is gone from the site.
    const ka2 = key(A, "oriel-test-2");
    c.setToken("server-2", ka, A);
    c.setToken("server-2", ka2, A);
    expect(c.siteToken(A)).toBe(ka2);
  });

  it("forgetKey forgets a refused key from the server and its site, and nothing else (R12 B5-2)", () => {
    const c = new Credentials({ prefix: "oriel." }, memStore());
    const [ka, kb] = [key(A), key(B)];
    c.setToken("server-1", ka, A);
    c.setToken("server-2", kb, B);
    // server-2 is now of site A and refused site A's key (saved at server-1).
    c.forgetKey("server-2", ka);
    expect(c.siteToken(A)).toBeNull();
    expect(c.token("server-2")).toBe(kb);
    expect(c.siteToken(B)).toBe(kb);
    c.forgetKey("server-2", kb);
    expect(c.token("server-2")).toBeNull();
    expect(c.siteToken(B)).toBeNull();
  });
});
