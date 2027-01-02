//! Remote access and the site's link: the site's Site Manager with IDN's link component, so the
//! site's machines and apps reach it over the link, on the LAN and from off site
//! (`/api/v1/site/remote-access`; `docs/REMOTE-ACCESS-PLAN.md`).
//!
//! - **The link runs whenever the site's Site Manager runs here** (owner: one path everywhere,
//!   LAN included): [`Site::start`] always hands IDN a [`host::LinkComponent`]: the link's HTTP
//!   port ([`SiteConfig::link_http`]: the WebSocket `/idn/link`, what a tunnel points at) and
//!   QUIC ([`SiteConfig::link_quic`], the site's one door from outside). Machines are given the
//!   public addresses, then this server's LAN addresses ([`SiteConfig::lan_hosts`]).
//! - **The Site Manager owns remote access** (IDN's remote access setting, idn-site-manager
//!   §SM.17.2): the forwarded address, STUN for hole punching, the router's port mapping, the
//!   DDNS updater, the Cloudflare Tunnel and site media are IDN's saved setting, read and set
//!   through `host::Handle::remote_access` / `set_remote_access` (each part at once, checked as
//!   a whole; a token left out keeps the one there is) and reported by `host::Handle::reach`.
//!   This module is a thin adapter: it maps Vesper's wire types to IDN's and back, and hands
//!   IDN none of them as start settings (IDN's saved setting wins over those anyway).
//! - **Vesper's own** ([`LINK_FILE`], `<data>/machine/`, no secrets): what IDN takes only as
//!   start settings: the public addresses machines are given and the router to ask by PCP /
//!   NAT-PMP. Changing them starts the site's Site Manager again (`host::Handle` has no way to
//!   change them while it runs): machines and apps reconnect within seconds.
//! - **No tokens here:** the DDNS and tunnel tokens are IDN's (its own private file); answers
//!   say `tokenSet`. The files Vesper kept before (its own copy of the settings and a secrets
//!   file) are deleted at start (beta: no migration).
//! - **PCs join as machines** when their Launcher pairs: the pairing's answer carries an
//!   enrolment token ([`Site::mint_pc_link_token`]) that tags the machine with its PC's row
//!   ([`protocol::LINK_PC_TAG`]); a PC removed has its machine revoked too.
//! - **The site's other machines join the link too** (owner: all machine traffic on the link):
//!   a display box or a Vesper server that is a machine of this site is handed an enrolment
//!   token by this server ([`Site::machine_link_token`]: the Mosaic box API's `POST link`, a
//!   show box's presence answer), tagged [`protocol::LINK_MACHINE_TAG`]`=<its fingerprint>`
//!   with this server's LAN addresses first; a device removed has its link machines revoked
//!   ([`Site::revoke_machine_link`]).
//! - **Link services** this server serves in-process ([`Site::set_link_service`]): the Vesper
//!   API ([`protocol::LINK_API_SERVICE`], machines tagged [`protocol::LINK_PC_TAG`]), its
//!   pairing routes alone ([`protocol::LINK_PAIRING_SERVICE`], machines tagged
//!   [`protocol::LINK_OFFSITE_TAG`]: joined with an off-site join token, not paired yet;
//!   [`crate::offsite`]) and the site's Codex ([`protocol::LINK_CODEX_SERVICE`], machines
//!   tagged [`protocol::LINK_MACHINE_TAG`]).
//! - **The Vesper API over the link:** the link service [`protocol::LINK_API_SERVICE`] (machines
//!   tagged [`protocol::LINK_PC_TAG`] only), a handler the server registers
//!   ([`Site::set_link_api`]) and serves into its HTTP router in-process (no TCP hop).
//!   Registered at every start of the link. Who a request came from is its machine
//!   ([`LinkPeer`]) and a stand-in address of its own
//!   ([`link_peer_address`]), so every per-address limit counts per machine.
//! - **`cloudflared`** isn't bundled: the Vesper Launcher installs it while the Site Manager
//!   runs a tunnel ([`TUNNEL_FILE`], written here whenever the setting is read at a start or
//!   changed). The link component is told where it is (`link::server::Config::cloudflared`,
//!   [`find_cloudflared`], which the status uses too); when it isn't there yet, IDN looks for
//!   it on the `PATH` and in Program Files every minute.

use super::*;
use idn_site_manager::link::ddns;
use idn_site_manager::link::server::{
    self as link_server, DdnsAccess, Service, SiteMedia, StreamHandler, Target, TunnelAccess,
};
use protocol::{
    DdnsProvider, DdnsSettings, DdnsState, LINK_API_SERVICE, LINK_CODEX_SERVICE, LINK_MACHINE_TAG,
    LINK_PC_TAG, LinkedMachine, LinkedVia, OffSiteReach, REMOTE_ACCESS_MAX_QUIC_PUBLIC,
    REMOTE_ACCESS_MAX_URLS, RemoteAccess, RemoteAccessSettings, RemoteAccessStatus, ServicesReach,
    SiteMediaSettings, SiteMediaState, TunnelMode, TunnelSettings, TunnelState,
};
use std::net::{Ipv4Addr, SocketAddr};

/// What runs on the site's link at every start of it ([`Site::set_link_hook`]).
pub type LinkHook = Arc<dyn Fn(&link_server::SiteManager) + Send + Sync>;

/// How long a machine's enrolment token ([`Site::machine_link_token`]) may wait to be used.
pub const MACHINE_LINK_TOKEN_LIFE: Duration = Duration::from_secs(3600);
/// A machine of the site not on the link yet is handed a new token at most this often (the
/// last may still be on its way, or its join failed: a revoked or new site).
pub const MACHINE_LINK_RETRY: Duration = Duration::from_secs(120);
/// A machine found on the link isn't looked for there again for this long
/// ([`Site::machine_link_token`] is asked at every read of a box).
pub const MACHINE_LINK_RECHECK: Duration = Duration::from_secs(60);
/// A device's link machine that hasn't been connected for this long no longer counts as on
/// the link: the device is handed a new token (its Node lost its link state).
pub const MACHINE_LINK_STALE: Duration = Duration::from_secs(600);
/// The tag of a link machine enrolled on a Vesper box's word (its presence report named the
/// Node): the fingerprint of the box that said so. Such a machine is that box's own only: it
/// never stands for the device its [`LINK_MACHINE_TAG`] names to anyone else (a box naming
/// another device's fingerprint gets nothing of that device's).
pub const LINK_BOX_TAG: &str = "vesper-box";

/// Whether live link machine `m` is device `fp`'s, as `said_by` sees it (`None`: this server
/// itself, which handed the device its token over the device's own certificate; `Some(box)`:
/// Vesper box `box`, whose report named `fp`): the machine with that very fingerprint (IDN
/// checked it), or one tagged [`LINK_MACHINE_TAG`]`=<fp>` on the same word ([`LINK_BOX_TAG`])
/// that was connected within [`MACHINE_LINK_STALE`].
fn machine_is(m: &link_server::Machine, fp: &str, said_by: Option<&str>, now_ms: i64) -> bool {
    if m.revoked || m.left {
        return false;
    }
    let its = m.fingerprint == fp
        || (m.tags.get(LINK_MACHINE_TAG).is_some_and(|t| t == fp)
            && m.tags.get(LINK_BOX_TAG).map(String::as_str) == said_by);
    its && (m.online.is_some()
        || now_ms.saturating_sub(m.last_seen_ms.max(m.enrolled_ms))
            < MACHINE_LINK_STALE.as_millis() as i64)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The machine a request came from over the link (a request extension of the Vesper API's
/// link service, [`protocol::LINK_API_SERVICE`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkPeer {
    /// Its fingerprint.
    pub machine: String,
    /// Its name.
    pub name: String,
}

/// A request extension the server's handler of [`protocol::LINK_PAIRING_SERVICE`] sets on each
/// request it lets through: it came over that service, from a machine joined with an off-site
/// join token ([`crate::offsite`]), whose [`LinkPeer`] it carries too. Only in-process code
/// sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaPairingService;

/// How long a PC's enrolment token ([`Site::mint_pc_link_token`]) may wait to be used: its
/// Launcher uses it as soon as it has the pairing's answer.
pub const PC_LINK_TOKEN_LIFE: Duration = Duration::from_secs(3600);

/// The stand-in peer address of a request over the link from machine `fingerprint`: a
/// unique-local IPv6 address whose /64 network is made from the fingerprint (`fd` and its
/// first 7 bytes), so the per-address limits (pairing, passwords; IPv6 counted per /64) count
/// per machine, and it is never loopback (the server machine's own) nor unspecified.
pub fn link_peer_address(fingerprint: &str) -> std::net::IpAddr {
    let mut b = [0u8; 16];
    b[0] = 0xfd;
    let hex = fingerprint.as_bytes();
    for (i, slot) in b[1..8].iter_mut().enumerate() {
        let pair = hex
            .get(2 * i..2 * i + 2)
            .and_then(|p| std::str::from_utf8(p).ok());
        *slot = pair
            .and_then(|p| u8::from_str_radix(p, 16).ok())
            .unwrap_or(0);
    }
    b[15] = 1;
    std::net::IpAddr::V6(std::net::Ipv6Addr::from(b))
}

/// The link addresses of this server on the LAN (`hosts`: its IPv4 addresses): QUIC and the
/// WebSocket for each, where the port is known (a test's port 0 isn't).
pub fn lan_link_urls(hosts: &[String], http: u16, quic: u16) -> Vec<String> {
    let mut out = Vec::new();
    for h in hosts {
        if quic != 0 {
            out.push(format!("idn://{h}:{quic}"));
        }
        if http != 0 {
            out.push(format!("ws://{h}:{http}/idn/link"));
        }
    }
    out
}

/// Vesper's own part of remote access (`<data>/machine/`): the link's start settings IDN has
/// no saved setting for. No secrets.
pub const LINK_FILE: &str = "link-start.json";
/// The Site Manager's tunnel as last read here (`{"mode": "off"|"quick"|"token"}`,
/// `<data>/machine/`): the Vesper Launcher on this machine installs `cloudflared` while it
/// isn't `off`.
pub const TUNNEL_FILE: &str = "remote-access-tunnel.json";
/// Vesper's own copies of remote access from before the Site Manager owned it: deleted at
/// start.
pub const OLD_FILES: [&str; 2] = ["remote-access.json", "remote-access-secrets.json"];

/// What [`LINK_FILE`] holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LinkStart {
    /// The addresses machines are given (before the LAN's).
    #[serde(default)]
    public_urls: Vec<String>,
    /// The router to ask by PCP / NAT-PMP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    portmap_gateway: Option<String>,
}

