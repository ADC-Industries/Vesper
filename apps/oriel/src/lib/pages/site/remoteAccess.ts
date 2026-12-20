// Site ▸ Remote access's logic (plain TypeScript, unit tested; README "Remote access"): the
// form's draft made from the server's settings (the Site Manager's remote access and Vesper's
// public addresses), its checks (the server's own, in words, before it would answer 400), the
// `PUT` body it makes (the whole setting; tokens only when typed), the public addresses with
// those filled in by DDNS or the tunnel, and the status in plain words.

import type { DdnsProvider, LinkedMachine, OffSiteReach, RemoteAccessSettings, RemoteAccessStatus, SiteMediaState, SiteMediaSettings, TunnelMode } from "$protocol";
import type { Status } from "@vesper/ui";

/** At most this many public addresses (`REMOTE_ACCESS_MAX_URLS`; the tunnel's counts as one). */
export const MAX_URLS = 16;
/** At most this many STUN servers (`REMOTE_ACCESS_MAX_STUN`). */
export const MAX_STUN = 16;
/** At most this many forwarded addresses of the door (`REMOTE_ACCESS_MAX_QUIC_PUBLIC`). */
export const MAX_FORWARDED = 8;
/** The DDNS check interval's range and default, seconds (`DDNS_CHECK_*`). */
export const DDNS_CHECK_MIN = 60;
export const DDNS_CHECK_MAX = 86_400;
export const DDNS_CHECK_DEFAULT = 300;
/** The link's QUIC port (UDP) and its HTTP port (the WebSocket `/idn/link`). */
export const QUIC_PORT = 29206;
export const LINK_HTTP_PORT = 8080;

export const DDNS_PROVIDERS: { value: DdnsProvider; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "duckdns", label: "DuckDNS" },
  { value: "cloudflare", label: "Cloudflare" },
  { value: "dyndns2", label: "dyndns2 (No-IP, Dyn, …)" },
];
export const TUNNEL_MODES: { value: TunnelMode; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "quick", label: "Quick test name" },
  { value: "token", label: "Token + public name" },
];

/** A write-only token in the form: kept as it is, or replaced by what was typed (the Site
 *  Manager's setting has no way to clear one). */
export interface TokenDraft {
  /** What was typed ("": nothing typed, the one set is kept). */
  input: string;
}

/** The form's draft. Lists are edited as text: one entry per line. */
export interface RemoteDraft {
  publicUrls: string[];
  portmap: boolean;
  portmapGateway: string;
  /** "I forwarded it myself": the forwarded addresses are used. */
  forwarded: boolean;
  /** The forwarded addresses (`host:port` or `*:port`), in the order machines try them. */
  quicPublic: string[];
  stun: boolean;
  /** STUN servers, one per line (none: IDN's default ones). */
  stunServers: string;
  ddnsProvider: DdnsProvider;
  /** DDNS names, one per line (or comma separated). */
  ddnsHosts: string;
  ddnsUser: string;
  ddnsServer: string;
  ddnsIpv6: boolean;
  /** Minutes in the form: easier to read than seconds. */
  ddnsMinutes: number;
  ddnsToken: TokenDraft;
  tunnelMode: TunnelMode;
  tunnelHost: string;
  tunnelToken: TokenDraft;
  /** Site media as set (its other fields sent back as they are). */
  siteMedia: SiteMediaSettings;
}

function sameList(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** The draft of the server's settings (`stunDefault`: IDN's own STUN servers, shown as "the
 *  default" rather than listed). */
export function draftOf(s: RemoteAccessSettings, stunDefault: string[] = []): RemoteDraft {
  const secs = s.ddns.checkSeconds || DDNS_CHECK_DEFAULT;
  return {
    publicUrls: [...s.publicUrls],
    portmap: s.portmap,
    portmapGateway: s.portmapGateway ?? "",
    forwarded: s.quicPublic.length > 0,
    quicPublic: [...s.quicPublic],
    stun: s.stun.length > 0,
    stunServers: sameList(s.stun, stunDefault) ? "" : s.stun.join("\n"),
    ddnsProvider: s.ddns.provider,
    ddnsHosts: s.ddns.hosts.join("\n"),
    ddnsUser: s.ddns.user ?? "",
    ddnsServer: s.ddns.server ?? "",
    ddnsIpv6: s.ddns.ipv6,
    ddnsMinutes: Math.round((secs / 60) * 100) / 100,
    ddnsToken: { input: "" },
    tunnelMode: s.tunnel.mode,
    tunnelHost: s.tunnel.host ?? "",
    tunnelToken: { input: "" },
    siteMedia: { ...s.siteMedia },
  };
}

/** One entry per line or comma; blanks dropped. */
export function lines(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0);
}

