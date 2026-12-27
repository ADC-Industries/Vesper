//! Remote access (`/api/v1/site/remote-access`): the site's machines and apps reaching the
//! site's server from off site, over IDN's link (the Site Manager's link component).
//!
//! The link runs whenever the site's Site Manager runs here, on the LAN too: PCs join the
//! site as machines when their Launcher pairs ([`crate::PairResponse::link_token`]) and their
//! apps reach the server through it. Remote access is what reaches it from off site, and the
//! **Site Manager owns it** (IDN's remote access setting, idn-site-manager §SM.17.2, kept in
//! the site's store with its tokens in a file of its own): the forwarded address
//! ([`RemoteAccessSettings::quic_public`]), hole punching ([`RemoteAccessSettings::stun`]),
//! asking the router ([`RemoteAccessSettings::portmap`]), the DDNS updater
//! ([`DdnsSettings`]), the Cloudflare Tunnel ([`TunnelSettings`], run with `cloudflared`,
//! which the Vesper Launcher installs) and site media ([`SiteMediaSettings`]). Each part
//! takes effect at once when set; nothing restarts.
//!
//! Vesper keeps only what IDN takes as start settings alone: the public addresses machines
//! are given ([`RemoteAccessSettings::public_urls`]) and the router to ask
//! ([`RemoteAccessSettings::portmap_gateway`]); changing them starts the site's Site Manager
//! again (linked machines and apps reconnect within seconds).
//!
//! One UDP port reaches the site from outside, the link's [`LINK_QUIC_PORT`] (the door: the
//! machines' link, Voice and site media), and the HTTP port [`LINK_HTTP_PORT`] (the WebSocket
//! link, what a tunnel or a TLS proxy points at).
//!
//! The Vesper API is offered to linked machines as the link service [`LINK_API_SERVICE`], to
//! machines tagged [`LINK_PC_TAG`]. The site's other machines (display boxes, Vesper servers
//! that are machines of the site) are enrolled on the link by the site's server and tagged
//! [`LINK_MACHINE_TAG`]; they offer [`LINK_CODEX_SERVICE`] and [`LINK_MOSAIC_SERVICE`].
//!
//! Tokens (the DDNS token, the tunnel's token) are write-only: an answer says whether one is
//! set (`tokenSet`); a request without one keeps the one set.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The most public addresses machines are given (IDN's limit; a tunnel's counts as one).
pub const REMOTE_ACCESS_MAX_URLS: usize = 16;
/// The most STUN servers.
pub const REMOTE_ACCESS_MAX_STUN: usize = 16;
/// The link service under which the Vesper API is offered to the site's machines: an HTTP
/// connection over a link stream, answered by the server's own API in-process.
pub const LINK_API_SERVICE: &str = "vesper.api";
/// The machine tag a PC enrolled at its Launcher's pairing carries (its value: the PC's row,
/// `SitePc.id`); only machines with it may open [`LINK_API_SERVICE`].
pub const LINK_PC_TAG: &str = "vesper-pc";
/// The machine tag a machine of the site (a display box, a Vesper server that is a machine
/// of another server's site) carries once enrolled on the link by the site's server (its value:
/// the machine's fingerprint in the site's device list); only machines with it may open
/// [`LINK_CODEX_SERVICE`]. Removing the device revokes the link machines tagged with it.
pub const LINK_MACHINE_TAG: &str = "vesper-machine";
/// The link service of a Vesper Codex: on the site's server (served in-process, machines
/// tagged [`LINK_MACHINE_TAG`]) and on a machine showing its own Codex (its Node's service).
/// One request per stream, framed (`vesper_codex::link_stream`).
pub const LINK_CODEX_SERVICE: &str = "vesper.codex";
/// The link service under which the site's media library is offered over the link (IDN's
/// `idn_library::stream::SERVICE`, served by the site's Site Manager): to machines tagged
/// [`LINK_MACHINE_TAG`] only. The library is the Codex's ([`crate::LinkLibrary`]).
pub const LINK_LIBRARY_SERVICE: &str = "site.library";
/// The link service of a Vesper Mosaic Display box (its Node's service, opened by the site's
/// server): the box's API (`protocol::mosaic_box`) as HTTP/1.1 on the stream.
pub const LINK_MOSAIC_SERVICE: &str = "vesper.mosaic";
/// The link's WebSocket port on the site's server (IDN's HTTP port: `/idn/link`).
pub const LINK_HTTP_PORT: u16 = 8080;
/// The link's QUIC port on the site's server (UDP): the site's one door from outside.
pub const LINK_QUIC_PORT: u16 = 29206;
/// The port the Launcher's local proxy for the apps (`LauncherLink.proxy`) takes on
/// `127.0.0.1` when it is free (any free one otherwise): the same address after a Launcher
/// restart, so an app's connection through it comes back by itself.
pub const LINK_PROXY_PORT: u16 = 5559;
/// The DDNS updater's check interval: default and bounds (seconds; IDN's).
pub const DDNS_CHECK_DEFAULT: u32 = 300;
/// The DDNS check interval's least (seconds).
pub const DDNS_CHECK_MIN: u32 = 60;
/// The DDNS check interval's most (seconds).
pub const DDNS_CHECK_MAX: u32 = 86_400;