/// Remote access as this server keeps it.
pub(crate) struct Remote {
    /// Vesper's own part.
    start: LinkStart,
    /// The link component's API key for its `/api/…` (IDN's application API on the link's HTTP
    /// port): random, new at every server start, used by nothing of Vesper's.
    api_key: String,
    /// The handlers of the link services served in-process, by name ([`LINK_API_SERVICE`]
    /// the Vesper API's, [`LINK_CODEX_SERVICE`] the Codex's).
    services: BTreeMap<&'static str, StreamHandler>,
    /// What runs on the link at every start of it, by name ([`Site::set_link_hook`]).
    hooks: BTreeMap<&'static str, LinkHook>,
    /// Each machine of the site (by fingerprint) as last seen here: on the link (`true`) or
    /// handed a link token (`false`), and when.
    machine_tokens: HashMap<(String, Option<String>), (bool, Instant)>,
}

impl Remote {
    /// Loads [`LINK_FILE`] from `machine` (a damaged one is kept aside: no public address),
    /// and deletes [`OLD_FILES`].
    pub(crate) fn load(machine: &Path) -> Remote {
        let old: Vec<&str> = OLD_FILES
            .iter()
            .copied()
            .filter(|f| match std::fs::remove_file(machine.join(f)) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => {
                    tracing::warn!("deleting the old {f}: {e}");
                    false
                }
            })
            .collect();
        if !old.is_empty() {
            tracing::info!(
                files = ?old,
                "remote access: Vesper's own remote access files are deleted: the site's Site Manager keeps remote access now (set it again in Vesper Site Manager > Remote access)"
            );
        }
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("the operating system's random source failed");
        Remote {
            start: read_or_aside(&machine.join(LINK_FILE)),
            api_key: b.iter().map(|x| format!("{x:02x}")).collect(),
            services: BTreeMap::new(),
            hooks: BTreeMap::new(),
            machine_tokens: HashMap::new(),
        }
    }
}

/// A JSON file, or the default when there is none; a damaged one is moved aside.
fn read_or_aside<T: Default + serde::de::DeserializeOwned>(file: &Path) -> T {
    match std::fs::read(file) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(v) => v,
            Err(e) => {
                let aside = vesper_core::fs::keep_aside(file)
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|e| format!("(not moved: {e})"));
                tracing::error!(
                    file = %file.display(),
                    kept = %aside,
                    "the link's start settings are damaged ({e}): no public address until set again"
                );
                T::default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
        Err(e) => {
            tracing::error!("reading {}: {e}", file.display());
            T::default()
        }
    }
}

/// `cloudflared` on this machine: `IDN_CLOUDFLARED` (when it is there), else on the `PATH`,
/// else (Windows) in its installer's folder under Program Files, where the Vesper Launcher
/// puts it too.
pub fn find_cloudflared() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("IDN_CLOUDFLARED").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let exe = if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(d) = std::env::var_os(var) {
                let p = PathBuf::from(d).join("cloudflared").join(exe);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn bad(msg: impl Into<String>) -> ApiError {
    api_err(ErrorCode::BadRequest, msg)
}

/// A request's text field: trimmed, `None` when blank.
fn text(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Checks Vesper's own part of `want` (the public addresses: at most 16 with the tunnel's
/// counting as one; the router's address): what is kept in [`LINK_FILE`].
fn checked_start(want: &RemoteAccessSettings) -> Result<LinkStart, ApiError> {
    let tunnel_on = want.tunnel.mode != TunnelMode::Off;
    let max_urls = REMOTE_ACCESS_MAX_URLS - usize::from(tunnel_on);
    let urls: Vec<String> = want
        .public_urls
        .iter()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .collect();
    if urls.len() > max_urls {
        return Err(bad(format!(
            "at most {max_urls} public addresses{}",
            if tunnel_on {
                " (the tunnel's counts as one)"
            } else {
                ""
            }
        )));
    }
    for (i, u) in urls.iter().enumerate() {
        if let Err(why) = idn_link::transport::check_url(u) {
            return Err(bad(format!(
                "\"{u}\" isn't a link address ({why}): idn://host:29206 or wss://host/idn/link"
            )));
        }
        if urls[..i].contains(u) {
            return Err(bad(format!("\"{u}\" is given twice")));
        }
    }
    let gateway = text(want.portmap_gateway.as_deref());
    if let Some(g) = &gateway
        && g.parse::<Ipv4Addr>().is_err()
    {
        return Err(bad(format!(
            "the router's address \"{g}\" isn't an IPv4 address"
        )));
    }
    Ok(LinkStart {
        public_urls: urls,
        portmap_gateway: gateway,
    })
}

/// Checks the door's forwarded addresses (`quic_public`, the Site Manager's): trimmed, blanks
/// dropped; at most [`REMOTE_ACCESS_MAX_QUIC_PUBLIC`], each `host:port` (a name, an IPv4
/// address or `[IPv6]`) or `*:port` (the Site Manager's own public address as STUN learns it),
/// the port 1–65535, none twice. Their order is kept: machines try them in it.
fn checked_quic_public(want: &[String]) -> Result<Vec<String>, ApiError> {
    let list: Vec<String> = want.iter().filter_map(|a| text(Some(a.as_str()))).collect();
    if list.len() > REMOTE_ACCESS_MAX_QUIC_PUBLIC {
        return Err(bad(format!(
            "at most {REMOTE_ACCESS_MAX_QUIC_PUBLIC} forwarded addresses"
        )));
    }
    for (i, a) in list.iter().enumerate() {
        if let Some(why) = quic_public_problem(a) {
            return Err(bad(format!("the forwarded address \"{a}\" {why}")));
        }
        if list[..i].iter().any(|b| b.eq_ignore_ascii_case(a)) {
            return Err(bad(format!("the forwarded address \"{a}\" is given twice")));
        }
    }
    Ok(list)
}

/// What is wrong with one forwarded address (`None`: nothing).
fn quic_public_problem(a: &str) -> Option<&'static str> {
    const FORMS: &str = "isn't host:port or *:port";
    let Some((host, port)) = a.rsplit_once(':') else {
        return Some(FORMS);
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Some(FORMS);
    }
    if !matches!(port.parse::<u32>(), Ok(1..=65535)) {
        return Some("has a port outside 1–65535");
    }
    let host_ok = if host == "*" {
        true
    } else if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        v6.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        !host.is_empty()
            && host.len() <= 253
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    };
    (!host_ok).then_some(FORMS)
}

/// IDN's name of a DDNS provider (`None`: off).
fn provider_name(p: DdnsProvider) -> Option<&'static str> {
    match p {
        DdnsProvider::Off => None,
        DdnsProvider::Dyndns2 => Some("dyndns2"),
        DdnsProvider::Cloudflare => Some("cloudflare"),
        DdnsProvider::Duckdns => Some("duckdns"),
    }
}

/// IDN's remote access setting from Vesper's request (the tokens as typed: absent or blank
/// keeps the one IDN has).
pub(crate) fn to_idn(s: &RemoteAccessSettings) -> link_server::RemoteAccess {
    let d = &s.ddns;
    let ddns = provider_name(d.provider).map(|provider| DdnsAccess {
        provider: provider.to_string(),
        hosts: d
            .hosts
            .iter()
            .map(|h| h.trim().to_lowercase())
            .filter(|h| !h.is_empty())
            .collect(),
        server: text(d.server.as_deref()),
        user: text(d.user.as_deref()),
        token: text(d.token.as_deref()),
        token_set: false,
        check_s: (d.check_seconds != 0).then_some(u64::from(d.check_seconds)),
        ipv6: d.ipv6,
    });
    let t = &s.tunnel;
    let tunnel = match t.mode {
        TunnelMode::Off => None,
        TunnelMode::Quick => Some(TunnelAccess {
            mode: "quick".into(),
            ..Default::default()
        }),
        TunnelMode::Token => Some(TunnelAccess {
            mode: "token".into(),
            token: text(t.token.as_deref()),
            token_set: false,
            host: text(t.host.as_deref()).map(|h| h.to_lowercase()),
        }),
    };
    let m = &s.site_media;
    link_server::RemoteAccess {
        quic_public: s
            .quic_public
            .iter()
            .filter_map(|x| text(Some(x.as_str())))
            .collect(),
        stun: s
            .stun
            .iter()
            .filter_map(|x| text(Some(x.as_str())))
            .collect(),
        portmap: s.portmap,
        ddns,
        tunnel,
        site_media: SiteMedia {
            on: m.on,
            limit_mbps: m.limit_mbps,
            groups: text(m.groups.as_deref()),
            sound: text(m.sound.as_deref()),
        },
        tokens_error: None,
    }
}

/// Vesper's settings from IDN's setting (`ra`, tokens never in it) and Vesper's own part.
pub(crate) fn from_idn(ra: &link_server::RemoteAccess, start: &LinkStart) -> RemoteAccessSettings {
    let ddns = match &ra.ddns {
        None => DdnsSettings::default(),
        Some(d) => DdnsSettings {
            provider: match d.provider.as_str() {
                "dyndns2" => DdnsProvider::Dyndns2,
                "cloudflare" => DdnsProvider::Cloudflare,
                "duckdns" => DdnsProvider::Duckdns,
                other => {
                    tracing::warn!("remote access: a DDNS provider Vesper doesn't know: {other}");
                    DdnsProvider::Off
                }
            },
            hosts: d.hosts.clone(),
            user: d.user.clone(),
            server: d.server.clone(),
            ipv6: d.ipv6,
            check_seconds: d
                .check_s
                .map_or(0, |c| u32::try_from(c).unwrap_or(u32::MAX)),
            token: None,
            token_set: d.token_set,
        },
    };
    let tunnel = match &ra.tunnel {
        None => TunnelSettings::default(),
        Some(t) => TunnelSettings {
            mode: match t.mode.as_str() {
                "token" => TunnelMode::Token,
                "quick" => TunnelMode::Quick,
                other => {
                    tracing::warn!("remote access: a tunnel mode Vesper doesn't know: {other}");
                    TunnelMode::Off
                }
            },
            host: t.host.clone(),
            token: None,
            token_set: t.token_set,
        },
    };
    let m = &ra.site_media;
    RemoteAccessSettings {
        public_urls: start.public_urls.clone(),
        portmap_gateway: start.portmap_gateway.clone(),
        quic_public: ra.quic_public.clone(),
        stun: ra.stun.clone(),
        portmap: ra.portmap,
        ddns,
        tunnel,
        site_media: SiteMediaSettings {
            on: m.on,
            limit_mbps: m.limit_mbps,
            groups: m.groups.clone(),
            sound: m.sound.clone(),
        },
        revision: None,
    }
}

