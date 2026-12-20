// Site ▸ Remote access in the stub (used by routes/site.mjs: `GET/PUT /site/remote-access`). Presets
// for the shots, set with the site stub's control `{"remote": "off"|"ddns"|"cgnat"|"tunnel"}`.
// Names are made up (example.org, duckdns.org test names); addresses are documentation ones
// (192.0.2.x, 198.51.100.x, 203.0.113.x) and the shared-address range of a carrier (100.64.x).

const minAgo = (m) => Date.now() - m * 60_000;

// IDN's own STUN servers as the server reports them (`stunDefault`): made-up names here.
const STUN_DEFAULT = ["stun.example.net:3478"];
const notReached = () => ({ machineLink: "no", voice: "no", siteMedia: "no" });
const mediaOff = () => ({ on: false, running: false });

const offSettings = () => ({
  publicUrls: [],
  portmap: false,
  quicPublic: [],
  stun: [],
  ddns: { provider: "off", hosts: [], ipv6: false, checkSeconds: 300, tokenSet: false },
  tunnel: { mode: "off", tokenSet: false },
  siteMedia: { on: false },
});
// The site's link always runs (on the LAN with remote access off): the LAN's PCs linked.
const offStatus = () => ({
  running: true,
  httpPort: 8080,
  publicUrls: [],
  services: notReached(),
  siteMedia: mediaOff(),
  cgnatSuspected: false,
  cloudflaredInstalled: false,
  machines: [
    { fingerprint: "fp-chapel", name: "Chapel Box", transport: "quic", address: "192.0.2.31:29206", via: "lan", quicVia: "direct", rttMs: 1.2 },
    { fingerprint: "fp-booth", name: "Booth PC", transport: "quic", address: "192.0.2.40:29206", via: "lan", quicVia: "direct", rttMs: 0.8 },
  ],
});

const machines = () => [
  { fingerprint: "fp-chapel", name: "Chapel Box", transport: "quic", address: "192.0.2.31:29206", via: "lan", quicVia: "direct", rttMs: 1.2 },
  { fingerprint: "fp-annex", name: "Annex Display", transport: "quic", address: "198.51.100.44:61022", via: "internet", quicVia: "punched", rttMs: 38.4 },
  { fingerprint: "fp-home", name: "Pastor Laptop", transport: "websocket", address: "198.51.100.90:50112", via: "internet", rttMs: 52.0 },
];

export const PRESETS = {
  off: () => ({ settings: offSettings(), status: offStatus() }),
  ddns: () => ({
    settings: {
      ...offSettings(),
      publicUrls: ["idn://grace-chapel-test.duckdns.org:29206"],
      portmap: true,
      stun: [...STUN_DEFAULT],
      siteMedia: { on: true },
      ddns: { provider: "duckdns", hosts: ["grace-chapel-test.duckdns.org"], ipv6: false, checkSeconds: 300, tokenSet: true },
    },
    status: {
      running: true,
      httpPort: 8080,
      publicUrls: ["idn://grace-chapel-test.duckdns.org:29206"],
      publicIp: "203.0.113.57",
      punched: "203.0.113.57:29206",
      cgnatSuspected: false,
      services: { machineLink: "yes", voice: "yes", siteMedia: "yes" },
      siteMedia: { on: true, running: true },
      mapped: "203.0.113.57:29206",
      mappedVia: "upnp",
      ddns: { provider: "duckdns", hosts: ["grace-chapel-test.duckdns.org"], address: "203.0.113.57", updatedMs: minAgo(7), checkedMs: minAgo(2) },
      cloudflaredInstalled: false,
      machines: machines(),
    },
  }),
  // Forwarded by hand at two addresses, in the order machines try them: the DDNS name, then the
  // site's own public address as STUN learns it (a home connection whose address changes).
  forwarded: () => ({
    settings: {
      ...offSettings(),
      publicUrls: ["idn://grace-chapel-test.duckdns.org:29206"],
      quicPublic: ["grace-chapel-test.duckdns.org:29206", "*:29206"],
      stun: [...STUN_DEFAULT],
      ddns: { provider: "duckdns", hosts: ["grace-chapel-test.duckdns.org"], ipv6: false, checkSeconds: 300, tokenSet: true },
    },
    status: {
      running: true,
      httpPort: 8080,
      publicUrls: ["idn://grace-chapel-test.duckdns.org:29206"],
      publicIp: "203.0.113.57",
      punched: "203.0.113.57:29206",
      cgnatSuspected: false,
      services: { machineLink: "yes", voice: "yes", siteMedia: "no" },
      siteMedia: mediaOff(),
      ddns: { provider: "duckdns", hosts: ["grace-chapel-test.duckdns.org"], address: "203.0.113.57", updatedMs: minAgo(7), checkedMs: minAgo(2) },
      cloudflaredInstalled: false,
      machines: machines(),
    },
  }),
  cgnat: () => ({
    settings: { ...offSettings(), portmap: true, stun: [...STUN_DEFAULT] },
    status: {
      running: true,
      httpPort: 8080,
      publicUrls: [],
      publicIp: "198.51.100.200",
      cgnatSuspected: true,
      services: notReached(),
      siteMedia: mediaOff(),
      cgnatReason: "the router's outside address 100.64.18.7 isn't the one the internet sees (198.51.100.200)",
      portmapError: "the router mapped 100.64.18.7:29206, a shared address nothing outside reaches",
      cloudflaredInstalled: false,
      machines: machines().slice(0, 1),
    },
  }),
  tunnel: () => ({
    settings: {
      ...offSettings(),
      publicUrls: [],
      tunnel: { mode: "token", host: "live.grace-chapel.example.org", tokenSet: true },
      siteMedia: { on: true },
    },
    status: {
      running: true,
      httpPort: 8080,
      publicUrls: ["wss://live.grace-chapel.example.org/idn/link"],
      publicIp: "198.51.100.200",
      cgnatSuspected: true,
      cgnatReason: "the router's outside address 100.64.18.7 isn't public",
      services: { machineLink: "viaWebsocket", voice: "viaWebsocket", siteMedia: "no" },
      siteMedia: { on: true, running: false, error: "the media gateway isn't installed on this server" },
      tunnel: { mode: "token", address: "wss://live.grace-chapel.example.org/idn/link", connected: true, restarts: 1 },
      cloudflaredInstalled: true,
      machines: [machines()[0], { fingerprint: "fp-home", name: "Pastor Laptop", transport: "websocket", address: "198.51.100.90:50112", via: "tunnel", rttMs: 61.3 }],
    },
  }),
};

