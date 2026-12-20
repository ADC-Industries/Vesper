import { describe, expect, it } from "vitest";
import type { RemoteAccessSettings, RemoteAccessStatus } from "$protocol";
import {
  afterRestartRead,
  RESTART_MAX_MS,
  RESTART_SETTLE_MS,
  bodyOf,
  cgnatWarning,
  changed,
  ddnsLine,
  dnsName,
  draftOf,
  forwardedAddress,
  hostOf,
  hostPort,
  lines,
  linkAddress,
  machineLine,
  minutesAgo,
  moveItem,
  outsideCount,
  offSite,
  portLine,
  problems,
  reachLine,
  restarts,
  siteMediaLine,
  shownAddresses,
  suggestedAddresses,
  tokenState,
  tunnelLine,
} from "./remoteAccess";

const off = (): RemoteAccessSettings => ({
  publicUrls: [],
  portmap: false,
  quicPublic: [],
  stun: [],
  ddns: { provider: "off", hosts: [], ipv6: false, checkSeconds: 0, tokenSet: false },
  tunnel: { mode: "off", tokenSet: false },
  siteMedia: { on: false },
  revision: "r1",
});

const STUN_DEFAULT = ["stun.example.net:3478"];

const status = (over: Partial<RemoteAccessStatus> = {}): RemoteAccessStatus => ({
  running: true,
  publicUrls: [],
  services: { machineLink: "no", voice: "no", siteMedia: "no" },
  siteMedia: { on: false, running: false },
  cgnatSuspected: false,
  cloudflaredInstalled: true,
  machines: [],
  ...over,
});

describe("the draft and its body", () => {
  it("round-trips the server's settings without a change", () => {
    const s = off();
    const d = draftOf(s);
    expect(d.ddnsMinutes).toBe(5);
    expect(changed(d, s)).toBe(false);
    const b = bodyOf(d);
    expect(b.ddns).not.toHaveProperty("token");
    expect(b.tunnel).not.toHaveProperty("token");
    expect(b.quicPublic).toEqual([]);
  });

  it("sends a token only when typed (left out keeps the one set)", () => {
    const s = { ...off(), ddns: { ...off().ddns, provider: "duckdns" as const, hosts: ["chapel-test.duckdns.org"], tokenSet: true } };
    const d = draftOf(s);
    expect(bodyOf(d).ddns.token).toBeUndefined();
    expect(changed(d, s)).toBe(false);
    d.ddnsToken.input = "  abc  ";
    expect(bodyOf(d).ddns.token).toBe("abc");
    expect(changed(d, s)).toBe(true);
    expect(tokenState(d.ddnsToken, true)).toBe("new token typed");
    expect(tokenState({ input: "" }, true)).toBe("set");
    expect(tokenState({ input: "" }, false)).toBe("not set");
  });

  it("sends site media back with its other fields as they were", () => {
    const s = { ...off(), siteMedia: { on: false, limitMbps: 20, sound: "opus" } };
    const d = draftOf(s);
    d.siteMedia.on = true;
    expect(bodyOf(d).siteMedia).toEqual({ on: true, limitMbps: 20, sound: "opus" });
    expect(changed(d, s)).toBe(true);
  });

  it("hole punching: IDN's default servers when none is typed, shown as the default", () => {
    const d = draftOf(off(), STUN_DEFAULT);
    expect(d.stun).toBe(false);
    d.stun = true;
    expect(bodyOf(d, STUN_DEFAULT).stun).toEqual(STUN_DEFAULT);
    const on = { ...off(), stun: [...STUN_DEFAULT] };
    const back = draftOf(on, STUN_DEFAULT);
    expect(back.stun).toBe(true);
    expect(back.stunServers).toBe("");
    expect(changed(back, on, STUN_DEFAULT)).toBe(false);
    const own = draftOf({ ...off(), stun: ["stun.example.org:3478"] }, STUN_DEFAULT);
    expect(own.stunServers).toBe("stun.example.org:3478");
  });

  it("knows which changes restart the link (the public addresses, the router's address)", () => {
    const s = off();
    const d = draftOf(s);
    d.portmap = true;
    d.ddnsProvider = "duckdns";
    expect(restarts(d, s)).toBe(false);
    d.publicUrls.push("idn://chapel.example.org:29206");
    expect(restarts(d, s)).toBe(true);
    const g = draftOf(s);
    g.portmap = true;
    g.portmapGateway = "192.0.2.1";
    expect(restarts(g, s)).toBe(true);
  });

  it("drops the router fields that are off and keeps dyndns2's user and server only for dyndns2", () => {
    const d = draftOf(off());
    d.portmapGateway = "192.0.2.1";
    d.quicPublic = ["203.0.113.5:29206"];
    d.ddnsUser = "someone";
    expect(bodyOf(d)).not.toHaveProperty("portmapGateway");
    expect(bodyOf(d).quicPublic).toEqual([]);
    expect(bodyOf(d).ddns).not.toHaveProperty("user");
    d.portmap = true;
    d.forwarded = true;
    d.ddnsProvider = "dyndns2";
    expect(bodyOf(d).portmapGateway).toBe("192.0.2.1");
    expect(bodyOf(d).quicPublic).toEqual(["203.0.113.5:29206"]);
    expect(bodyOf(d).ddns.user).toBe("someone");
  });

  it("reads lists one per line or comma, names in lower case, minutes as seconds", () => {
    expect(lines(" a.example.org ,\n\n b.example.org \n")).toEqual(["a.example.org", "b.example.org"]);
    const d = draftOf(off());
    d.ddnsHosts = "Chapel.Example.org";
    d.ddnsMinutes = 10;
    d.stun = true;
    d.stunServers = "stun.example.net:3478";
    expect(bodyOf(d).ddns.hosts).toEqual(["chapel.example.org"]);
    expect(bodyOf(d).ddns.checkSeconds).toBe(600);
    expect(bodyOf(d).stun).toEqual(["stun.example.net:3478"]);
    d.stun = false;
    expect(bodyOf(d).stun).toEqual([]);
  });
});