/// The settings as answered, with their revision.
fn with_revision(mut s: RemoteAccessSettings) -> RemoteAccessSettings {
    s.revision = None;
    s.revision = Some(vesper_core::change::revision(&s));
    s
}

/// IDN's reach of a service.
fn reached(r: link_server::Reached) -> OffSiteReach {
    match r {
        link_server::Reached::Yes => OffSiteReach::Yes,
        link_server::Reached::ViaWebsocket => OffSiteReach::ViaWebsocket,
        // (A way newer than this server: not known to reach it.)
        _ => OffSiteReach::No,
    }
}

/// The status's part from IDN's reach (`host::Handle::reach`).
fn status_of_reach(out: &mut RemoteAccessStatus, reach: &link_server::Reach) {
    let v4 = reach.learned_v4.or(reach.learned.filter(|a| a.is_ipv4()));
    out.public_ip = v4.map(|a| a.ip().to_string());
    out.public_ip_v6 = reach
        .learned
        .filter(|a| a.is_ipv6())
        .map(|a| a.ip().to_string());
    out.punched = v4.or(reach.learned).map(|a| a.to_string());
    out.stun_error = reach.stun_error.clone();
    out.mapped = reach.mapped.clone();
    out.mapped_via = reach
        .mapped
        .as_ref()
        .and(serde_json::to_value(reach.mapped_via).ok())
        .and_then(|v| v.as_str().map(str::to_owned));
    out.mapped_until_ms = reach
        .mapped
        .as_ref()
        .and((reach.mapped_until_ms > 0).then_some(reach.mapped_until_ms));
    out.portmap_error = reach.portmap_error.clone();
    let seen = reach.learned_v4.or(reach.learned).map(|a| a.ip());
    out.cgnat_reason = cgnat_reason(
        reach.mapped.as_deref(),
        seen,
        reach.portmap_error.as_deref(),
    );
    out.cgnat_suspected = out.cgnat_reason.is_some();
    out.services = ServicesReach {
        machine_link: reached(reach.services.machine_link),
        voice: reached(reach.services.voice),
        site_media: reached(reach.services.site_media),
    };
    out.site_media = SiteMediaState {
        on: reach.site_media.on,
        running: reach.site_media.running,
        error: reach.site_media.error.clone(),
    };
}

/// IDN can't read the saved DDNS and tunnel tokens now (`why`): said at what is on and so
/// doesn't run.
fn tokens_unread(status: &mut RemoteAccessStatus, settings: &RemoteAccessSettings, why: &str) {
    let why = format!("its saved token can't be read: {why}");
    if settings.ddns.provider != DdnsProvider::Off {
        let d = status.ddns.get_or_insert_default();
        d.error.get_or_insert_with(|| why.clone());
    }
    if settings.tunnel.mode == TunnelMode::Token {
        let t = status.tunnel.get_or_insert_default();
        t.error.get_or_insert(why);
    }
}

/// How IDN's refusal of a setting answers.
fn idn_refused(e: std::io::Error) -> ApiError {
    use std::io::ErrorKind as K;
    match e.kind() {
        _ if code_of(&e) == Code::Busy => busy(&e.to_string()),
        K::InvalidInput | K::InvalidData => bad(e.to_string()),
        K::NotConnected => api_err(
            ErrorCode::Unavailable,
            format!("the site's link isn't running: {e}"),
        ),
        _ => api_err(ErrorCode::Internal, format!("saving remote access: {e}")),
    }
}

/// How a linked machine's address (`ip:port`) reaches the site.
fn linked_via(transport: &str, address: &str, tunnel_on: bool) -> LinkedVia {
    let ip = address
        .parse::<SocketAddr>()
        .map(|a| a.ip())
        .or_else(|_| address.parse::<IpAddr>());
    let Ok(ip) = ip else {
        return LinkedVia::Internet;
    };
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    if ip.is_loopback() && transport == "websocket" && tunnel_on {
        return LinkedVia::Tunnel;
    }
    let public = match ip {
        IpAddr::V4(v4) => ddns::public_v4(v4),
        IpAddr::V6(v6) => ddns::public_v6(v6),
    };
    if public {
        LinkedVia::Internet
    } else {
        LinkedVia::Lan
    }
}

/// Why carrier-grade NAT is suspected: the router's outside address (`mapped`, `ip:port`)
/// isn't public, or isn't the address the internet sees (STUN's `seen`); or the router said
/// its outside address isn't public.
fn cgnat_reason(
    mapped: Option<&str>,
    seen: Option<IpAddr>,
    portmap_error: Option<&str>,
) -> Option<String> {
    const USE_TUNNEL: &str =
        "nothing from outside reaches the site this way: use the Cloudflare Tunnel";
    if let Some(ip) = mapped
        .and_then(|m| m.parse::<SocketAddr>().ok())
        .map(|a| a.ip())
    {
        if let IpAddr::V4(v4) = ip
            && !ddns::public_v4(v4)
        {
            return Some(format!(
                "the router's outside address {v4} isn't public (carrier-grade NAT): {USE_TUNNEL}"
            ));
        }
        if let Some(seen) = seen
            && seen != ip
        {
            return Some(format!(
                "the router's outside address {ip} isn't the address the internet sees ({seen}): another NAT is in front of it; {USE_TUNNEL}"
            ));
        }
    }
    portmap_error
        .filter(|e| e.contains("public"))
        .map(|e| format!("{e}: {USE_TUNNEL}"))
}

/// Enrolment token `token` with `first` (this server's LAN link addresses) before its own
/// addresses (those already in it move up). The token's proof doesn't cover its addresses.
pub fn lan_first(token: &str, first: &[String]) -> std::io::Result<String> {
    let mut t = idn_link::token::Token::decode(token)?;
    let mut urls: Vec<String> = first.to_vec();
    for u in t.urls.drain(..) {
        if !urls.contains(&u) {
            urls.push(u);
        }
    }
    t.urls = urls;
    Ok(t.encode())
}

/// Why asking a machine of the site over the link failed ([`Site::ask_machine`]).
#[derive(Debug)]
pub enum MachineAskError {
    /// The site's link doesn't run on this server.
    NoLink,
    /// The machine isn't on the site's link (not joined yet: its enrolment still running, an
    /// older build that can't join; or its link machine revoked or gone).
    NotOnLink,
    /// It is on the link, but not connected now.
    NotConnected,
    /// It doesn't offer that service over the link.
    NoService,
    /// Anything else: refused, cut, too long an answer, no answer in time.
    Failed(std::io::Error),
}

impl std::fmt::Display for MachineAskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MachineAskError::NoLink => f.write_str("the site's link isn't running on this server"),
            MachineAskError::NotOnLink => f.write_str("it isn't on the site's link yet"),
            MachineAskError::NotConnected => f.write_str("it isn't connected to the site's link"),
            MachineAskError::NoService => f.write_str("it doesn't offer that over the site's link"),
            MachineAskError::Failed(e) => write!(f, "over the site's link: {e}"),
        }
    }
}

/// One exchange with a machine's link service ([`Site::ask_machine`]).
#[derive(Clone, Copy)]
pub struct MachineAsk<'a> {
    /// The service (`vesper.mosaic`).
    pub service: &'a str,
    /// Both sides are sent in this class (normal for calls, bulk for files).
    pub class: idn_link::stream::Class,
    /// What is written on the stream.
    pub request: &'a [u8],
    /// Whether the answer read so far is whole (else it ends with the stream).
    pub whole: &'a (dyn Fn(&[u8]) -> bool + Sync),
    /// The longest answer taken.
    pub max: usize,
    /// The whole exchange, the stream's opening included, within this.
    pub within: Duration,
}

/// The link service a display of the site with IDN's display library offers its API on (the
/// one IDN's `ANY /api/machines/{fp}/display/…` forwards to).
pub const DISPLAY_SERVICE: &str = "display.api";

/// One request to a display's API ([`Site::ask_display`]).
#[derive(Clone, Copy, Debug)]
pub struct DisplayAsk<'a> {
    /// `GET` or `POST`.
    pub method: &'a str,
    /// Its path (`/api/v1/state`).
    pub path: &'a str,
    /// Its query, without the `?` (empty: none).
    pub query: &'a str,
    /// A site token for that display (IDN's audience `display`).
    pub token: &'a str,
    /// Its JSON body (empty: none).
    pub body: &'a [u8],
    /// The whole exchange within this.
    pub within: Duration,
}

impl DisplayAsk<'_> {
    /// As IDN's link carries it: header names in lower case, the token as the bearer, and on a
    /// change the header the display service takes one with.
    fn head(&self) -> idn_link::http::RequestHead {
        let mut headers: Vec<(String, String)> =
            vec![("authorization".into(), format!("Bearer {}", self.token))];
        if self.method != "GET" {
            headers.push(("content-type".into(), "application/json".into()));
            headers.push((
                idn_web::guard::DISPLAY.header.to_ascii_lowercase(),
                "1".into(),
            ));
        }
        idn_link::http::RequestHead {
            method: self.method.into(),
            path: self.path.into(),
            query: self.query.into(),
            headers,
            peer: String::new(),
        }
    }
}

/// Runs one of the link's async calls from blocking code (a thread of its own, so it works
/// from a runtime's blocking thread and from a plain thread alike).
pub(crate) fn block_on_link<T: Send>(
    fut: impl std::future::Future<Output = std::io::Result<T>> + Send,
) -> std::io::Result<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(fut)
        })
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("the link's call panicked")))
    })
}

