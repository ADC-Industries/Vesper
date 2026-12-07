import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppKeyHandoff, PcApp, ServerInfo } from "$protocol";
import { LauncherKeys, type Invoke } from "../launcher";
import { ServerLink } from "../link.svelte";
import { Credentials, type KVStore } from "../storage";
import { groupServers } from "../connectList";

/** The app's store; each test gives it a fresh memory store. */
const creds = new Credentials({ prefix: "oriel." }, null);

const SITE = "00112233aabbccdd";
const BASE = "http://192.0.2.10:5555";
const SERVER: ServerInfo = { id: "srv-site", name: "Booth A", version: "0.5.0", protocolVersion: 1, capabilities: [], auth: "unpaired", siteId: SITE };

/** A synthetic site key (signature not checked by Oriel) naming site `site`. */
function keyFor(site: string, sub: string): string {
  const b64 = (v: string) => btoa(v).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  return `idn1.${b64(JSON.stringify({ v: 1, site, sub }))}.${b64("x".repeat(64))}`;
}
const handoff = (token: string, app: PcApp = "oriel"): AppKeyHandoff => ({ app, siteId: SITE, siteName: "Grace Fellowship", serverId: SERVER.id, baseUrl: BASE, pcId: "pc-machine-1", key: { token, keyId: `id-${token.slice(-6)}` } });

function memStore(): KVStore {
  const kv = new Map<string, string>();
  return { getItem: (k) => kv.get(k) ?? null, setItem: (k, v) => void kv.set(k, v), removeItem: (k) => void kv.delete(k) };
}

/** A fake desktop shell: the Launcher's answers to `launcher_app_key` and `…_reissue` (each
 *  with `{ app }`; `calls` lists the commands, `apps` the app each named). */
function shell(answers: { key?: (app: PcApp) => AppKeyHandoff | null; reissue?: (app: PcApp) => AppKeyHandoff | null }) {
  const calls: string[] = [];
  const apps: PcApp[] = [];
  const invoke = (async (cmd: string, args?: Record<string, unknown>) => {
    calls.push(cmd);
    const app = args?.app as PcApp;
    apps.push(app);
    if (cmd === "launcher_app_key") return answers.key ? answers.key(app) : null;
    if (cmd === "launcher_app_key_reissue") return answers.reissue ? answers.reissue(app) : null;
    throw new Error(`unknown command ${cmd}`);
  }) as Invoke;
  return { calls, apps, invoke: async () => invoke };
}

const json = (status: number, v: unknown) => new Response(JSON.stringify(v), { status });

/** A fake site server: `GET /server` says paired for the keys in `good`; records each request. */
function siteServer(good: Set<string>) {
  const asked: { method: string; path: string; auth: string | null }[] = [];
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const path = new URL(url).pathname;
    const auth = new Headers(init?.headers).get("Authorization");
    asked.push({ method: init?.method ?? "GET", path, auth });
    if (path === "/api/v1/server") return Promise.resolve(json(200, { ...SERVER, auth: auth && good.has(auth.slice(7)) ? "paired" : "unpaired" }));
    if (path === "/api/v1/site") return Promise.resolve(json(200, { name: "Grace Fellowship Church" }));
    return Promise.resolve(json(404, { error: { code: "notFound", message: "no" } }));
  });
  return asked;
}