/// Who keeps the DDNS names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DdnsProvider {
    /// No updater (the router's own DDNS client, or none).
    #[default]
    Off,
    /// A dyndns2 service (`server`, `user`, the password as the token).
    Dyndns2,
    /// Cloudflare's API (a token with Zone → DNS → Edit on the zone).
    Cloudflare,
    /// DuckDNS (its token).
    Duckdns,
}

/// The built-in DDNS updater (the Site Manager's): keeps names on the site's public IPv4
/// address as a STUN server sees it (and its IPv6 with `ipv6`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DdnsSettings {
    /// Who keeps the names (`off`: no updater).
    #[serde(default)]
    pub provider: DdnsProvider,
    /// The names kept current (`church.example.org`).
    #[serde(default)]
    pub hosts: Vec<String>,
    /// dyndns2's user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user: Option<String>,
    /// dyndns2's server (`members.dyndns.org`, `dynupdate.no-ip.com`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<String>,
    /// The names' IPv6 (`AAAA`) kept too.
    #[serde(default)]
    pub ipv6: bool,
    /// How often it checks, seconds ([`DDNS_CHECK_MIN`]–[`DDNS_CHECK_MAX`]; 0: the default,
    /// [`DDNS_CHECK_DEFAULT`]).
    #[serde(default)]
    pub check_seconds: u32,
    /// Requests only: a new token (dyndns2's password, Cloudflare's API token, DuckDNS's
    /// token); absent (or blank) keeps the one set. Never in answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub token: Option<String>,
    /// Answers only: a token is set.
    #[serde(default)]
    pub token_set: bool,
}

/// Which Cloudflare Tunnel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TunnelMode {
    /// No tunnel.
    #[default]
    Off,
    /// A throwaway `*.trycloudflare.com` name, no account needed: for trying only (the name
    /// changes whenever `cloudflared` starts again).
    Quick,
    /// A tunnel made in Cloudflare's dashboard: its token, and the public name it serves
    /// (pointed at the link's HTTP port, `http://localhost:8080`).
    Token,
}

/// A Cloudflare Tunnel the Site Manager runs (`cloudflared`, installed by the Vesper Launcher
/// when the tunnel is on): for a site behind carrier-grade NAT.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TunnelSettings {
    /// Which tunnel.
    #[serde(default)]
    pub mode: TunnelMode,
    /// `token`: the tunnel's public name (machines are given `wss://<host>/idn/link`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub host: Option<String>,
    /// Requests only: a new tunnel token; absent (or blank) keeps the one set. Never in
    /// answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub token: Option<String>,
    /// Answers only: a token is set.
    #[serde(default)]
    pub token_set: bool,
}