impl Site {
    fn remote(&self) -> std::sync::MutexGuard<'_, Remote> {
        lock(&self.remote)
    }

    /// Where this server reaches IDN Voice's administrators' API (VOICE-CLIENT.md §10) and the
    /// key it shows there: the link component's HTTP port on loopback (`http://127.0.0.1:PORT/voice`)
    /// and the link's API key (Voice takes it as the site's program: an administrator named
    /// `api`). `None` while this server runs no Site Manager or its link doesn't serve HTTP.
    pub fn voice_admin(&self) -> Option<(String, String)> {
        let h = self.handle()?;
        let port = h.link_http()?.port();
        let key = self.remote().api_key.clone();
        Some((format!("http://127.0.0.1:{port}/voice"), key))
    }

    /// The link component for [`host::Config::link`]: always (the LAN's PCs link to it too),
    /// with Vesper's start settings only: the public addresses (then the LAN's while there is
    /// room, one kept for a tunnel's) and the router to ask. Everything else that reaches it
    /// from off site is the Site Manager's saved setting.
    pub(super) fn link_component(&self) -> Option<host::LinkComponent> {
        let r = self.remote();
        // IDN gives machines at most 16 addresses, a tunnel's counting as one: one is kept
        // for it (the tunnel is the Site Manager's setting, not known before it starts).
        let room = REMOTE_ACCESS_MAX_URLS - 1;
        let mut public_urls = r.start.public_urls.clone();
        public_urls.truncate(room);
        for u in lan_link_urls(
            &lock(&self.lan_hosts),
            self.cfg.link_http.port(),
            self.cfg.link_quic.port(),
        ) {
            if public_urls.len() < room && !public_urls.contains(&u) {
                public_urls.push(u);
            }
        }
        let defaults = link_server::Config::default();
        let mut link = defaults.link.clone();
        link.services = vec![
            Service {
                name: LINK_API_SERVICE.to_string(),
                target: Target::Handler,
                // The PCs enrolled at their Launcher's pairing.
                tags: vec![LINK_PC_TAG.to_string()],
            },
            Service {
                // A machine joined with an off-site join token, until its Launcher's
                // pairing is approved: the pairing routes only ([`crate::offsite`]).
                name: protocol::LINK_PAIRING_SERVICE.to_string(),
                target: Target::Handler,
                tags: vec![protocol::LINK_OFFSITE_TAG.to_string()],
            },
            Service {
                name: LINK_CODEX_SERVICE.to_string(),
                target: Target::Handler,
                // The site's machines this server enrolled ([`Site::machine_link_token`]).
                tags: vec![LINK_MACHINE_TAG.to_string()],
            },
            Service {
                // The Codex's media library ([`Site::set_link_hook`]): the same machines.
                name: protocol::LINK_LIBRARY_SERVICE.to_string(),
                target: Target::Handler,
                tags: vec![LINK_MACHINE_TAG.to_string()],
            },
        ];
        let server = link_server::Config {
            door: link_server::Door::Own(self.cfg.link_quic),
            listen: link_server::Listen {
                public_urls,
                ..defaults.listen.clone()
            },
            off_site: link_server::OffSite {
                // The Site Manager's saved setting decides these (§SM.2.6): none given here.
                quic_public: Vec::new(),
                stun: Vec::new(),
                portmap: false,
                ddns: None,
                tunnel: None,
                // Where the Launcher installed it (or the admin's `IDN_CLOUDFLARED`), said to
                // the Site Manager itself; `None`: IDN looks on the `PATH` and in Program
                // Files every minute, so a later install needs no restart.
                cloudflared: find_cloudflared(),
                portmap_gateway: r
                    .start
                    .portmap_gateway
                    .as_deref()
                    .and_then(|g| g.parse::<Ipv4Addr>().ok()),
            },
            link,
            ..defaults
        };
        Some(host::LinkComponent {
            http: self.cfg.link_http,
            api_key: r.api_key.clone(),
            server,
        })
    }

    /// An enrolment token (`IDNJ1-…`) for PC `pc` (its row's id) labelled `name` (what it
    /// enrolls as, not its name: its Node is named after the row, [`crate::machine_names`]), handed to its
    /// Launcher with the pairing's keys: the PC joins the site as a machine over the link,
    /// tagged [`LINK_PC_TAG`]`=<pc>` (so it may open [`LINK_API_SERVICE`]), within
    /// [`PC_LINK_TOKEN_LIFE`]. `None` (logged) while the site's link isn't running: the PC
    /// still pairs, and its apps reach the server over HTTP.
    pub fn mint_pc_link_token(&self, pc: &str, name: &str) -> Option<String> {
        let h = self.handle()?;
        let Some(link) = h.link() else {
            tracing::warn!(
                pc,
                "the site's link isn't running: the PC pairs without joining it"
            );
            return None;
        };
        let tags = BTreeMap::from([(LINK_PC_TAG.to_string(), pc.to_string())]);
        match link.mint_token(Some(name.to_string()), tags, PC_LINK_TOKEN_LIFE) {
            Ok((token, _)) => {
                tracing::info!(pc, "an enrolment token for the PC's link is minted");
                // The token's name is the label it enrolls as; the PC's Node is named after
                // its row once it joined ([`crate::machine_names`]).
                self.owe_pc_name(pc);
                Some(token)
            }
            Err(e) => {
                tracing::warn!(pc, "minting the PC's enrolment token for the link: {e}");
                None
            }
        }
    }

    /// Revokes the link machines enrolled for PC `pc` (its row removed): their link closes at
    /// once and is refused from then on.
    pub(crate) fn revoke_pc_link(&self, pc: &str) {
        let Some(h) = self.handle() else { return };
        let Some(link) = h.link() else { return };
        let machines = match link.machines() {
            Ok(ms) => ms,
            Err(e) => {
                tracing::warn!(pc, "the link's machines, to revoke a removed PC's: {e}");
                return;
            }
        };
        for m in machines {
            if !m.revoked && m.tags.get(LINK_PC_TAG).is_some_and(|t| t == pc) {
                // The PC's Launcher joined through its machine's own Node, which is a machine
                // of the site too (a display box, a Vesper box: tagged as one,
                // [`Site::machine_on_link`]): only the PC's part ends. A revoke would put
                // the whole machine out of the site.
                let a_machine = m.tags.contains_key(LINK_MACHINE_TAG);
                if a_machine {
                    let mut tags = m.tags.clone();
                    tags.remove(LINK_PC_TAG);
                    match block_on_link(link.set_tags(&m.fingerprint, tags)) {
                        Ok(()) => {
                            tracing::info!(pc, machine = %m.fingerprint, "a removed PC's tag is taken off its machine (a machine of the site: its link stays)")
                        }
                        Err(e) => {
                            tracing::warn!(pc, machine = %m.fingerprint, "taking a removed PC's tag off its machine: {e}")
                        }
                    }
                    continue;
                }
                match link.revoke(&m.fingerprint) {
                    Ok(()) => {
                        tracing::info!(pc, machine = %m.fingerprint, "a removed PC's link machine is revoked")
                    }
                    Err(e) => {
                        tracing::warn!(pc, machine = %m.fingerprint, "revoking a removed PC's link machine: {e}")
                    }
                }
            }
        }
    }

    /// The Vesper API's handler for streams machines open to [`LINK_API_SERVICE`]: served at
    /// every start of the link from now on (and at once when it runs).
    pub fn set_link_api(&self, handler: StreamHandler) {
        self.set_link_service(LINK_API_SERVICE, handler);
    }

    /// The handler for streams machines open to link service `name` ([`LINK_API_SERVICE`],
    /// [`LINK_CODEX_SERVICE`]; which machines may is [`Site::link_component`]'s): served at
    /// every start of the link from now on (and at once when it runs). Replaces one set before.
    pub fn set_link_service(&self, name: &'static str, handler: StreamHandler) {
        self.remote().services.insert(name, handler);
        if let Some(h) = self.handle() {
            self.serve_link_services(&h);
        }
    }

    /// Drops the link services' handlers (at shutdown: they hold the server's router and
    /// Codex).
    pub(super) fn clear_link_api(&self) {
        let f = std::mem::take(&mut self.remote().services);
        drop(f);
        let h = std::mem::take(&mut self.remote().hooks);
        drop(h);
    }

    /// What runs on the site's link (its Site Manager's link component) at every start of it
    /// from now on, and at once when it runs: the Codex serving its media library there
    /// (`SiteManager::serve_library`, `serve_library_on`), which IDN forgets when the Site
    /// Manager starts again. `None`: no longer (what it set stays until the next start).
    /// Replaces one set before under `name`. Blocking (it runs the hook).
    pub fn set_link_hook(&self, name: &'static str, hook: Option<LinkHook>) {
        match hook {
            Some(f) => {
                self.remote().hooks.insert(name, f.clone());
                if let Some(link) = self.handle().as_ref().and_then(|h| h.link()) {
                    f(link);
                }
            }
            None => {
                self.remote().hooks.remove(name);
            }
        }
    }

    /// Runs every hook set with [`Site::set_link_hook`] on the running link: at each start of
    /// the Site Manager, once its handle is stored (so a hook set during the start, which found
    /// no handle to run on, is run here; one set after it runs itself).
    pub(super) fn run_link_hooks(&self) {
        let Some(h) = self.handle() else { return };
        let Some(link) = h.link() else { return };
        let hooks: Vec<LinkHook> = self.remote().hooks.values().cloned().collect();
        for f in hooks {
            f(link);
        }
    }

    /// The handler set with [`Site::set_link_api`].
    pub fn link_api(&self) -> Option<StreamHandler> {
        self.remote().services.get(LINK_API_SERVICE).cloned()
    }

    /// Registers the link services' handlers with a running link.
    pub(super) fn serve_link_api(&self, h: &host::Handle) {
        self.serve_link_services(h);
    }

    fn serve_link_services(&self, h: &host::Handle) {
        let Some(link) = h.link() else { return };
        let services: Vec<(&'static str, StreamHandler)> = self
            .remote()
            .services
            .iter()
            .map(|(n, f)| (*n, f.clone()))
            .collect();
        for (name, f) in services {
            // Bulk for the Codex (documents and media pieces), normal for the API. This is only
            // the default: IDN sends the server's side of each stream in the class its opener
            // asked for (`SiteManager::serve_streams`), so one registration is enough. A PC's
            // proxy opens the API's live sockets realtime and its file transfers bulk
            // (`vesper_link_client::class`): their answers go back in the same class.
            let class = if name == LINK_CODEX_SERVICE {
                idn_link::stream::Class::Bulk
            } else {
                idn_link::stream::Class::Normal
            };
            if let Err(e) = link.serve_streams(name, class, move |s| f(s)) {
                tracing::warn!("remote access: {name} isn't offered over the link: {e}");
            }
        }
    }

    /// Whether machine `fp` (a device of the site) is on the site's link as `said_by` sees it
    /// (`None`: this server; `Some(box)`: the Vesper box whose report named it): a live link
    /// machine with that fingerprint, or one tagged [`LINK_MACHINE_TAG`]`=<fp>` on the same
    /// word ([`LINK_BOX_TAG`]) and connected within [`MACHINE_LINK_STALE`]. A machine on the
    /// link under its own fingerprint but without the tag (one that joined on the LAN and
    /// linked by itself) is tagged here. `None`: the site's link doesn't run here (or its
    /// machines can't be read). Blocking.
    pub fn machine_on_link(&self, fp: &str, said_by: Option<&str>) -> Option<bool> {
        let h = self.handle()?;
        let link = h.link()?;
        let machines = match link.machines() {
            Ok(ms) => ms,
            Err(e) => {
                tracing::warn!(machine = fp, "the link's machines: {e}");
                return None;
            }
        };
        let now = now_ms();
        let Some(m) = machines
            .iter()
            .filter(|m| machine_is(m, fp, said_by, now))
            .max_by_key(|m| m.fingerprint == fp)
        else {
            return Some(false);
        };
        if m.fingerprint != fp || m.tags.get(LINK_MACHINE_TAG).is_some_and(|t| t == fp) {
            return Some(true);
        }
        let mut tags = m.tags.clone();
        tags.insert(LINK_MACHINE_TAG.to_string(), fp.to_string());
        match block_on_link(link.set_tags(fp, tags)) {
            Ok(()) => {
                tracing::info!(machine = fp, "a machine of the site on the link is tagged");
                Some(true)
            }
            Err(e) => {
                tracing::warn!(
                    machine = fp,
                    "tagging a machine of the site on the link: {e}"
                );
                Some(false)
            }
        }
    }

    /// An enrolment token (`IDNJ1-…`) for machine `fp` of the site (a display box, a Vesper
    /// server that is a machine of this site), named `name`, tagged
    /// [`LINK_MACHINE_TAG`]`=<fp>`, with this server's LAN link addresses first (a machine on
    /// site links straight to it): its Node joins the site's link with it
    /// (`LinkHandle::enrol`). `None` (nothing to do) while the link doesn't run here, for a
    /// fingerprint that isn't a live device of the site, for a machine already on the link
    /// ([`Site::machine_on_link`]; looked at again after [`MACHINE_LINK_RECHECK`]), and within
    /// [`MACHINE_LINK_RETRY`] of the last token handed to it. `said_by`: the Vesper box whose
    /// (authenticated) report named `fp` as its machine's Node, `None` when this server hands
    /// the token to the device itself; a token given on a box's word is tagged
    /// [`LINK_BOX_TAG`]`=<box>` too, and counts (already linked, the retry time) for that box
    /// alone. Blocking.
    pub fn machine_link_token(
        &self,
        fp: &str,
        name: &str,
        said_by: Option<&str>,
    ) -> Option<String> {
        let key = (fp.to_string(), said_by.map(str::to_string));
        {
            let mut r = self.remote();
            r.machine_tokens
                .retain(|_, (_, at)| at.elapsed() < MACHINE_LINK_TOKEN_LIFE);
            let wait = |linked: bool| {
                if linked {
                    MACHINE_LINK_RECHECK
                } else {
                    MACHINE_LINK_RETRY
                }
            };
            if r.machine_tokens
                .get(&key)
                .is_some_and(|(linked, at)| at.elapsed() < wait(*linked))
            {
                return None;
            }
        }
        let member = self.devices().iter().any(|d| {
            d.fingerprint == fp && !d.built_in && d.health != protocol::DeviceHealth::Removed
        });
        if !member {
            return None;
        }
        if self.machine_on_link(fp, said_by)? {
            self.remote()
                .machine_tokens
                .insert(key, (true, Instant::now()));
            return None;
        }
        self.remote()
            .machine_tokens
            .insert(key, (false, Instant::now()));
        let h = self.handle()?;
        let link = h.link()?;
        let mut tags = BTreeMap::from([(LINK_MACHINE_TAG.to_string(), fp.to_string())]);
        if let Some(b) = said_by {
            tags.insert(LINK_BOX_TAG.to_string(), b.to_string());
        }
        let token = match link.mint_token(Some(name.to_string()), tags, MACHINE_LINK_TOKEN_LIFE) {
            Ok((token, _)) => token,
            Err(e) => {
                tracing::warn!(
                    machine = fp,
                    "minting a machine's enrolment token for the link: {e}"
                );
                return None;
            }
        };
        let lan = lan_link_urls(
            &lock(&self.lan_hosts),
            self.cfg.link_http.port(),
            self.cfg.link_quic.port(),
        );
        let token = lan_first(&token, &lan).unwrap_or(token);
        tracing::info!(
            machine = fp,
            "an enrolment token for the machine's link is minted"
        );
        Some(token)
    }

    /// The link machine of device `fp` for this server's own calls to it: the live machine
    /// with that fingerprint, or one this server enrolled for it (tagged
    /// [`LINK_MACHINE_TAG`]`=<fp>`, never one enrolled on a Vesper box's word,
    /// [`LINK_BOX_TAG`]), a connected one first ([`Site::machine_on_link`] counts the same
    /// ones).
    fn link_machine_of(
        link: &link_server::SiteManager,
        fp: &str,
    ) -> Result<String, MachineAskError> {
        let machines = link.machines().map_err(MachineAskError::Failed)?;
        let now = now_ms();
        let m = machines
            .iter()
            .filter(|m| machine_is(m, fp, None, now))
            .max_by_key(|m| (m.online.is_some(), m.fingerprint == fp))
            .ok_or(MachineAskError::NotOnLink)?;
        if m.online.is_none() {
            return Err(MachineAskError::NotConnected);
        }
        // Found by its own fingerprint and not tagged yet (it linked by itself, or through a
        // PC's token): tagged as a machine of the site, so removing a PC on it never revokes
        // the machine ([`Site::revoke_pc_link`]).
        if m.fingerprint == fp && !m.tags.contains_key(LINK_MACHINE_TAG) {
            let mut tags = m.tags.clone();
            tags.insert(LINK_MACHINE_TAG.to_string(), fp.to_string());
            if let Err(e) = block_on_link(link.set_tags(fp, tags)) {
                tracing::warn!(
                    machine = fp,
                    "tagging a machine of the site on the link: {e}"
                );
            }
        }
        Ok(m.fingerprint.clone())
    }

    /// One exchange with a link service of device `fp` (a machine of the site on its link,
    /// [`Site::machine_link_token`]), as [`MachineAsk`] says: a stream opened through the
    /// site's Site Manager (`SiteManager::open_stream`, both sides sent in its class), the
    /// request written, then the answer read until it is whole or the machine ends the
    /// stream. Blocking (a thread of its own for the link's calls).
    pub fn ask_machine(&self, fp: &str, ask: MachineAsk<'_>) -> Result<Vec<u8>, MachineAskError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let MachineAsk {
            service,
            class,
            request,
            whole,
            max,
            within,
        } = ask;
        self.on_stream(
            |link| Self::link_machine_of(link, fp),
            service,
            class,
            within,
            |mut s| async move {
                s.write_all(request).await?;
                s.flush().await?;
                let mut raw = Vec::new();
                let mut buf = vec![0u8; 64 << 10];
                loop {
                    let n = s.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > max {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "the answer is too long",
                        ));
                    }
                    if whole(&raw) {
                        break;
                    }
                }
                Ok(raw)
            },
        )
    }

    /// One request to the display API of device `fp`, a display of the site with IDN's
    /// display library (an Android display), over its own link ([`DISPLAY_SERVICE`], IDN's
    /// `idn_link::http`): its answer's status and body. Only the link machine with that very
    /// fingerprint (the library has one key for both); it isn't tagged as a machine of the
    /// site's here, so asking gives it nothing. Blocking, as [`Site::ask_machine`].
    pub fn ask_display(
        &self,
        fp: &str,
        ask: DisplayAsk<'_>,
    ) -> Result<(u16, Vec<u8>), MachineAskError> {
        let head = ask.head();
        self.on_stream(
            |link| {
                let machines = link.machines().map_err(MachineAskError::Failed)?;
                let m = machines
                    .iter()
                    .find(|m| m.fingerprint == fp && !m.revoked && !m.left)
                    .ok_or(MachineAskError::NotOnLink)?;
                if m.online.is_none() {
                    return Err(MachineAskError::NotConnected);
                }
                Ok(m.fingerprint.clone())
            },
            DISPLAY_SERVICE,
            idn_link::stream::Class::Normal,
            ask.within,
            |mut s| async move {
                let (answer, body) = idn_link::http::ask(&mut s, &head, ask.body).await?;
                Ok((answer.status, body))
            },
        )
    }

    /// Opens link service `service` of the link machine `find` names and runs `talk` on the
    /// stream, all within `within`. Blocking.
    fn on_stream<T: Send, F>(
        &self,
        find: impl FnOnce(&link_server::SiteManager) -> Result<String, MachineAskError>,
        service: &str,
        class: idn_link::stream::Class,
        within: Duration,
        talk: impl FnOnce(std::pin::Pin<Box<idn_link::stream::LinkStream>>) -> F + Send,
    ) -> Result<T, MachineAskError>
    where
        F: std::future::Future<Output = std::io::Result<T>> + Send,
    {
        // A stop of the Site Manager ends the call at once (it holds the running one).
        let stops = self.stops.0.load(Ordering::SeqCst);
        let h = self.handle().ok_or(MachineAskError::NoLink)?;
        let link = h.link().ok_or(MachineAskError::NoLink)?;
        let on = find(link)?;
        let opened = AtomicBool::new(false);
        let r = block_on_link(async {
            let stopped = self.stops.1.notified();
            tokio::pin!(stopped);
            stopped.as_mut().enable();
            let stopping = || {
                std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    "the site's link is stopping",
                )
            };
            if self.stops.0.load(Ordering::SeqCst) != stops {
                return Err(stopping());
            }
            let exchange = async {
                let s = Box::pin(link.open_stream(&on, service, class).await?);
                opened.store(true, Ordering::Relaxed);
                talk(s).await
            };
            tokio::select! {
                r = tokio::time::timeout(within, exchange) => r.unwrap_or_else(|_| {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "no answer in time",
                    ))
                }),
                _ = &mut stopped => Err(stopping()),
            }
        });
        r.map_err(|e| {
            // The kinds `open_stream` gives its refusals; the same kinds later are the
            // stream's own.
            if opened.load(Ordering::Relaxed) {
                return MachineAskError::Failed(e);
            }
            match e.kind() {
                std::io::ErrorKind::NotConnected => MachineAskError::NotConnected,
                std::io::ErrorKind::NotFound => MachineAskError::NoService,
                _ => MachineAskError::Failed(e),
            }
        })
    }

    /// Revokes the link machines of device `fp` (removed from the site): those tagged
    /// [`LINK_MACHINE_TAG`]`=<fp>`, the one with that fingerprint, and those enrolled on its
    /// word ([`LINK_BOX_TAG`]`=<fp>`). Their link closes at once
    /// and is refused from then on. Blocking.
    pub(crate) fn revoke_machine_link(&self, fp: &str) {
        self.remote()
            .machine_tokens
            .retain(|(f, by), _| f != fp && by.as_deref() != Some(fp));
        let Some(h) = self.handle() else { return };
        let Some(link) = h.link() else { return };
        let machines = match link.machines() {
            Ok(ms) => ms,
            Err(e) => {
                tracing::warn!(
                    machine = fp,
                    "the link's machines, to revoke a removed device's: {e}"
                );
                return;
            }
        };
        for m in machines {
            let of_it = m.fingerprint == fp
                || m.tags.get(LINK_MACHINE_TAG).is_some_and(|t| t == fp)
                || m.tags.get(LINK_BOX_TAG).is_some_and(|t| t == fp);
            if m.revoked || !of_it {
                continue;
            }
            match link.revoke(&m.fingerprint) {
                Ok(()) => {
                    tracing::info!(device = fp, machine = %m.fingerprint, "a removed device's link machine is revoked")
                }
                Err(e) => {
                    tracing::warn!(device = fp, machine = %m.fingerprint, "revoking a removed device's link machine: {e}")
                }
            }
        }
    }

    /// The running Site Manager with its link component, for remote access; else the answer
    /// the site's other "not running" paths give.
    fn remote_handle(&self) -> Result<(Arc<host::Handle>, link_server::RemoteAccess), ApiError> {
        let Some(h) = self.handle() else {
            if self.enrolled_elsewhere() {
                return Err(api_err(
                    ErrorCode::Unavailable,
                    "this server is a machine of another server's site: that site's server has its remote access",
                ));
            }
            return Err(not_running());
        };
        let Some(ra) = h.remote_access() else {
            return Err(api_err(
                ErrorCode::Unavailable,
                format!(
                    "the site's link isn't running{}",
                    h.link_error().map(|e| format!(": {e}")).unwrap_or_default()
                ),
            ));
        };
        Ok((h, ra))
    }

    /// Writes [`TUNNEL_FILE`] for the Launcher from the Site Manager's setting (`ra`).
    fn note_tunnel(&self, ra: &link_server::RemoteAccess) {
        let mode = ra.tunnel.as_ref().map_or("off", |t| t.mode.as_str());
        let machine = self.file.parent().unwrap_or(Path::new("."));
        let b = json!({ "mode": mode }).to_string();
        if let Err(e) = write_atomic(&machine.join(TUNNEL_FILE), b.as_bytes()) {
            tracing::warn!("remote access: writing {TUNNEL_FILE} for the Launcher: {e}");
        }
    }

    /// At every start of the Site Manager: the tunnel noted for the Launcher.
    pub(super) fn link_started(&self, h: &host::Handle) {
        if let Some(ra) = h.remote_access() {
            self.note_tunnel(&ra);
        }
    }

    /// `GET /api/v1/site/remote-access` (any paired PC: Oriel shows it read-only to those who
    /// may not change it; tokens are never in it). `503` while the site's Site Manager (or its
    /// link) doesn't run here: the Site Manager holds the setting.
    pub fn remote_access(&self, actor: &Actor) -> Result<RemoteAccess, ApiError> {
        self.require_viewer(actor)?;
        let (h, ra) = self.remote_handle()?;
        Ok(self.remote_access_of(&h, &ra))
    }

    fn remote_access_of(&self, h: &host::Handle, ra: &link_server::RemoteAccess) -> RemoteAccess {
        let settings = with_revision(from_idn(ra, &self.remote().start));
        let mut status = self.link_status(h);
        if let Some(e) = &ra.tokens_error {
            tokens_unread(&mut status, &settings, e);
        }
        RemoteAccess {
            settings,
            status,
            stun_default: link_server::Config::default().off_site.stun,
            restarting: false,
        }
    }

    /// `PUT /api/v1/site/remote-access` (admins; `If-Match`): the whole setting. The Site
    /// Manager's part is set at once (checked by IDN first: nothing changes when a part is
    /// wrong; a token left out keeps the one there is); Vesper's own part is saved, and when
    /// it changed the answer says `restarting` and the Site Manager starts again with it once
    /// the answer is out ([`Site::restart_link`]).
    pub fn put_remote_access(
        &self,
        actor: &Actor,
        want: RemoteAccessSettings,
        if_match: Option<String>,
    ) -> Result<RemoteAccess, (ApiError, Option<Box<RemoteAccess>>)> {
        let set_or_kept = |t: &Option<String>| match text(t.as_deref()) {
            Some(_) => "set",
            None => "kept",
        };
        let detail = json!({
            "publicUrls": want.public_urls,
            "portmap": want.portmap,
            "quicPublic": want.quic_public,
            "stun": want.stun.len(),
            "ddns": want.ddns.provider,
            "ddnsToken": set_or_kept(&want.ddns.token),
            "tunnel": want.tunnel.mode,
            "tunnelToken": set_or_kept(&want.tunnel.token),
            "siteMedia": want.site_media.on,
        });
        let fail = |e: ApiError, cur: Option<Box<RemoteAccess>>| {
            self.audit(actor, "remoteAccess", &detail, Some(&e.message));
            Err((e, cur))
        };
        if let Err(e) = self.require(actor, Role::Admin) {
            return fail(e, None);
        }
        let (h, ra) = match self.remote_handle() {
            Ok(v) => v,
            Err(e) => return fail(e, None),
        };
        // One change at a time: the revision checked and the setting applied under the lock.
        let restart = {
            let mut r = self.remote();
            let current = with_revision(from_idn(&ra, &r.start));
            if let Some(m) = if_match.as_deref().filter(|m| *m != "*")
                && Some(m) != current.revision.as_deref()
            {
                drop(r);
                return fail(
                    api_err(
                        ErrorCode::Conflict,
                        "the remote access settings were changed by another operator; reload them or overwrite",
                    ),
                    Some(Box::new(self.remote_access_of(&h, &ra))),
                );
            }
            let start = match checked_start(&want).and_then(|s| {
                checked_quic_public(&want.quic_public)?;
                Ok(s)
            }) {
                Ok(s) => s,
                Err(e) => {
                    drop(r);
                    return fail(e, None);
                }
            };
            if let Err(e) = h.set_remote_access(to_idn(&want)) {
                drop(r);
                return fail(idn_refused(e), None);
            }
            if start != r.start {
                let machine = self.file.parent().unwrap_or(Path::new("."));
                let saved = serde_json::to_vec_pretty(&start)
                    .map_err(std::io::Error::other)
                    .and_then(|b| write_atomic(&machine.join(LINK_FILE), &b));
                if let Err(e) = saved {
                    drop(r);
                    return fail(
                        api_err(
                            ErrorCode::Internal,
                            format!(
                                "the Site Manager's remote access is set; saving the public addresses: {e}"
                            ),
                        ),
                        None,
                    );
                }
                r.start = start;
                true
            } else {
                false
            }
        };
        self.audit(actor, "remoteAccess", &detail, None);
        // Answered first: the Site Manager starts again with the new start settings only after
        // ([`Site::restart_link`], which the route runs once the answer is out), since the
        // answer may itself travel over the link it restarts. Until then, the status is the
        // link's before the restart; `restarting` says it is coming.
        self.changed([SitePart::RemoteAccess, SitePart::Status]);
        let ra = h.remote_access().unwrap_or(ra);
        self.note_tunnel(&ra);
        let mut out = self.remote_access_of(&h, &ra);
        out.restarting = restart;
        Ok(out)
    }

    /// This server's LAN addresses are `now` (none: not known, nothing changes). Linked machines
    /// are given them from the next start of the Site Manager on. When none of those given
    /// before is left (the router gave the machine another address), whoever linked there has
    /// lost the link anyway: the Site Manager starts again at once, so that nobody is sent to
    /// the old address any more. An address more (a VPN) interrupts nobody. Blocking.
    pub fn lan_hosts_now(&self, now: Vec<String>) {
        {
            let mut given = lock(&self.lan_hosts);
            if now.is_empty() || *given == now {
                return;
            }
            let moved = !given.is_empty() && !given.iter().any(|g| now.contains(g));
            tracing::info!(
                "this server's network address is now {} (was {})",
                now.join(", "),
                given.join(", ")
            );
            *given = now;
            if !moved {
                return;
            }
        }
        self.restart_link();
    }

    /// After a `PUT` whose answer said `restarting`: the Site Manager starts again with the
    /// link's new start settings (the public addresses, the router to ask; its saved remote
    /// access stays as set). Nothing when the server is closing or its Site Manager no longer
    /// runs (stopped meanwhile: it takes them at its next start). Blocking.
    pub fn restart_link(&self) {
        let _l = lock(&self.membership_lock);
        if self.closing.load(Ordering::SeqCst) || self.handle().is_none() {
            return;
        }
        tracing::info!(
            "the addresses machines are given changed: the site's Site Manager starts again"
        );
        // Its link component may fail to come up on a start that succeeds (its port not free
        // yet): tried a few times, then left as the status says (`error`).
        for attempt in 0..4 {
            self.stop();
            // Turned off meanwhile (the settings don't take this lock): it stays off.
            if self.closing.load(Ordering::SeqCst) || !lock(&self.state).stored.enabled {
                break;
            }
            if let Err(e) = self.start() {
                // Tried again by the site's tick ([`SiteConfig::start_retry`]).
                tracing::warn!("the site's Site Manager did not start again: {e}");
                break;
            }
            match self
                .handle()
                .and_then(|h| h.link_error().map(str::to_owned))
            {
                Some(e) if attempt < 3 => {
                    tracing::warn!(
                        "the site's link did not start: {e}; the Site Manager starts again"
                    );
                    std::thread::sleep(Duration::from_secs(2));
                }
                _ => break,
            }
        }
        if let Some(ra) = self.handle().and_then(|h| h.remote_access()) {
            self.note_tunnel(&ra);
        }
        self.changed([SitePart::RemoteAccess, SitePart::Status]);
    }

    /// The link component now.
    fn link_status(&self, h: &host::Handle) -> RemoteAccessStatus {
        let mut out = RemoteAccessStatus {
            cloudflared_installed: find_cloudflared().is_some(),
            ..Default::default()
        };
        out.error = h.link_error().map(str::to_owned);
        out.http_port = h.link_http().map(|a| a.port());
        let Some(link) = h.link() else {
            return out;
        };
        out.running = true;
        out.public_urls = link.public_urls();
        if let Some(reach) = h.reach() {
            status_of_reach(&mut out, &reach);
        }
        out.ddns = link.ddns().map(|d| DdnsState {
            provider: d.provider,
            hosts: d.hosts,
            address: d.address,
            address_v6: d.address_v6,
            updated_ms: d.updated_ms,
            checked_ms: d.checked_ms,
            error: d.error,
        });
        out.tunnel = link.tunnel().map(|t| TunnelState {
            mode: t.mode,
            address: t.address,
            connected: t.connected,
            restarts: t.restarts,
            error: t.error,
        });
        let tunnel_on = out.tunnel.is_some();
        // Each machine by its Node's name, as the site lists it (a link record's name may be
        // the label its token enrolled it as).
        let names: HashMap<String, String> = h
            .device_health()
            .into_iter()
            .filter(|d| !d.name.trim().is_empty())
            .map(|d| (d.fingerprint, d.name))
            .collect();
        match link.machines() {
            Ok(ms) => {
                out.machines = ms
                    .into_iter()
                    .filter(|m| !m.revoked && !m.left)
                    .filter_map(|m| {
                        let on = m.online?;
                        Some(LinkedMachine {
                            via: linked_via(&on.transport, &on.address, tunnel_on),
                            name: names.get(&m.fingerprint).cloned().unwrap_or(m.name),
                            fingerprint: m.fingerprint,
                            transport: on.transport,
                            address: on.address,
                            quic_via: on.quic_via,
                            quic_error: on.quic_error,
                            rtt_ms: on.rtt_ms,
                        })
                    })
                    .collect();
            }
            Err(e) => tracing::debug!("remote access: the link's machines: {e}"),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request to a display carries its token, and a change the header the display service
    /// takes one with; header names in lower case, as IDN's link has them.
    #[test]
    fn a_displays_request_has_its_token_and_a_changes_header() {
        let ask = |method| DisplayAsk {
            method,
            path: "/api/v1/state",
            query: "",
            token: "a-token",
            body: &[],
            within: Duration::from_secs(1),
        };
        let has = |h: &idn_link::http::RequestHead, k: &str, v: &str| {
            h.headers.iter().any(|(n, x)| n == k && x == v)
        };
        let get = ask("GET").head();
        assert_eq!(
            (get.method.as_str(), get.path.as_str()),
            ("GET", "/api/v1/state")
        );
        assert!(has(&get, "authorization", "Bearer a-token"));
        assert!(!has(&get, "x-idn-display", "1"));
        let post = ask("POST").head();
        assert!(has(&post, "authorization", "Bearer a-token"));
        assert!(has(&post, "x-idn-display", "1"));
    }

    fn link_machine(fp: &str, tags: &[(&str, &str)], seen_ago: Duration) -> link_server::Machine {
        let at = now_ms() - seen_ago.as_millis() as i64;
        link_server::Machine {
            fingerprint: fp.into(),
            name: "M".into(),
            topic: String::new(),
            tags: tags
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            enrolled_ms: at,
            last_seen_ms: at,
            version: String::new(),
            carrier: String::new(),
            revoked: false,
            left: false,
            online: None,
        }
    }

    /// Whose a link machine is: its own fingerprint's, or the device its tag names on the same
    /// word only; a record not connected for long counts for nobody (a new token follows).
    #[test]
    fn a_link_machine_counts_only_for_whoever_it_was_enrolled_by() {
        let now = now_ms();
        let recent = Duration::from_secs(5);
        let own = link_machine("fp-box", &[], recent);
        assert!(machine_is(&own, "fp-box", None, now));
        assert!(machine_is(&own, "fp-box", Some("fp-vesper"), now));
        let by_server = link_machine("fp-node", &[(LINK_MACHINE_TAG, "fp-box")], recent);
        assert!(machine_is(&by_server, "fp-box", None, now));
        assert!(!machine_is(&by_server, "fp-box", Some("fp-vesper"), now));
        let by_word = link_machine(
            "fp-node",
            &[(LINK_MACHINE_TAG, "fp-box"), (LINK_BOX_TAG, "fp-vesper")],
            recent,
        );
        assert!(
            !machine_is(&by_word, "fp-box", None, now),
            "never the device itself"
        );
        assert!(machine_is(&by_word, "fp-box", Some("fp-vesper"), now));
        assert!(!machine_is(&by_word, "fp-box", Some("fp-other"), now));
        let stale = link_machine("fp-box", &[], MACHINE_LINK_STALE + recent);
        assert!(
            !machine_is(&stale, "fp-box", None, now),
            "long gone: a new token"
        );
        let mut revoked = link_machine("fp-box", &[], recent);
        revoked.revoked = true;
        assert!(!machine_is(&revoked, "fp-box", None, now));
    }

    fn every_part() -> RemoteAccessSettings {
        RemoteAccessSettings {
            public_urls: vec![" idn://site.example.org:29206 ".into()],
            portmap_gateway: Some("192.168.50.1".into()),
            quic_public: vec![
                " site.example.org:29206 ".into(),
                "  ".into(),
                "*:29206".into(),
            ],
            stun: vec!["stun.example.org:3478".into(), "  ".into()],
            portmap: true,
            ddns: DdnsSettings {
                provider: DdnsProvider::Dyndns2,
                hosts: vec!["Site.Example.org".into()],
                user: Some("user".into()),
                server: Some("dyn.example.org".into()),
                ipv6: true,
                check_seconds: 600,
                token: Some("ddns-secret".into()),
                token_set: true,
            },
            tunnel: TunnelSettings {
                mode: TunnelMode::Token,
                host: Some("Link.Example.org".into()),
                token: Some("tunnel-secret".into()),
                token_set: true,
            },
            site_media: SiteMediaSettings {
                on: true,
                limit_mbps: Some(20),
                groups: Some("public".into()),
                sound: Some("opus".into()),
            },
            revision: Some("ignored".into()),
        }
    }

    #[test]
    fn vesper_settings_map_to_idns() {
        let idn = to_idn(&every_part());
        assert_eq!(
            idn.quic_public,
            vec!["site.example.org:29206".to_string(), "*:29206".to_string()],
            "trimmed, blanks out, in order"
        );
        assert_eq!(idn.stun, vec!["stun.example.org:3478".to_string()]);
        assert!(idn.portmap);
        let d = idn.ddns.as_ref().unwrap();
        assert_eq!(d.provider, "dyndns2");
        assert_eq!(d.hosts, vec!["site.example.org".to_string()]);
        assert_eq!(d.server.as_deref(), Some("dyn.example.org"));
        assert_eq!(d.user.as_deref(), Some("user"));
        assert_eq!(d.token.as_deref(), Some("ddns-secret"));
        assert_eq!(d.check_s, Some(600));
        assert!(d.ipv6 && !d.token_set, "tokenSet is an answer only");
        let t = idn.tunnel.as_ref().unwrap();
        assert_eq!(t.mode, "token");
        assert_eq!(t.host.as_deref(), Some("link.example.org"));
        assert_eq!(t.token.as_deref(), Some("tunnel-secret"));
        assert!(idn.site_media.on);
        assert_eq!(idn.site_media.limit_mbps, Some(20));
        assert_eq!(idn.site_media.sound.as_deref(), Some("opus"));

        // Off is IDN's `None`; the default check interval its `None`; a quick tunnel has no
        // token or name.
        let mut s = every_part();
        s.ddns.provider = DdnsProvider::Off;
        s.tunnel.mode = TunnelMode::Quick;
        let idn = to_idn(&s);
        assert!(idn.ddns.is_none());
        let t = idn.tunnel.unwrap();
        assert_eq!((t.mode.as_str(), t.host, t.token), ("quick", None, None));
        let mut s = every_part();
        s.ddns.check_seconds = 0;
        s.tunnel.mode = TunnelMode::Off;
        s.quic_public = vec!["  ".into()];
        let idn = to_idn(&s);
        assert_eq!(idn.ddns.unwrap().check_s, None);
        assert!(idn.tunnel.is_none());
        assert!(idn.quic_public.is_empty(), "blank: none");
    }

    #[test]
    fn a_token_left_out_is_left_out_for_idn_to_keep() {
        let mut s = every_part();
        s.ddns.token = None;
        s.tunnel.token = Some("   ".into());
        let idn = to_idn(&s);
        assert_eq!(idn.ddns.unwrap().token, None, "absent: IDN keeps its token");
        assert_eq!(idn.tunnel.unwrap().token, None, "blank: the same");
    }

    #[test]
    fn forwarded_addresses_are_checked_in_order() {
        let list = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            checked_quic_public(&list(&[
                " site.example.org:29206 ",
                "",
                "*:40000",
                "203.0.113.5:29206",
                "[2001:db8::1]:29206",
            ]))
            .unwrap(),
            list(&[
                "site.example.org:29206",
                "*:40000",
                "203.0.113.5:29206",
                "[2001:db8::1]:29206"
            ]),
            "trimmed, blanks out, the order kept"
        );
        assert!(checked_quic_public(&[]).unwrap().is_empty());
        let err = |v: &[&str]| checked_quic_public(&list(v)).unwrap_err().message;
        assert!(err(&["site.example.org"]).contains("isn't host:port or *:port"));
        assert!(err(&["site.example.org:"]).contains("isn't host:port"));
        assert!(err(&[":29206"]).contains("isn't host:port"));
        assert!(err(&["site example.org:29206"]).contains("isn't host:port"));
        assert!(err(&["[not-v6]:29206"]).contains("isn't host:port"));
        assert!(err(&["*:0"]).contains("outside 1–65535"));
        assert!(err(&["site.example.org:65536"]).contains("outside 1–65535"));
        assert!(err(&["site.example.org:29206", "Site.Example.org:29206"]).contains("given twice"));
        let nine: Vec<String> = (1..=9).map(|i| format!("*:{}", 40000 + i)).collect();
        assert!(
            checked_quic_public(&nine)
                .unwrap_err()
                .message
                .contains("at most 8")
        );
        assert_eq!(checked_quic_public(&nine[..8]).unwrap().len(), 8);
    }

    #[test]
    fn what_cant_be_read_now_is_said() {
        let e = idn_refused(Code::Busy.io("the settings can't be read"));
        assert_eq!(e.code, ErrorCode::Unavailable, "{}", e.message);
        assert!(e.message.ends_with("Try again in a moment."));

        let mut on = RemoteAccessSettings::default();
        let mut st = RemoteAccessStatus::default();
        tokens_unread(&mut st, &on, "a disk error");
        assert_eq!(st, RemoteAccessStatus::default(), "nothing is on");
        on.ddns.provider = DdnsProvider::Duckdns;
        on.tunnel.mode = TunnelMode::Token;
        tokens_unread(&mut st, &on, "a disk error");
        let said = Some("its saved token can't be read: a disk error".to_string());
        assert_eq!(st.ddns.unwrap().error, said);
        assert_eq!(st.tunnel.unwrap().error, said);
    }

    #[test]
    fn idns_setting_maps_back_without_tokens() {
        let start = LinkStart {
            public_urls: vec!["wss://link.example.org/idn/link".into()],
            portmap_gateway: Some("192.168.50.1".into()),
        };
        let idn = link_server::RemoteAccess {
            quic_public: vec!["site.example.org:29206".into(), "*:40000".into()],
            stun: vec!["stun.example.org:3478".into()],
            portmap: true,
            ddns: Some(DdnsAccess {
                provider: "duckdns".into(),
                hosts: vec!["site-a.duckdns.org".into()],
                token: None,
                token_set: true,
                check_s: Some(900),
                ipv6: false,
                ..Default::default()
            }),
            tunnel: Some(TunnelAccess {
                mode: "quick".into(),
                ..Default::default()
            }),
            site_media: SiteMedia {
                on: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let s = from_idn(&idn, &start);
        assert_eq!(s.public_urls, start.public_urls, "Vesper's own part");
        assert_eq!(s.portmap_gateway.as_deref(), Some("192.168.50.1"));
        assert_eq!(
            s.quic_public,
            vec!["site.example.org:29206".to_string(), "*:40000".to_string()]
        );
        assert_eq!(s.stun, vec!["stun.example.org:3478".to_string()]);
        assert!(s.portmap);
        assert_eq!(s.ddns.provider, DdnsProvider::Duckdns);
        assert_eq!(s.ddns.check_seconds, 900);
        assert!(s.ddns.token_set && s.ddns.token.is_none());
        assert_eq!(s.tunnel.mode, TunnelMode::Quick);
        assert!(!s.tunnel.token_set);
        assert!(s.site_media.on);
        // Nothing set: everything off.
        let s = from_idn(&link_server::RemoteAccess::default(), &LinkStart::default());
        assert_eq!(s, RemoteAccessSettings::default());
        // There and back: the same setting (tokens aside).
        let mut want = every_part();
        want.ddns.token = None;
        want.tunnel.token = None;
        let back = from_idn(&to_idn(&want), &checked_start(&want).unwrap());
        assert_eq!(back.ddns.hosts, vec!["site.example.org".to_string()]);
        assert_eq!(back.tunnel.host.as_deref(), Some("link.example.org"));
        assert_eq!(
            back.public_urls,
            vec!["idn://site.example.org:29206".to_string()]
        );
        assert_eq!(back.site_media, want.site_media);
    }

    #[test]
    fn vesper_s_own_part_is_checked() {
        let mut s = RemoteAccessSettings {
            public_urls: vec![
                " idn://site.example.org:29206 ".into(),
                "wss://site.example.org/idn/link".into(),
            ],
            ..Default::default()
        };
        let got = checked_start(&s).unwrap();
        assert_eq!(got.public_urls[0], "idn://site.example.org:29206");
        s.public_urls.push("https://site.example.org".into());
        assert!(checked_start(&s).is_err(), "not a link address");
        let mut s = RemoteAccessSettings {
            public_urls: (0..17)
                .map(|i| format!("idn://h{i}.example.org:29206"))
                .collect(),
            ..Default::default()
        };
        assert!(checked_start(&s).is_err(), "at most 16");
        s.public_urls.pop();
        assert!(checked_start(&s).is_ok());
        s.tunnel.mode = TunnelMode::Quick;
        assert!(checked_start(&s).is_err(), "the tunnel's counts as one");
        let s = RemoteAccessSettings {
            portmap_gateway: Some("router".into()),
            ..Default::default()
        };
        assert!(checked_start(&s).is_err());
        let s = RemoteAccessSettings {
            public_urls: vec!["idn://a.example.org:29206".into(); 2],
            ..Default::default()
        };
        assert!(checked_start(&s).is_err(), "twice");
    }

    #[test]
    fn the_old_files_are_deleted_at_start() {
        let dir =
            std::env::temp_dir().join(format!("vesper-remote-old-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("remote-access.json"), br#"{"enabled":true}"#).unwrap();
        std::fs::write(
            dir.join("remote-access-secrets.json"),
            br#"{"ddnsToken":"old-secret"}"#,
        )
        .unwrap();
        let r = Remote::load(&dir);
        assert_eq!(r.start, LinkStart::default());
        for f in OLD_FILES {
            assert!(!dir.join(f).exists(), "{f} deleted");
        }
        // Vesper's own part is read from its own file.
        std::fs::write(
            dir.join(LINK_FILE),
            br#"{"publicUrls":["idn://site.example.org:29206"]}"#,
        )
        .unwrap();
        let r = Remote::load(&dir);
        assert_eq!(
            r.start.public_urls,
            vec!["idn://site.example.org:29206".to_string()]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn idn_refusals_answer() {
        use std::io::{Error, ErrorKind};
        assert_eq!(
            idn_refused(Error::new(ErrorKind::InvalidInput, "no token")).code,
            ErrorCode::BadRequest
        );
        assert_eq!(
            idn_refused(Error::new(ErrorKind::NotConnected, "no link")).code,
            ErrorCode::Unavailable
        );
        assert_eq!(
            idn_refused(Error::other("disk full")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn the_status_from_idns_reach() {
        let mut reach = link_server::Reach::default();
        reach.learned_v4 = Some("8.8.4.4:40000".parse().unwrap());
        reach.mapped = Some("8.8.4.4:29206".into());
        reach.services = link_server::Services {
            machine_link: link_server::Reached::Yes,
            voice: link_server::Reached::ViaWebsocket,
            site_media: link_server::Reached::No,
        };
        reach.site_media = link_server::SiteMediaReach {
            on: true,
            running: false,
            error: Some("no idn-codec here".into()),
        };
        let mut out = RemoteAccessStatus::default();
        status_of_reach(&mut out, &reach);
        assert_eq!(out.public_ip.as_deref(), Some("8.8.4.4"));
        assert_eq!(out.punched.as_deref(), Some("8.8.4.4:40000"));
        assert_eq!(out.mapped.as_deref(), Some("8.8.4.4:29206"));
        assert_eq!(out.mapped_until_ms, None, "0: no end");
        assert!(!out.cgnat_suspected);
        assert_eq!(out.services.machine_link, OffSiteReach::Yes);
        assert_eq!(out.services.voice, OffSiteReach::ViaWebsocket);
        assert_eq!(out.services.site_media, OffSiteReach::No);
        assert!(out.site_media.on && !out.site_media.running);
        assert_eq!(out.site_media.error.as_deref(), Some("no idn-codec here"));
    }

    #[test]
    fn link_peers_have_an_address_of_their_own() {
        let a = "0123456789abcdef".repeat(4);
        let b = "0123456789abcdff".repeat(4);
        let ip_a = link_peer_address(&a);
        assert_eq!(ip_a.to_string(), "fd01:2345:6789:abcd::1");
        assert!(!ip_a.is_loopback() && !ip_a.is_unspecified());
        // Machines differing within the first 7 bytes: different /64 networks.
        assert_ne!(link_peer_address("ff".repeat(32).as_str()), ip_a);
        // Beyond them: the same (a collision needs 56 equal bits).
        assert_eq!(link_peer_address(&b), ip_a);
        // Not hex: zeros, never a panic.
        assert_eq!(link_peer_address("zz").to_string(), "fd00::1");
    }

    #[test]
    fn lan_link_addresses() {
        let hosts = vec!["192.168.1.10".to_string()];
        assert_eq!(
            lan_link_urls(&hosts, 8080, 29206),
            vec![
                "idn://192.168.1.10:29206".to_string(),
                "ws://192.168.1.10:8080/idn/link".to_string()
            ]
        );
        assert!(
            lan_link_urls(&hosts, 0, 0).is_empty(),
            "a test's ports: none"
        );
    }

    #[test]
    fn a_machines_token_has_the_lan_first() {
        let t = idn_link::token::Token::new(
            &"cd".repeat(32),
            vec![
                "idn://site.example.org:29206".into(),
                "idn://192.168.1.10:29206".into(),
            ],
        )
        .unwrap();
        let lan = lan_link_urls(&["192.168.1.10".to_string()], 8080, 29206);
        let out = lan_first(&t.encode(), &lan).unwrap();
        let back = idn_link::token::Token::decode(&out).unwrap();
        assert_eq!(
            back.urls,
            [
                "idn://192.168.1.10:29206",
                "ws://192.168.1.10:8080/idn/link",
                "idn://site.example.org:29206"
            ],
            "the LAN's first, none twice"
        );
        assert_eq!(back.secret, t.secret, "the same token otherwise");
        assert!(lan_first("not a token", &lan).is_err());
    }

    #[test]
    fn where_machines_link_from() {
        assert_eq!(
            linked_via("quic", "192.168.1.20:5000", false),
            LinkedVia::Lan
        );
        assert_eq!(
            linked_via("quic", "203.0.113.9:5000", false),
            LinkedVia::Lan,
            "documentation addresses aren't public"
        );
        assert_eq!(
            linked_via("quic", "8.8.4.4:5000", false),
            LinkedVia::Internet
        );
        assert_eq!(
            linked_via("websocket", "127.0.0.1:41000", true),
            LinkedVia::Tunnel
        );
        assert_eq!(
            linked_via("websocket", "127.0.0.1:41000", false),
            LinkedVia::Lan
        );
    }

    #[test]
    fn carrier_grade_nat() {
        let ip = |s: &str| Some(s.parse::<IpAddr>().unwrap());
        assert!(cgnat_reason(Some("100.64.3.4:29206"), None, None).is_some());
        assert!(cgnat_reason(Some("8.8.4.4:29206"), ip("8.8.4.4"), None).is_none());
        assert!(cgnat_reason(Some("8.8.4.4:29206"), ip("1.1.1.1"), None).is_some());
        assert!(cgnat_reason(None, ip("1.1.1.1"), None).is_none());
    }
}