describe("checks", () => {
  it("knows link addresses, host:port and DNS names", () => {
    expect(linkAddress("idn://chapel.example.org:29206")).toBe(true);
    expect(linkAddress("wss://chapel.example.org/idn/link")).toBe(true);
    expect(linkAddress("https://chapel.example.org")).toBe(false);
    expect(linkAddress("idn://")).toBe(false);
    expect(hostPort("203.0.113.5:29206")).toBe(true);
    expect(hostPort("router.example.org:1")).toBe(true);
    expect(hostPort("[2001:db8::1]:29206")).toBe(true);
    expect(hostPort("localhost:3478")).toBe(false);
    expect(hostPort("203.0.113.5:0")).toBe(false);
    expect(hostPort("203.0.113.5")).toBe(false);
    expect(dnsName("a.example.org")).toBe(true);
    expect(dnsName("-a.example.org")).toBe(false);
    expect(dnsName("single")).toBe(false);
  });

  it("a fresh draft has no problems", () => {
    expect(problems(draftOf(off()), off())).toEqual({});
  });

  it("caps the addresses at 16, 15 with the tunnel", () => {
    const d = draftOf(off());
    d.publicUrls = Array.from({ length: 16 }, (_, i) => `idn://n${i}.example.org:29206`);
    expect(problems(d, off()).publicUrls).toBeUndefined();
    d.tunnelMode = "quick";
    expect(problems(d, off()).publicUrls).toContain("15");
    d.publicUrls = ["idn://a.example.org:29206", "idn://a.example.org:29206"];
    expect(problems(d, off()).publicUrls).toContain("twice");
    d.publicUrls = ["http://a.example.org"];
    expect(problems(d, off()).publicUrls).toContain("isn't a link address");
  });

  it("asks for what DDNS needs", () => {
    const d = draftOf(off());
    d.ddnsProvider = "dyndns2";
    const p = problems(d, off());
    expect(Object.keys(p).sort()).toEqual(["ddnsHosts", "ddnsServer", "ddnsToken", "ddnsUser"]);
    d.ddnsHosts = "chapel.example.org";
    d.ddnsServer = "http://members.example.net";
    d.ddnsUser = "someone";
    d.ddnsToken.input = "secret";
    expect(Object.keys(problems(d, off()))).toEqual(["ddnsServer"]);
    d.ddnsServer = "members.example.net";
    expect(problems(d, off())).toEqual({});
    d.ddnsProvider = "duckdns";
    expect(problems(d, off()).ddnsHosts).toContain("duckdns.org");
    d.ddnsHosts = "chapel-test.duckdns.org";
    d.ddnsMinutes = 0.5;
    expect(problems(d, off()).ddnsMinutes).toBeDefined();
  });

  it("a token set on the server counts", () => {
    const s = { ...off(), ddns: { ...off().ddns, tokenSet: true } };
    const d = draftOf(s);
    d.ddnsProvider = "cloudflare";
    d.ddnsHosts = "chapel.example.org";
    expect(problems(d, s)).toEqual({});
    expect(problems(d, off()).ddnsToken).toBeDefined();
  });

  it("asks for the token tunnel's name and token, and keeps its name away from DDNS", () => {
    const d = draftOf(off());
    d.tunnelMode = "token";
    expect(Object.keys(problems(d, off())).sort()).toEqual(["tunnelHost", "tunnelToken"]);
    d.tunnelHost = "Live.Example.org";
    d.tunnelToken.input = "t";
    expect(problems(d, off())).toEqual({});
    d.ddnsProvider = "cloudflare";
    d.ddnsHosts = "live.example.org";
    d.ddnsToken.input = "k";
    expect(problems(d, off()).tunnelHost).toContain("tunnel's");
    d.tunnelMode = "quick";
    expect(problems(d, off())).toEqual({});
  });

  it("checks the router's address and the forwarded port", () => {
    const d = draftOf(off());
    d.portmap = true;
    d.portmapGateway = "router";
    expect(problems(d, off()).portmapGateway).toBeDefined();
    d.portmapGateway = "192.0.2.1";
    d.forwarded = true;
    expect(problems(d, off()).quicPublic).toBeDefined();
    d.quicPublic = ["203.0.113.5:29206"];
    expect(problems(d, off())).toEqual({});
    d.stun = true;
    d.stunServers = "nope";
    expect(problems(d, off()).stunServers).toContain("host:port");
  });
});