let state = PRESETS.off();
let rev = 1;

/** Whether remote access has a public address now (off-site joins need one). */
export const remotePublic = () => state.status.publicUrls.length > 0;

export function remoteReset(preset = "off") {
  state = (PRESETS[preset] ?? PRESETS.off)();
  rev += 1;
}

const answer = (restarting = false) => ({ settings: { ...state.settings, revision: `ra${rev}` }, status: state.status, stunDefault: [...STUN_DEFAULT], ...(restarting ? { restarting: true } : {}) });

/** The server's rule: the site's link starts again when the public addresses or the router's
 *  address change (`RemoteAccess.restarting` in the answer). */
const sameList = (a = [], b = []) => a.length === b.length && a.every((x, i) => x === b[i]);
const restartsLink = (before, after) => !sameList(before.publicUrls, after.publicUrls) || (before.portmapGateway ?? "") !== (after.portmapGateway ?? "");

/** Something reaches the site from outside (any part set). */
const offSite = (s) => s.publicUrls.length > 0 || (s.quicPublic ?? []).length > 0 || s.stun.length > 0 || s.portmap || s.ddns.provider !== "off" || s.tunnel.mode !== "off" || s.siteMedia.on;

/** Handles `/site/remote-access` (admin writes are checked by the caller). */
export function remoteRoute(req, res, { json, apiError, readBody, push }) {
  if (req.method === "GET") return json(res, 200, answer()), true;
  if (req.method !== "PUT") return false;
  readBody(req, (b) => {
    const m = String(req.headers["if-match"] ?? "").replace(/"/g, "");
    if (m && m !== `ra${rev}`) return apiError(res, 409, "conflict", "the remote access settings were changed by another operator; reload them or overwrite");
    if ((b.publicUrls ?? []).length > 16) return apiError(res, 400, "badRequest", "at most 16 public addresses");
    // A token left out keeps the one set (the Site Manager's rule); off has none.
    const ddnsOn = (b.ddns?.provider ?? "off") !== "off";
    const tunnelOn = (b.tunnel?.mode ?? "off") === "token";
    const ddnsSet = ddnsOn && (!!b.ddns?.token || state.settings.ddns.tokenSet);
    const tunnelSet = tunnelOn && (!!b.tunnel?.token || state.settings.tunnel.tokenSet);
    const { token: _d, ...ddns } = b.ddns ?? { provider: "off", hosts: [], ipv6: false, checkSeconds: 0 };
    const { token: _t, ...tunnel } = b.tunnel ?? { mode: "off" };
    const before = state.settings;
    state.settings = { ...offSettings(), ...b, ddns: { ...ddns, tokenSet: ddnsSet }, tunnel: { ...tunnel, tokenSet: tunnelSet } };
    delete state.settings.revision;
    state.status = offSite(state.settings)
      ? {
          ...state.status,
          running: true,
          httpPort: 8080,
          publicUrls: [...state.settings.publicUrls, ...(state.status.tunnel?.address ? [state.status.tunnel.address] : [])],
          siteMedia: { on: state.settings.siteMedia.on, running: state.settings.siteMedia.on },
        }
      : offStatus();
    rev += 1;
    push({ type: "siteChanged", parts: ["remoteAccess", "status"] });
    json(res, 200, answer(restartsLink(before, state.settings)));
  });
  return true;
}