/** The token as a request field: a new one, or absent to keep the one set. */
function tokenField(t: TokenDraft): { token?: string } {
  return t.input.trim() ? { token: t.input.trim() } : {};
}

/** The `PUT` body of a draft: the whole setting (tokens only when typed; `revision` and
 *  `tokenSet` are answers only, sent as the server ignores them). Hole punching on with no
 *  server typed uses IDN's default ones (`stunDefault`). */
export function bodyOf(d: RemoteDraft, stunDefault: string[] = []): RemoteAccessSettings {
  const gateway = d.portmapGateway.trim();
  const forwarded = d.forwarded ? d.quicPublic.map((a) => a.trim()).filter((a) => a.length > 0) : [];
  const user = d.ddnsUser.trim();
  const server = d.ddnsServer.trim();
  const host = d.tunnelHost.trim().toLowerCase();
  const stun = lines(d.stunServers);
  return {
    publicUrls: d.publicUrls.map((u) => u.trim()).filter((u) => u.length > 0),
    portmap: d.portmap,
    ...(d.portmap && gateway ? { portmapGateway: gateway } : {}),
    quicPublic: forwarded,
    stun: d.stun ? (stun.length ? stun : [...stunDefault]) : [],
    ddns: {
      provider: d.ddnsProvider,
      hosts: lines(d.ddnsHosts).map((h) => h.toLowerCase()),
      ...(d.ddnsProvider === "dyndns2" && user ? { user } : {}),
      ...(d.ddnsProvider === "dyndns2" && server ? { server } : {}),
      ipv6: d.ddnsIpv6,
      checkSeconds: Math.round(d.ddnsMinutes * 60),
      ...tokenField(d.ddnsToken),
      tokenSet: false,
    },
    tunnel: {
      mode: d.tunnelMode,
      ...(d.tunnelMode === "token" && host ? { host } : {}),
      ...tokenField(d.tunnelToken),
      tokenSet: false,
    },
    siteMedia: { ...d.siteMedia },
  };
}

/** True when the draft would change the server's settings. */
export function changed(d: RemoteDraft, s: RemoteAccessSettings, stunDefault: string[] = []): boolean {
  if (d.ddnsToken.input.trim() || d.tunnelToken.input.trim()) return true;
  return JSON.stringify(bodyOf(d, stunDefault)) !== JSON.stringify(bodyOf(draftOf(s, stunDefault), stunDefault));
}

/** Applying the draft starts the site's link again: the public addresses and the router's
 *  address are Vesper's start settings of the link (the rest applies at once). */
export function restarts(d: RemoteDraft, s: RemoteAccessSettings): boolean {
  const b = bodyOf(d);
  return !sameList(b.publicUrls, s.publicUrls) || (b.portmapGateway ?? "") !== (s.portmapGateway ?? "");
}

/** Something reaches the site from off site (or is offered to): any part set. */
export function offSite(s: RemoteAccessSettings): boolean {
  return (
    s.publicUrls.length > 0 ||
    s.quicPublic.length > 0 ||
    s.stun.length > 0 ||
    s.portmap ||
    s.ddns.provider !== "off" ||
    s.tunnel.mode !== "off" ||
    s.siteMedia.on
  );
}

/** A DNS name (two labels at least: letters, digits, `-`). */
export function dnsName(s: string): boolean {
  const labels = s.split(".");
  return (
    s.length <= 253 &&
    labels.length >= 2 &&
    labels.every((l) => l.length > 0 && l.length <= 63 && !l.startsWith("-") && !l.endsWith("-") && /^[A-Za-z0-9-]+$/.test(l))
  );
}

function ipv4(s: string): boolean {
  const p = s.split(".");
  return p.length === 4 && p.every((x) => /^\d{1,3}$/.test(x) && Number(x) <= 255);
}

/** `host:port`: an IPv4 address or a DNS name, or `[v6]:port`; the port not 0. */
export function hostPort(s: string): boolean {
  const m = /^\[([0-9A-Fa-f:.]+)\]:(\d{1,5})$/.exec(s) ?? /^([^:\s]+):(\d{1,5})$/.exec(s);
  if (!m) return false;
  const port = Number(m[2]);
  if (port < 1 || port > 65535) return false;
  const host = m[1] ?? "";
  return s.startsWith("[") ? host.includes(":") : ipv4(host) || dnsName(host);
}

/** A forwarded address of the door: `host:port`, or `*:port` (the site's own public address
 *  as STUN learns it, with that port). */