describe("the forwarded addresses", () => {
  it("is an ordered list: host:port or *:port, at most 8, none twice", () => {
    const s = { ...off(), quicPublic: ["site.example.org:29206", "*:40000"] };
    const d = draftOf(s);
    expect(d.forwarded).toBe(true);
    expect(d.quicPublic).toEqual(["site.example.org:29206", "*:40000"]);
    expect(changed(d, s)).toBe(false);
    moveItem(d.quicPublic, 1, -1);
    expect(d.quicPublic).toEqual(["*:40000", "site.example.org:29206"]);
    expect(changed(d, s)).toBe(true);
    expect(restarts(d, s)).toBe(false);
    expect(bodyOf(d).quicPublic).toEqual(["*:40000", "site.example.org:29206"]);
    d.quicPublic.push("  ");
    expect(bodyOf(d).quicPublic).toEqual(["*:40000", "site.example.org:29206"]);
    expect(problems(d, off())).toEqual({});
    d.quicPublic.push("SITE.example.org:29206");
    expect(problems(d, off()).quicPublic).toContain("twice");
    d.quicPublic = ["*:0"];
    expect(problems(d, off()).quicPublic).toContain("*:port");
    d.quicPublic = Array.from({ length: 9 }, (_, i) => `*:${40001 + i}`);
    expect(problems(d, off()).quicPublic).toContain("At most 8");
    d.forwarded = false;
    expect(problems(d, off())).toEqual({});
    expect(bodyOf(d).quicPublic).toEqual([]);
    expect(offSite({ ...off(), quicPublic: ["*:40000"] })).toBe(true);
  });

  it("checks each form and moves nothing past an end", () => {
    expect(forwardedAddress("*:29206")).toBe(true);
    expect(forwardedAddress("*:65536")).toBe(false);
    expect(forwardedAddress("*")).toBe(false);
    expect(forwardedAddress("203.0.113.5:29206")).toBe(true);
    expect(forwardedAddress("[2001:db8::1]:29206")).toBe(true);
    expect(forwardedAddress("site.example.org")).toBe(false);
    const l = ["a", "b", "c"];
    moveItem(l, 0, -1);
    moveItem(l, 2, 1);
    expect(l).toEqual(["a", "b", "c"]);
    moveItem(l, 0, 1);
    expect(l).toEqual(["b", "a", "c"]);
  });
});

