// The trusted-local preference: a page on the server machine itself (the web admin panel)
// connects without a key when the server says it is local, even with a key saved for it; Oriel
// (no preference) keeps using its key there.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerInfo } from "$protocol";
import { LauncherKeys } from "../launcher";
import { ServerLink } from "../link.svelte";
import { Credentials, type KVStore } from "../storage";

/** The app's store; each test gives it a fresh memory store. */
const creds = new Credentials({ prefix: "oriel." }, null);

const SITE = "00112233aabbccdd";
const BASE = "http://127.0.0.1:5555";
const SERVER: ServerInfo = { id: "srv-1", name: "Booth A", version: "0.5.0", protocolVersion: 1, capabilities: [], auth: "unpaired", siteId: SITE };

function keyFor(sub: string): string {
  const b64 = (v: string) => btoa(v).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  return `idn1.${b64(JSON.stringify({ v: 1, site: SITE, sub }))}.${b64("x".repeat(64))}`;
}
const KEY = keyFor("pc-booth");

function memStore(): KVStore {
  const kv = new Map<string, string>();
  return { getItem: (k) => kv.get(k) ?? null, setItem: (k, v) => void kv.set(k, v), removeItem: (k) => void kv.delete(k) };
}

/** A server that answers `local` without a key when `local`, `paired` with KEY. */
function server(local: boolean) {
  const asked: (string | null)[] = [];
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const auth = new Headers(init?.headers).get("Authorization");
    if (new URL(url).pathname === "/api/v1/server") {
      asked.push(auth);
      const a = auth === `Bearer ${KEY}` ? "paired" : !auth && local ? "local" : "unpaired";
      return Promise.resolve(new Response(JSON.stringify({ ...SERVER, auth: a }), { status: 200 }));
    }
    return Promise.resolve(new Response(JSON.stringify({ name: "Example Church" }), { status: 200 }));
  });
  return asked;
}

const noLauncher = () => new LauncherKeys("oriel", async () => null, async () => {});

describe("the trusted-local preference", () => {
  let saved: unknown;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
    creds.setToken(SERVER.id, KEY, SITE);
  });
  afterEach(() => {
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  it("on the server machine, connects without the key saved there", async () => {
    const asked = server(true);
    const opened: { token: string | null; auth: string }[] = [];
    const link = new ServerLink({ open: (_b, i, t) => void opened.push({ token: t, auth: i.auth }), close: () => {} }, creds, noLauncher(), { preferLocal: true });
    await link.connect(BASE);
    expect(opened).toEqual([{ token: null, auth: "local" }]);
    // (Asked once, without a key: the saved key is never sent.)
    expect(asked).toEqual([null]);
    // The key stays saved for elsewhere.
    expect(creds.token(SERVER.id)).toBe(KEY);
  });

  it("elsewhere, uses the saved key as before", async () => {
    server(false);
    const opened: (string | null)[] = [];
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => {} }, creds, noLauncher(), { preferLocal: true });
    await link.connect("http://192.0.2.10:5555");
    expect(opened).toEqual([KEY]);
  });

  it("without the preference (Oriel), the key is used on the server machine too", async () => {
    server(true);
    const opened: { token: string | null; auth: string }[] = [];
    const link = new ServerLink({ open: (_b, i, t) => void opened.push({ token: t, auth: i.auth }), close: () => {} }, creds, noLauncher());
    await link.connect(BASE);
    expect(opened).toEqual([{ token: KEY, auth: "paired" }]);
  });
});
