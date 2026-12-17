import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppKeyHandoff, LauncherLink, PcApp, ServerInfo } from "$protocol";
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

/** The Launcher's local proxy to its site's server (the link up). */
const PROXY = "http://127.0.0.1:5559";
const UP: LauncherLink = { proxy: PROXY, enrolled: true, connected: true, transport: "quic", site: "Grace Fellowship", serverId: SERVER.id, pairAgain: false };

/** A fake desktop shell: the Launcher's answers to `launcher_app_key` and `…_reissue` (each
 *  with `{ app }`) and `launcher_link` (the link up by default); `calls` lists the key
 *  commands, `apps` the app each named. */
function shell(answers: { key?: (app: PcApp) => AppKeyHandoff | null; reissue?: (app: PcApp) => AppKeyHandoff | null; link?: () => LauncherLink | null }) {
  const calls: string[] = [];
  const apps: PcApp[] = [];
  const invoke = (async (cmd: string, args?: Record<string, unknown>) => {
    if (cmd === "launcher_link") return answers.link ? answers.link() : UP;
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

/** A fake site server: `GET /server` says paired for the keys in `good`; records each request
 *  (`origin`: where it went: the server's address or the Launcher's proxy). `others`: other
 *  servers by origin. */
function siteServer(good: Set<string>, others: Record<string, ServerInfo> = {}) {
  const asked: { method: string; path: string; auth: string | null; origin: string }[] = [];
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const u = new URL(url);
    const path = u.pathname;
    const auth = new Headers(init?.headers).get("Authorization");
    asked.push({ method: init?.method ?? "GET", path, auth, origin: u.origin });
    const other = others[u.origin];
    if (other && path === "/api/v1/server") return Promise.resolve(json(200, { ...other, auth: auth && good.has(auth.slice(7)) ? "paired" : "unpaired" }));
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
    // Through the Launcher's link (its proxy), as every request to the site's server.
    expect(removed).toEqual([[PROXY, old]]);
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

  it("the link down: the older row is removed at the server's address", async () => {
    const store = new Credentials({ prefix: "oriel." }, memStore());
    const old = keyFor(SITE, "oriel-only");
    store.setToken(SERVER.id, old, SITE);
    const removed: [string, string][] = [];
    const down: LauncherLink = { enrolled: true, connected: false, site: "Grace Fellowship", pairAgain: false };
    const l = new LauncherKeys("oriel", shell({ link: () => down }).invoke, async (base, key) => void removed.push([base, key]));
    await l.adopt(handoff(keyFor(SITE, "pc")), store);
    expect(removed).toEqual([[BASE, old]]);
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

  it("a key the server can't check yet (its Site Manager starting: `unchecked`) is kept and used, never re-issued", async () => {
    const k = keyFor(SITE, "pc");
    creds.setToken(SERVER.id, k, SITE);
    creds.setKeySource(SITE, "launcher");
    siteServer(new Set());
    // (siteServer answers `unpaired` for unknown keys: this server can't check any yet.)
    vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
      const auth = new Headers(init?.headers).get("Authorization");
      if (new URL(url).pathname === "/api/v1/server") return Promise.resolve(json(200, { ...SERVER, auth: auth ? "unchecked" : "unpaired" }));
      return Promise.resolve(json(503, { error: { code: "unavailable", message: "the site's Site Manager isn't running yet" } }));
    });
    const opened: (string | null)[] = [];
    const s = shell({ key: () => handoff(k), reissue: () => handoff(keyFor(SITE, "fresh")) });
    const link = new ServerLink({ open: (_b, _i, t) => void opened.push(t), close: () => {} }, creds, new LauncherKeys("oriel", s.invoke, async () => {}));
    await link.connect(BASE);
    expect(s.calls).not.toContain("launcher_app_key_reissue");
    expect(opened).toEqual([k]);
    expect(link.pairing).toBeNull();
    expect(creds.siteToken(SITE)).toBe(k);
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

describe("the Launcher's site server through its link", () => {
  let saved: unknown;
  beforeEach(() => {
    saved = (creds as unknown as { kv: unknown }).kv;
    (creds as unknown as { kv: unknown }).kv = memStore();
  });
  afterEach(() => {
    (creds as unknown as { kv: unknown }).kv = saved;
    vi.unstubAllGlobals();
  });

  it("goes through the Launcher's proxy, never to the server's address; the address is what is shown and remembered", async () => {
    const k = keyFor(SITE, "pc");
    const asked = siteServer(new Set([k]));
    const opened: [string, string | null][] = [];
    const link = new ServerLink({ open: (b, _i, t) => void opened.push([b, t]), close: () => {} }, creds, new LauncherKeys("oriel", shell({ key: () => handoff(k) }).invoke, async () => {}));
    await link.fromLauncher();
    await link.connect(BASE);
    expect(opened).toEqual([[PROXY, k]]);
    expect(link.baseUrl).toBe(PROXY);
    expect(link.address).toBe(BASE);
    expect(link.viaLink).toBe(true);
    expect(link.linkWait).toBeNull();
    expect(creds.lastServer()?.baseUrl).toBe(BASE);
    expect(asked.length).toBeGreaterThan(0);
    expect(asked.every((a) => a.origin === PROXY)).toBe(true);
    link.forgetServer();
  });

  it("waits with one clear state while the link isn't up, and connects by itself once it is", async () => {
    const k = keyFor(SITE, "pc");
    const asked = siteServer(new Set([k]));
    let up: LauncherLink = { enrolled: true, connected: false, site: "Grace Fellowship", pairAgain: false, error: "linking" };
    const opened: string[] = [];
    const link = new ServerLink({ open: (b) => void opened.push(b), close: () => {} }, creds, new LauncherKeys("oriel", shell({ key: () => handoff(k), link: () => up }).invoke, async () => {}));
    await link.fromLauncher();
    await link.connect(BASE);
    expect(link.linkWait?.text).toBe("Waiting for the Launcher's connection to Grace Fellowship…");
    expect(link.linkWait?.pairAgain).toBe(false);
    expect(link.linkWait?.error).toBe("linking");
    expect(link.connectError).toBeNull();
    expect(asked).toEqual([]);
    up = UP;
    await vi.waitFor(() => expect(opened).toEqual([PROXY]), { timeout: 5000 });
    expect(link.linkWait).toBeNull();
    link.forgetServer();
  });

  it("the Launcher's proxy moving to another port: connects again through the new one", async () => {
    const k = keyFor(SITE, "pc");
    const asked = siteServer(new Set([k]));
    let up: LauncherLink = UP;
    const opened: string[] = [];
    let closed = 0;
    const link = new ServerLink({ open: (b) => void opened.push(b), close: () => void closed++ }, creds, new LauncherKeys("oriel", shell({ key: () => handoff(k), link: () => up }).invoke, async () => {}));
    await link.fromLauncher();
    await link.connect(BASE);
    expect(opened).toEqual([PROXY]);
    const moved = "http://127.0.0.1:61234";
    up = { ...UP, proxy: moved };
    const before = asked.length;
    await vi.waitFor(() => expect(opened).toEqual([PROXY, moved]), { timeout: 5000 });
    expect(closed).toBe(1);
    expect(link.baseUrl).toBe(moved);
    expect(link.address).toBe(BASE);
    expect(asked.slice(before).every((a) => a.origin === moved)).toBe(true);
    link.forgetServer();
  });

  it("no Launcher answering: waits too (no request to the server's address)", async () => {
    const k = keyFor(SITE, "pc");
    const asked = siteServer(new Set([k]));
    const link = new ServerLink({ open: () => {}, close: () => {} }, creds, new LauncherKeys("oriel", shell({ key: () => handoff(k), link: () => null }).invoke, async () => {}));
    await link.fromLauncher();
    await link.connect(BASE);
    expect(link.linkWait?.text).toMatch(/^Waiting for the Launcher's connection to Grace Fellowship/);
    expect(link.linkWait?.error).toMatch(/doesn't answer/);
    link.cancelLinkWait();
    expect(link.linkWait).toBeNull();
    expect(asked).toEqual([]);
  });

  it("a PC paired before the link existed is asked to pair again", async () => {
    const k = keyFor(SITE, "pc");
    siteServer(new Set([k]));
    const link = new ServerLink(
      { open: () => {}, close: () => {} },
      creds,
      new LauncherKeys("oriel", shell({ key: () => handoff(k), link: () => ({ enrolled: false, connected: false, site: "Grace Fellowship", pairAgain: true }) }).invoke, async () => {}),
    );
    await link.fromLauncher();
    await link.connect(BASE);
    expect(link.linkWait?.pairAgain).toBe(true);
    expect(link.linkWait?.text).toMatch(/^Pair this PC again to connect\. It was paired with Grace Fellowship before the site's link existed/);
    link.cancelLinkWait();
  });

  it("the site server found at another address goes through the link too; other servers are reached at their address", async () => {
    const k = keyFor(SITE, "pc");
    const OTHER = "http://192.0.2.77:5555";
    const NAMED = "http://booth-a.local:5555";
    const other: ServerInfo = { ...SERVER, id: "elsewhere", name: "Other", siteId: "ffeeddccbbaa9988" };
    const asked = siteServer(new Set([k]), { [OTHER]: other });
    const opened: string[] = [];
    const link = new ServerLink({ open: (b) => void opened.push(b), close: () => {} }, creds, new LauncherKeys("oriel", shell({ key: () => handoff(k) }).invoke, async () => {}));
    await link.fromLauncher();
    // The network search's name for the site server: one look at it, then the link.
    await link.connect(NAMED);
    expect(opened).toEqual([PROXY]);
    expect(link.address).toBe(NAMED);
    expect(asked.filter((a) => a.origin === NAMED)).toHaveLength(1);
    // Another site's server: its address (it has no key here: pairing).
    await link.connect(OTHER);
    expect(link.pairing?.baseUrl).toBe(OTHER);
    expect(link.linkWait).toBeNull();
    link.forgetServer();
  });
});