describe("addresses", () => {
  it("marks DDNS names and fills in the tunnel's address", () => {
    const typed = ["idn://chapel.example.org:29206", "wss://other.example.org/idn/link"];
    const st = status({ publicUrls: [...typed, "wss://quick-test.trycloudflare.com/idn/link"] });
    expect(shownAddresses(typed, st, ["Chapel.example.org"])).toEqual([
      { url: typed[0], from: "typed", ddns: true },
      { url: typed[1], from: "typed", ddns: false },
      { url: "wss://quick-test.trycloudflare.com/idn/link", from: "tunnel", ddns: false },
    ]);
    expect(shownAddresses([], null, [])).toEqual([]);
  });

  it("offers the DDNS names not given yet", () => {
    expect(suggestedAddresses(["idn://chapel.example.org:29206"], ["chapel.example.org", "hall.example.org", "bad"])).toEqual(["idn://hall.example.org:29206"]);
    expect(hostOf("wss://Chapel.example.org/idn/link")).toBe("chapel.example.org");
    expect(hostOf("idn://[2001:db8::1]:29206")).toBe("[2001:db8::1]");
  });
});

describe("status in words", () => {
  it("says CGNAT plainly", () => {
    expect(cgnatWarning(status())).toBeNull();
    expect(cgnatWarning(null)).toBeNull();
    expect(cgnatWarning(status({ cgnatSuspected: true, cgnatReason: "the router's outside address is 100.64.3.9" }))).toBe(
      "Your internet provider shares one address between customers: only the Cloudflare tunnel works here.",
    );
  });

  it("says whether the port is open", () => {
    const s = { portmap: true, stun: STUN_DEFAULT, quicPublic: [] };
    expect(portLine(status({ mapped: "203.0.113.5:29206", mappedVia: "upnp" }), s)).toEqual({ text: "Open: the router forwards 203.0.113.5:29206 (UPnP)", status: "ok" });
    expect(portLine(status({ portmapError: "no router answered" }), s).status).toBe("warn");
    expect(portLine(status(), { portmap: false, stun: [], quicPublic: ["203.0.113.5:29206"] }).text).toBe("Forwarded by hand: 203.0.113.5:29206");
    expect(portLine(status(), { portmap: false, stun: [], quicPublic: ["site.example.org:29206", "*:40000"] }).text).toBe("Forwarded by hand: site.example.org:29206 (+1 more)");
    expect(portLine(status(), { portmap: false, stun: STUN_DEFAULT, quicPublic: [] }).text).toContain("hole punching");
    expect(portLine(status({ punched: "203.0.113.5:40000" }), { portmap: false, stun: STUN_DEFAULT, quicPublic: [] }).text).toContain("203.0.113.5:40000");
    expect(portLine(status(), { portmap: false, stun: [], quicPublic: [] }).status).toBe("off");
  });

  it("describes linked machines and counts those outside", () => {
    expect(machineLine({ via: "internet", transport: "quic", quicVia: "punched", rttMs: 41.6, address: "198.51.100.7:50000" })).toBe("From the internet · QUIC (hole punched) · 42 ms");
    expect(machineLine({ via: "lan", transport: "websocket", address: "192.0.2.20:1" })).toBe("On the LAN · WebSocket");
    expect(outsideCount([{ via: "lan" }, { via: "internet" }, { via: "tunnel" }])).toBe(2);
  });

  it("tells DDNS's last update and the time since", () => {
    const now = 10_000_000_000;
    expect(ddnsLine(undefined)).toBeNull();
    expect(ddnsLine({ provider: "duckdns", hosts: [], updatedMs: now - 5 * 60_000, address: "203.0.113.5" }, now)).toBe("Updated 5 minutes ago · 203.0.113.5");
    expect(ddnsLine({ provider: "duckdns", hosts: [] }, now)).toBe("Not updated yet");
    expect(minutesAgo(now - 30_000, now)).toBe("just now");
    expect(minutesAgo(now - 3 * 3600_000, now)).toBe("3 hours ago");
    expect(minutesAgo(now - 49 * 3600_000, now)).toBe("2 days ago");
  });

  it("tells the tunnel's state, cloudflared missing first", () => {
    expect(tunnelLine(undefined, true, "off")).toBeNull();
    expect(tunnelLine(undefined, false, "quick")?.text).toContain("cloudflared not installed");
    expect(tunnelLine({ mode: "quick", connected: true, restarts: 0, address: "wss://x.trycloudflare.com/idn/link" }, true, "quick")).toEqual({
      text: "Connected · wss://x.trycloudflare.com/idn/link",
      status: "ok",
    });
    expect(tunnelLine({ mode: "token", connected: false, restarts: 2, error: "bad token" }, true, "token")?.status).toBe("error");
  });

  it("says each service's reach in plain words", () => {
    expect(reachLine("yes")).toEqual({ text: "On the fast path", status: "ok" });
    expect(reachLine("viaWebsocket")).toEqual({ text: "Only over HTTPS, slower", status: "warn" });
    expect(reachLine("no")).toEqual({ text: "Not from off site", status: "off" });
  });

  it("tells site media's state", () => {
    expect(siteMediaLine({ on: false, running: false }).status).toBe("off");
    expect(siteMediaLine({ on: true, running: true }).text).toBe("Running");
    expect(siteMediaLine({ on: true, running: false }).status).toBe("info");
    expect(siteMediaLine({ on: true, running: false, error: "no gateway" })).toEqual({ text: "Not running: no gateway", status: "error" });
  });

  it("knows whether anything is offered off site", () => {
    expect(offSite(off())).toBe(false);
    expect(offSite({ ...off(), stun: STUN_DEFAULT })).toBe(true);
    expect(offSite({ ...off(), siteMedia: { on: true } })).toBe(true);
    expect(offSite({ ...off(), publicUrls: ["idn://chapel.example.org:29206"] })).toBe(true);
  });
});

describe("the site's link restarting after a remote access change", () => {
  const start = { since: 1_000, failed: false };
  it("a failed read is the restart itself, until it has gone on too long", () => {
    expect(afterRestartRead(start, false, 2_000)).toEqual({ since: 1_000, failed: true });
    expect(afterRestartRead(start, false, 1_000 + RESTART_MAX_MS)).toBeNull();
  });
  it("a working read ends it once one failed, or after the settle time (one just after the answer may be the link before)", () => {
    expect(afterRestartRead({ since: 1_000, failed: true }, true, 2_000)).toBeNull();
    expect(afterRestartRead(start, true, 2_000)).toBe(start);
    expect(afterRestartRead(start, true, 1_000 + RESTART_SETTLE_MS)).toBeNull();
  });
});