export function forwardedAddress(s: string): boolean {
  const star = /^\*:(\d{1,5})$/.exec(s);
  if (star) return Number(star[1]) >= 1 && Number(star[1]) <= 65535;
  return hostPort(s);
}

/** Moves item `i` of `list` by `by` places (−1: up, 1: down), in place; nothing past an end. */
export function moveItem<T>(list: T[], i: number, by: number): void {
  const j = i + by;
  if (i < 0 || i >= list.length || j < 0 || j >= list.length) return;
  const [x] = list.splice(i, 1);
  list.splice(j, 0, x as T);
}

/** A link address machines are given: `idn://host:29206`, `wss://host/idn/link`. */
export function linkAddress(u: string): boolean {
  const rest = ["idn://", "wss://", "ws://"].map((p) => (u.startsWith(p) ? u.slice(p.length) : null)).find((r) => r !== null);
  if (rest === undefined || rest === null) return false;
  return (rest.split("/")[0] ?? "").length > 0 && !/\s/.test(rest) && u.length <= 512;
}

/** What is wrong with the draft, by field (none: it can be applied). */
export function problems(d: RemoteDraft, s: Pick<RemoteAccessSettings, "ddns" | "tunnel">): Record<string, string> {
  const p: Record<string, string> = {};
  const tunnelOn = d.tunnelMode !== "off";
  const urls = d.publicUrls.map((u) => u.trim()).filter((u) => u);
  const max = MAX_URLS - (tunnelOn ? 1 : 0);
  if (urls.length > max) p.publicUrls = `At most ${max} public addresses${tunnelOn ? " (the tunnel's counts as one)" : ""}.`;
  const bad = urls.find((u) => !linkAddress(u));
  if (bad) p.publicUrls = `“${bad}” isn't a link address: idn://host:${QUIC_PORT} or wss://host/idn/link.`;
  const twice = urls.find((u, i) => urls.indexOf(u) !== i);
  if (twice) p.publicUrls = `“${twice}” is in the list twice.`;
  const gw = d.portmapGateway.trim();
  if (d.portmap && gw && !ipv4(gw)) p.portmapGateway = "The router's address is an IPv4 address (192.168.1.1, for example).";
  if (d.forwarded) {
    const fwd = d.quicPublic.map((a) => a.trim()).filter((a) => a);
    const b = fwd.find((a) => !forwardedAddress(a));
    const twice = fwd.find((a, i) => fwd.findIndex((x) => x.toLowerCase() === a.toLowerCase()) !== i);
    if (!fwd.length) p.quicPublic = "Type the address and port the router forwards (host:port).";
    else if (fwd.length > MAX_FORWARDED) p.quicPublic = `At most ${MAX_FORWARDED} forwarded addresses.`;
    else if (b) p.quicPublic = `“${b}” isn't host:port or *:port.`;
    else if (twice) p.quicPublic = `“${twice}” is in the list twice.`;
  }
  if (d.stun) {
    const stun = lines(d.stunServers);
    if (stun.length > MAX_STUN) p.stunServers = `At most ${MAX_STUN} STUN servers.`;
    const b = stun.find((x) => !hostPort(x));
    if (b) p.stunServers = `“${b}” isn't host:port.`;
  }
  const hosts = lines(d.ddnsHosts).map((h) => h.toLowerCase());
  if (d.ddnsProvider !== "off") {
    const b = hosts.find((h) => !dnsName(h));
    if (!hosts.length) p.ddnsHosts = "Type the names DDNS keeps current.";
    else if (b) p.ddnsHosts = `“${b}” isn't a DNS name.`;
    else if (d.ddnsProvider === "duckdns" && hosts.some((h) => !h.endsWith(".duckdns.org"))) p.ddnsHosts = "DuckDNS names end in .duckdns.org.";
    if (!tokenWillBeSet(d.ddnsToken, s.ddns.tokenSet)) p.ddnsToken = "DDNS needs its token.";
    if (d.ddnsProvider === "dyndns2") {
      const server = d.ddnsServer.trim();
      if (!server) p.ddnsServer = "dyndns2 needs its server (members.dyndns.org, dynupdate.no-ip.com).";
      else if (server.startsWith("http://")) p.ddnsServer = "The server must use https: the password goes with every request.";
      if (!d.ddnsUser.trim()) p.ddnsUser = "dyndns2 needs its user.";
    }
    const secs = Math.round(d.ddnsMinutes * 60);
    if (!Number.isFinite(secs) || secs < DDNS_CHECK_MIN || secs > DDNS_CHECK_MAX) p.ddnsMinutes = "Every 1 minute to 24 hours (1440 minutes).";
  }
  if (d.tunnelMode === "token") {
    const h = d.tunnelHost.trim().toLowerCase();
    if (!h) p.tunnelHost = "Type the public name set in Cloudflare's dashboard.";
    else if (!dnsName(h)) p.tunnelHost = `“${h}” isn't a DNS name.`;
    else if (d.ddnsProvider !== "off" && hosts.includes(h)) p.tunnelHost = "That name is the tunnel's: DDNS can't keep it too.";
    if (!tokenWillBeSet(d.tunnelToken, s.tunnel.tokenSet)) p.tunnelToken = "The tunnel needs its token (from Cloudflare's dashboard).";
  }
  return p;
}

