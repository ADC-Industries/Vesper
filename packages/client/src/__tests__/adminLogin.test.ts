// Signing in with a site's admin password without pairing (Vesper Site Manager's desktop app):
// the password never leaves, nothing is kept, and the end asks for the password again.

import { afterEach, describe, expect, it, vi } from "vitest";
import type { AdminLoginOffer, ServerInfo } from "$protocol";
import { LauncherKeys } from "../launcher";
import { LOGIN_ENDED_TEXT, ServerLink } from "../link.svelte";
import { Credentials } from "../storage";

const BASE = "http://192.0.2.10:5555";
const SERVER: ServerInfo = { id: "srv-1", name: "Booth A", version: "0.5.0", protocolVersion: 1, capabilities: [], auth: "unpaired", siteId: "00112233aabbccdd" };
const OFFER: AdminLoginOffer = { loginId: "l1", salt: "c2FsdA", memoryKib: 19456, passes: 2, lanes: 1, message: "aa" };
const TOKEN = "vlogin1-0011";

/** A server whose admin password is "correct horse" (`fake`: one that doesn't know it). */
function server(fake = false) {
  const asked: { method: string; path: string; body: string; auth: string | null }[] = [];
  vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
    const path = new URL(url).pathname.replace("/api/v1", "");
    const auth = new Headers(init?.headers).get("Authorization");
    const body = String(init?.body ?? "");
    asked.push({ method: init?.method ?? "GET", path, body, auth });
    const json = (status: number, v: unknown) => Promise.resolve(new Response(JSON.stringify(v), { status }));
    if (path === "/server") return json(200, { ...SERVER, auth: auth === `Bearer ${TOKEN}` ? "paired" : "unpaired" });
    if (path === "/site/admin-login") return json(200, OFFER);
    if (path === "/site/admin-login/l1")
      return JSON.parse(body).proof === "right" ? json(200, { proof: fake ? "other" : "server" }) : json(401, { error: { code: "unauthorized", message: "wrong admin password (4 more tries before a lockout)" } });
    return json(200, {});
  });
  return asked;
}

const adminLogin = async (password: string) => ({ message: "bb", proof: password === "correct horse" ? "right" : "wrong", serverProof: "server", token: TOKEN });

function made(opts: { adminLogin?: typeof adminLogin } = { adminLogin }) {
  const creds = new Credentials({ prefix: "sm." }, null);
  const open = vi.fn();
  const close = vi.fn();
  const link = new ServerLink({ open, close }, creds, new LauncherKeys("site-manager", async () => null, async () => {}), opts);
  return { creds, open, close, link };
}

describe("signing in with the admin password", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("opens a session, sends no password and keeps no key", async () => {
    const asked = server();
    const { creds, open, link } = made();
    await link.connect(BASE);
    expect(link.canSignIn).toBe(true);
    await link.signIn("correct horse");
    expect(link.connectError).toBeNull();
    expect(open).toHaveBeenCalledWith(BASE, expect.objectContaining({ auth: "paired" }), TOKEN);
    expect(link.signedIn).toBe(true);
    expect(creds.token(SERVER.id)).toBeNull();
    expect(creds.siteToken(SERVER.siteId!)).toBeNull();
    expect(JSON.stringify(asked)).not.toContain("correct horse");
  });

  it("says a wrong password is wrong, and refuses a server that can't prove it knows it", async () => {
    server();
    const a = made();
    await a.link.connect(BASE);
    await a.link.signIn("not it");
    expect(a.link.connectError).toContain("Wrong admin password");
    expect(a.link.pairing).not.toBeNull();
    expect(a.open).not.toHaveBeenCalled();
    server(true);
    const b = made();
    await b.link.connect(BASE);
    await b.link.signIn("correct horse");
    expect(b.link.connectError).toContain("isn't the server it says it is");
    expect(b.open).not.toHaveBeenCalled();
  });

  it("asks for the password again once it ended, without saying the computer was removed", async () => {
    server();
    const { close, link } = made();
    await link.connect(BASE);
    await link.signIn("correct horse");
    await link.keyRevoked();
    expect(close).toHaveBeenCalled();
    expect(link.revoked).toBe(false);
    expect(link.signedIn).toBe(false);
    expect(link.pairing).toMatchObject({ signIn: true, baseUrl: BASE });
    expect(link.connectError).toBe(LOGIN_ENDED_TEXT);
  });

  it("isn't offered by an app that doesn't do it", async () => {
    server();
    const { link } = made({});
    await link.connect(BASE);
    expect(link.canSignIn).toBe(false);
  });
});