describe("the PC's app key from its Launcher", () => {
  let saved: unknown;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
  });
  afterEach(() => {
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  it("asks the desktop shell; nothing in a browser, and a Launcher that doesn't answer is no key", async () => {
    const k = keyFor(SITE, "pc");
    const s = shell({ key: () => handoff(k) });
    expect((await new LauncherKeys("oriel", s.invoke).handoff())?.key.token).toBe(k);
    expect(await new LauncherKeys("oriel", async () => null).handoff()).toBeNull();
    const broken = (async () => {
      throw new Error("the Vesper Launcher doesn't answer");
    }) as Invoke;
    expect(await new LauncherKeys("oriel", async () => broken).handoff()).toBeNull();
    expect(await new LauncherKeys("oriel", shell({}).invoke).handoff()).toBeNull();
  });

  it("asks for its own app's key, and takes no other app's", async () => {
    const k = keyFor(SITE, "pc");
    const s = shell({ key: (app) => handoff(`${k}-${app}`, app), reissue: (app) => handoff(`${k}-${app}-2`, app) });
    const t = new LauncherKeys("transept", s.invoke);
    expect((await t.handoff())?.key.token).toBe(`${k}-transept`);
    expect((await t.reissue())?.key.token).toBe(`${k}-transept-2`);
    expect(t.last?.app).toBe("transept");
    expect(s.calls).toEqual(["launcher_app_key", "launcher_app_key_reissue"]);
    expect(s.apps).toEqual(["transept", "transept"]);
    // A Launcher answering with another app's key: no key.
    const wrong = shell({ key: () => handoff(k, "oriel") });
    expect(await new LauncherKeys("transept", wrong.invoke).handoff()).toBeNull();
  });

  it("keeps the handoff as the site's key, marked the Launcher's; an older key Oriel paired with drops its row", async () => {
    const store = new Credentials({ prefix: "oriel." }, memStore());
    const old = keyFor(SITE, "oriel-only");
    store.setToken(SERVER.id, old, SITE);
    expect(store.keySource(SITE)).toBe("paired");
    const removed: [string, string][] = [];
    const k = keyFor(SITE, "pc");
    const l = new LauncherKeys("oriel", shell({}).invoke, async (base, key) => void removed.push([base, key]));
    await l.adopt(handoff(k), store);
    expect(removed).toEqual([[BASE, old]]);
    expect(store.siteToken(SITE)).toBe(k);
    expect(store.token(SERVER.id)).toBe(k);
    expect(store.keySource(SITE)).toBe("launcher");
    // A newer handoff replacing the Launcher's own key: no row to drop (it is the same row).
    const k2 = keyFor(SITE, "pc-2");
    await l.adopt(handoff(k2), store);
    expect(removed).toHaveLength(1);
    expect(store.siteToken(SITE)).toBe(k2);
    // Oriel pairing by itself afterwards: the key is "paired" again.
    store.setToken(SERVER.id, keyFor(SITE, "paired-again"), SITE);
    expect(store.keySource(SITE)).toBe("paired");
  });

  it("a failed removal of the old row is ignored: the old key is forgotten anyway", async () => {
    const store = new Credentials({ prefix: "oriel." }, memStore());
    const old = keyFor(SITE, "oriel-only");
    store.setToken(SERVER.id, old, SITE);
    const l = new LauncherKeys("oriel", shell({}).invoke, async () => {
      throw new Error("409 the row has a Launcher key");
    });
    await l.adopt(handoff(keyFor(SITE, "pc")), store);
    expect(store.siteToken(SITE)).not.toBe(old);
  });

  it("with no key for the site, connecting takes the Launcher's", async () => {
    const k = keyFor(SITE, "pc");
    siteServer(new Set([k]));
    const opened: (string | null)[] = [];
    const s = shell({ key: () => handoff(k) });
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.connect(BASE);
    expect(opened).toEqual([k]);
    expect(link.pairing).toBeNull();
    expect(creds.keySource(SITE)).toBe("launcher");
    // The Launcher's site name is a guess: the site's own once connected.
    await vi.waitFor(() => expect(link.launcherSite?.siteName).toBe("Grace Fellowship Church"));
    expect(s.calls).toEqual(["launcher_app_key"]);
  });

  it("a Launcher's key the site refuses is re-issued once, then used", async () => {
    const stale = keyFor(SITE, "stale");
    const fresh = keyFor(SITE, "fresh");
    creds.setToken(SERVER.id, stale, SITE);
    creds.setKeySource(SITE, "launcher");
    const asked = siteServer(new Set([fresh]));
    const opened: (string | null)[] = [];
    const s = shell({ key: () => handoff(stale), reissue: () => handoff(fresh) });
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.connect(BASE);
    expect(s.calls).toEqual(["launcher_app_key", "launcher_app_key_reissue"]);
    expect(opened).toEqual([fresh]);
    expect(asked.filter((a) => a.path === "/api/v1/server").map((a) => a.auth)).toEqual([null, `Bearer ${stale}`, `Bearer ${fresh}`]);
    expect(creds.siteToken(SITE)).toBe(fresh);
  });

  it("refused again after the re-issue: no second re-issue, the connect screen asks to pair", async () => {
    const stale = keyFor(SITE, "stale");
    creds.setToken(SERVER.id, stale, SITE);
    creds.setKeySource(SITE, "launcher");
    siteServer(new Set());
    const s = shell({ key: () => handoff(stale), reissue: () => handoff(keyFor(SITE, "also-refused")) });
    const link = new ServerLink({ open: () => {}, close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.connect(BASE);
    expect(s.calls).toEqual(["launcher_app_key", "launcher_app_key_reissue"]);
    expect(link.pairing?.server.id).toBe(SERVER.id);
    expect(creds.siteToken(SITE)).toBeNull();
  });

  it("a key Oriel paired with that is refused isn't re-issued: the Launcher's own key is taken", async () => {
    const paired = keyFor(SITE, "paired");
    const pc = keyFor(SITE, "pc");
    creds.setToken(SERVER.id, paired, SITE);
    siteServer(new Set([pc]));
    const removed: string[] = [];
    const s = shell({ key: () => handoff(pc) });
    const opened: (string | null)[] = [];
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async (_b, key) => void removed.push(key)));
    await link.connect(BASE);
    expect(s.calls).toEqual(["launcher_app_key"]);
    expect(opened).toEqual([pc]);
  });

  it("the Launcher's key revoked while connected (4003): re-issued once and connected again", async () => {
    const stale = keyFor(SITE, "stale");
    const fresh = keyFor(SITE, "fresh");
    const good = new Set([stale]);
    siteServer(good);
    const opened: (string | null)[] = [];
    let closed = 0;
    const s = shell({ key: () => handoff(stale), reissue: () => handoff(fresh) });
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => void closed++ }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.fromLauncher();
    await link.connect(BASE);
    expect(opened).toEqual([stale]);
    good.clear();
    good.add(fresh);
    await link.keyRevoked();
    expect(closed).toBe(1);
    expect(opened).toEqual([stale, fresh]);
    expect(link.revoked).toBe(false);
    expect(link.pairing).toBeNull();
  });

  it("a key Oriel paired with revoked while connected: forgotten, pair again", async () => {
    const paired = keyFor(SITE, "paired");
    creds.setToken(SERVER.id, paired, SITE);
    siteServer(new Set([paired]));
    const s = shell({});
    const link = new ServerLink({ open: () => {}, close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.connect(BASE);
    await link.keyRevoked();
    expect(s.calls).toEqual([]);
    expect(link.revoked).toBe(true);
    expect(link.pairing?.server.auth).toBe("unpaired");
    expect(creds.token(SERVER.id)).toBeNull();
  });

  it("the connect screen lists the Launcher's site as Linked, also before the network search finds it", () => {
    const none = { token: () => null, siteToken: () => null };
    const h = handoff(keyFor(SITE, "pc"));
    const g = groupServers(null, [], null, none, h);
    expect(g.linked.map((s) => [s.id, s.name, s.fromLauncher])).toEqual([[SERVER.id, "Grace Fellowship", true]]);
    // Found on the network (another server of the site too): Linked, not listed twice.
    const found = [
      { id: SERVER.id, name: "Booth A", baseUrl: BASE, version: "0.5.0" },
      { id: "chapel", name: "Chapel Box", baseUrl: "http://192.0.2.20:5555", version: "0.5.0", siteId: SITE },
      { id: "elsewhere", name: "Other Church", baseUrl: "http://192.0.2.30:5555", version: "0.5.0", siteId: "ffeeddccbbaa9988" },
    ];
    const g2 = groupServers(null, found, null, none, h);
    expect(g2.linked.map((s) => s.id)).toEqual([SERVER.id, "chapel"]);
    expect(g2.unlinked.map((s) => s.id)).toEqual(["elsewhere"]);
    expect(groupServers(null, found, null, none, null).linked).toEqual([]);
  });
});