function tokenWillBeSet(t: TokenDraft, set: boolean): boolean {
  return !!t.input.trim() || set;
}

/** What the token field shows: a new one typed, "set" or "not set". */
export function tokenState(t: TokenDraft, set: boolean): string {
  if (t.input.trim()) return "new token typed";
  return set ? "set" : "not set";
}

/** One public address as the page lists it: typed in, or filled in from the tunnel. */
export interface ShownAddress {
  url: string;
  /** "typed" (in the settings), "tunnel" (the Cloudflare tunnel's, filled in). */
  from: "typed" | "tunnel";
  /** Kept current by DDNS (its host is one of the DDNS names). */
  ddns: boolean;
}

/** A link address's host (`idn://host:29206` → `host`). */
export function hostOf(u: string): string {
  const rest = u.replace(/^[a-z]+:\/\//, "");
  const hp = rest.split("/")[0] ?? "";
  if (hp.startsWith("[")) return hp.slice(0, hp.indexOf("]") + 1);
  return (hp.split(":")[0] ?? "").toLowerCase();
}

/** The addresses machines are given: the typed ones (marked when DDNS keeps their name), then
 *  the ones filled in by the tunnel (from the status, which the settings don't hold). */
export function shownAddresses(typed: string[], status: Pick<RemoteAccessStatus, "publicUrls"> | null, ddnsHosts: string[]): ShownAddress[] {
  const names = new Set(ddnsHosts.map((h) => h.toLowerCase()));
  const out: ShownAddress[] = typed.map((url) => ({ url, from: "typed", ddns: names.has(hostOf(url)) }));
  for (const url of status?.publicUrls ?? []) if (!typed.includes(url)) out.push({ url, from: "tunnel", ddns: false });
  return out;
}

/** The DDNS names not yet given to machines: offered as `idn://name:29206` to add. */
export function suggestedAddresses(typed: string[], ddnsHosts: string[]): string[] {
  const have = new Set(typed.map(hostOf));
  return ddnsHosts.map((h) => h.toLowerCase()).filter((h) => dnsName(h) && !have.has(h)).map((h) => `idn://${h}:${QUIC_PORT}`);
}

/** The carrier-grade NAT warning, in plain words (null: not suspected). */
export function cgnatWarning(s: Pick<RemoteAccessStatus, "cgnatSuspected" | "cgnatReason"> | null): string | null {
  if (!s?.cgnatSuspected) return null;
  return "Your internet provider shares one address between customers: only the Cloudflare tunnel works here.";
}

/** Whether machines outside can reach the port, in words, with a colour. */
export function portLine(s: RemoteAccessStatus, settings: Pick<RemoteAccessSettings, "portmap" | "quicPublic" | "stun">): { text: string; status: Status } {
  const punching = settings.stun.length > 0;
  if (s.mapped) return { text: `Open: the router forwards ${s.mapped}${s.mappedVia ? ` (${viaWord(s.mappedVia)})` : ""}`, status: "ok" };
  const fwd = settings.quicPublic;
  if (fwd.length) return { text: `Forwarded by hand: ${fwd[0]}${fwd.length > 1 ? ` (+${fwd.length - 1} more)` : ""}`, status: "ok" };
  if (settings.portmap && s.portmapError) return { text: `The router didn't open it: ${s.portmapError}`, status: "warn" };
  if (settings.portmap) return { text: "Asking the router…", status: "info" };
  if (punching && s.punched) return { text: `Not forwarded: machines reach it by hole punching at ${s.punched}`, status: "info" };
  if (punching) return { text: "Not forwarded: machines reach it by hole punching", status: "info" };
  return { text: "Not forwarded", status: "off" };
}

/** How the router maps the port, as it is called (PCP, NAT-PMP, UPnP). */
export function viaWord(v: string): string {
  return v === "pcp" ? "PCP" : v === "natpmp" ? "NAT-PMP" : v === "upnp" ? "UPnP" : v;
}

/** A linked machine's line: where from, over what, and its round trip. */
export function machineLine(m: Pick<LinkedMachine, "via" | "transport" | "quicVia" | "rttMs" | "address">): string {
  const where = m.via === "lan" ? "On the LAN" : m.via === "tunnel" ? "Through the tunnel" : "From the internet";
  const how = m.transport === "quic" ? (m.quicVia === "punched" ? "QUIC (hole punched)" : "QUIC") : "WebSocket";
  return [where, how, m.rttMs !== undefined ? `${Math.round(m.rttMs)} ms` : null].filter(Boolean).join(" · ");
}

/** The machines linked from outside (not on the LAN). */
export function outsideCount(ms: Pick<LinkedMachine, "via">[]): number {
  return ms.filter((m) => m.via !== "lan").length;
}

/** "Last updated …" of the DDNS updater, with the address it sent. */
export function ddnsLine(d: RemoteAccessStatus["ddns"], now = Date.now()): string | null {
  if (!d) return null;
  const addr = [d.address, d.addressV6].filter(Boolean).join(" and ");
  if (!d.updatedMs) return d.error ? null : "Not updated yet";
  return `Updated ${minutesAgo(d.updatedMs, now)}${addr ? ` · ${addr}` : ""}`;
}

/** "just now", "5 minutes ago", "3 hours ago", "2 days ago". */
export function minutesAgo(ms: number, now = Date.now()): string {
  const m = Math.max(0, Math.floor((now - ms) / 60_000));
  if (m < 1) return "just now";
  if (m < 60) return `${m} minute${m === 1 ? "" : "s"} ago`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} hour${h === 1 ? "" : "s"} ago`;
  const d = Math.floor(h / 24);
  return `${d} day${d === 1 ? "" : "s"} ago`;
}

/** The tunnel's state in words (null: it doesn't run). */
export function tunnelLine(t: RemoteAccessStatus["tunnel"], cloudflaredInstalled: boolean, mode: TunnelMode): { text: string; status: Status } | null {
  if (mode === "off") return null;
  if (!cloudflaredInstalled) return { text: "cloudflared not installed: the Vesper Launcher on this server installs it within a minute or two", status: "warn" };
  if (!t) return { text: "Starting…", status: "info" };
  if (t.connected) return { text: `Connected${t.address ? ` · ${t.address}` : ""}`, status: "ok" };
  if (t.error) return { text: `Not connected: ${t.error}`, status: "error" };
  return { text: "Connecting…", status: "info" };
}

/** A service's reach from off site, in plain words. */
export function reachLine(r: OffSiteReach): { text: string; status: Status } {
  if (r === "yes") return { text: "On the fast path", status: "ok" };
  if (r === "viaWebsocket") return { text: "Only over HTTPS, slower", status: "warn" };
  return { text: "Not from off site", status: "off" };
}

/** Site media's state in words. */
export function siteMediaLine(m: SiteMediaState): { text: string; status: Status } {
  if (m.error) return { text: m.on ? `Not running: ${m.error}` : m.error, status: m.on ? "error" : "warn" };
  if (m.running) return { text: "Running", status: "ok" };
  if (m.on) return { text: "Starting…", status: "info" };
  return { text: "Off", status: "off" };
}

/** A restart of the site's link that a remote access change started (`RemoteAccess.restarting`
 *  in the `PUT` answer): when it was answered, and whether a read failed since (the Site
 *  Manager was down: the restart was seen). */
export interface LinkRestart {
  since: number;
  failed: boolean;
}

/** How long a read may keep failing after the answer before the restart counts as over and the
 *  failure is shown as a problem (a Site Manager that doesn't come back). */
export const RESTART_MAX_MS = 180_000;
/** A read that works this long after the answer ends the restart even if none failed (a
 *  restart too quick to be seen); sooner, a working read may still be the link before it. */
export const RESTART_SETTLE_MS = 10_000;

/**
 * After a read of remote access while the link restarts: the restart's state from then on, or
 * null when it is over. A failed read is the restart itself (never a problem) until
 * [`RESTART_MAX_MS`]; a working read ends it once a read failed, or after
 * [`RESTART_SETTLE_MS`] (one just after the answer may come before the restart began).
 */
export function afterRestartRead(r: LinkRestart, ok: boolean, now: number): LinkRestart | null {
  const age = now - r.since;
  if (ok) return r.failed || age >= RESTART_SETTLE_MS ? null : r;
  return age >= RESTART_MAX_MS ? null : { ...r, failed: true };
}