/// Site media (the Site Manager's): remote sites' and off-site machines' media crossing the
/// site's door, through IDN's media gateway. Off by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteMediaSettings {
    /// The gateway runs.
    #[serde(default)]
    pub on: bool,
    /// The bandwidth each way per link, Mbit/s (absent: IDN's default, 40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit_mbps: Option<u32>,
    /// The groups whose sources cross, comma separated (absent: `public`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub groups: Option<String>,
    /// How sound crosses: `auto`, `pcm` or `opus` (absent: auto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sound: Option<String>,
}

/// `PUT /api/v1/site/remote-access` (admins; `If-Match`), and the settings in its answers:
/// the whole setting (a part left out is off).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccessSettings {
    /// Vesper's (a start setting of the link: a change starts the Site Manager again): the
    /// addresses machines are given besides this server's LAN ones and the tunnel's, at most
    /// [`REMOTE_ACCESS_MAX_URLS`]: `idn://host:29206` (QUIC), `wss://host/idn/link` (the
    /// WebSocket behind a TLS proxy or a tunnel). Use a DNS name rather than an IP.
    #[serde(default)]
    pub public_urls: Vec<String>,
    /// Vesper's (a start setting, as `public_urls`): the router to ask by PCP / NAT-PMP (an
    /// IPv4 address); none: the default route's gateway (found on Linux only; elsewhere
    /// only UPnP IGD is asked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub portmap_gateway: Option<String>,
    /// The Site Manager's: the door (UDP 29206) as forwarded by hand on the router,
    /// `host:port`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub quic_public: Option<String>,
    /// The Site Manager's: STUN servers (`host:port`) for hole punching; empty: no hole
    /// punching ([`RemoteAccess::stun_default`] are IDN's own).
    #[serde(default)]
    pub stun: Vec<String>,
    /// The Site Manager's: ask the router to forward the door's port (PCP, NAT-PMP, UPnP
    /// IGD).
    #[serde(default)]
    pub portmap: bool,
    /// The Site Manager's DDNS updater.
    #[serde(default)]
    pub ddns: DdnsSettings,
    /// The Site Manager's Cloudflare Tunnel.
    #[serde(default)]
    pub tunnel: TunnelSettings,
    /// The Site Manager's site media.
    #[serde(default)]
    pub site_media: SiteMediaSettings,
    /// The settings' revision (answers only; ignored in requests).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revision: Option<String>,
}

/// How a service is reached from off site (IDN's `OffSiteReach`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OffSiteReach {
    /// On the door's UDP port (forwarded, mapped or punched): the fast path.
    Yes,
    /// Only over HTTPS (the tunnel or a proxy to the HTTP port): slower.
    ViaWebsocket,
    /// Not from off site.
    #[default]
    No,
}

/// Each service's reach from off site.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ServicesReach {
    /// The machines' link (PCs' apps, the site's machines).
    pub machine_link: OffSiteReach,
    /// IDN Voice.
    pub voice: OffSiteReach,
    /// Site media.
    pub site_media: OffSiteReach,
}

/// Site media's state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteMediaState {
    /// Turned on.
    pub on: bool,
    /// The gateway runs now.
    pub running: bool,
    /// What last went wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// How a linked machine reaches the site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LinkedVia {
    /// From the site's own network (a private address).
    Lan,
    /// From the internet (a public address).
    Internet,
    /// Through the Cloudflare Tunnel.
    Tunnel,
}

/// A machine linked now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkedMachine {
    /// Its fingerprint.
    pub fingerprint: String,
    /// Its name.
    pub name: String,
    /// `quic` or `websocket`.
    pub transport: String,
    /// Its address as seen here (through a tunnel: the tunnel's).
    pub address: String,
    /// Where it links from.
    pub via: LinkedVia,
    /// On QUIC after starting on the WebSocket: `direct` or `punched`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub quic_via: Option<String>,
    /// Why its last move to QUIC failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub quic_error: Option<String>,
    /// The link's round trip, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rtt_ms: Option<f64>,
}

/// The DDNS updater's state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DdnsState {
    /// `dyndns2`, `cloudflare` or `duckdns`.
    pub provider: String,
    /// The names kept current.
    pub hosts: Vec<String>,
    /// The IPv4 address last sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// The IPv6 address last sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address_v6: Option<String>,
    /// When the names were last updated or found right (ms since 1970).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub updated_ms: Option<i64>,
    /// When it last checked (ms since 1970).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checked_ms: Option<i64>,
    /// Why the last try failed, or why it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// The tunnel's state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TunnelState {
    /// `quick` or `token`.
    pub mode: String,
    /// The link's address through it (`wss://…/idn/link`), once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// `cloudflared` is connected to Cloudflare.
    pub connected: bool,
    /// Times it was started again after it ended.
    pub restarts: u32,
    /// Why it isn't running, or its last error line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// Remote access now (answers only), as the Site Manager reports it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccessStatus {
    /// The link component runs (whenever the site's Site Manager runs here: the LAN's PCs
    /// link to it too).
    pub running: bool,
    /// Why it doesn't run, or its HTTP port isn't served.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// The link's HTTP port (the WebSocket `/idn/link`; what a tunnel points at).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub http_port: Option<u16>,
    /// The addresses machines are given now (the settings', the tunnel's, the LAN's).
    #[serde(default)]
    pub public_urls: Vec<String>,
    /// Each service's reach from off site.
    #[serde(default)]
    pub services: ServicesReach,
    /// Site media's state.
    #[serde(default)]
    pub site_media: SiteMediaState,
    /// The site's public IPv4 address as a STUN server saw it last (the door's, punched).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub public_ip: Option<String>,
    /// Its public IPv6 address, when the door has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub public_ip_v6: Option<String>,
    /// The door's public address as STUN saw it (`ip:port`): what hole punching offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub punched: Option<String>,
    /// Why the last STUN query failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stun_error: Option<String>,
    /// Carrier-grade NAT is likely (nothing from outside reaches the site: use the tunnel).
    pub cgnat_suspected: bool,
    /// Why it is suspected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cgnat_reason: Option<String>,
    /// The address the router forwards to the door (`ip:port`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mapped: Option<String>,
    /// How the router maps it (`pcp`, `natpmp`, `upnp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mapped_via: Option<String>,
    /// Until when the router's mapping holds (ms since 1970; absent: no end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mapped_until_ms: Option<i64>,
    /// Why the last port mapping failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub portmap_error: Option<String>,
    /// The DDNS updater's state, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ddns: Option<DdnsState>,
    /// The tunnel's state, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tunnel: Option<TunnelState>,
    /// `cloudflared` was found on this machine (`IDN_CLOUDFLARED`, the `PATH`); the tunnel
    /// needs it ("cloudflared not installed" otherwise: the Vesper Launcher installs it).
    pub cloudflared_installed: bool,
    /// The machines linked now (from the LAN, the internet or the tunnel).
    #[serde(default)]
    pub machines: Vec<LinkedMachine>,
}

/// `GET /api/v1/site/remote-access` (any paired PC) and the answer to `PUT` (admins).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccess {
    /// The settings (tokens never: `tokenSet`).
    pub settings: RemoteAccessSettings,
    /// Remote access now.
    pub status: RemoteAccessStatus,
    /// IDN's own STUN servers: what turning hole punching on with none typed uses.
    #[serde(default)]
    pub stun_default: Vec<String>,
    /// In a `PUT`'s answer: the change restarts the site's link (the public addresses or the
    /// router changed), just after this answer; `status` is the link's before the restart.
    /// Linked PCs, apps and machines reconnect within seconds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub restarting: bool,
}
