//! The site (`/api/v1/site/...`): the IDN Site Manager that runs as a module of one Vesper
//! server per site (the *designated* server; on by default, so a standalone install is a
//! one-machine site of its own).
//!
//! - **Joining.** One join mode per site ([`JoinMode`]). Machines join by typing a 6-digit
//!   join code issued here (single use, 10 minutes, burned after 5 wrong tries), or by asking
//!   and being approved by an operator who compares the 6-digit code both screens show (it is
//!   derived from both machines' keys).
//! - **Devices** with their health ([`DeviceHealth`]); identify, restart, logs; Remove (revoke).
//! - **Access** ([`crate::AccessSetup`], [`crate::site_access`]): who may do the site's admin
//!   actions, from the PC's role, an unlock with the admin password, or a signed-in user.
//! - **Users and roles** (`admin`, `operator`, `viewer`) shared with the site's other tools, a
//!   sign-in per session ([`SiteSession`]), and site-signed **tokens** for the IDN engines
//!   ([`IssueToken`]).
//! - **Audit** of every change: who, from where ([`SiteAuditEntry`]).
//! - **Events** ([`SiteEvent`]) on the WebSocket (`siteEvent`), and `siteChanged` when a part
//!   of the site's state changed (refetch it).
//!
//! Join modes, roles and event names are IDN's identifiers and keep IDN's spelling
//! (`code_or_approval`, `join_code_wrong`): the same words the site's other tools use.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The port every site's discovery server listens on: IDN's standard port. A Vesper site's
/// never moves, so machines join a site by its server's host alone ([`site_discovery_address`]).
pub const SITE_DISCOVERY_PORT: u16 = 5959;

/// The discovery address (`host:5959`, `[v6]:5959`) of a site's server typed for joining: its
/// host name or IP address alone. A port (`host:port`, `[v6]:port`) is refused with a plain
/// message: the site's discovery server is always on [`SITE_DISCOVERY_PORT`].
pub fn site_discovery_address(typed: &str) -> Result<String, String> {
    let s = typed.trim();
    let port_given = || {
        Err(format!(
            "give the site server's host name or IP address alone, without a port (\"{s}\"): \
             a site's discovery server is always on port {SITE_DISCOVERY_PORT}"
        ))
    };
    if s.is_empty() {
        return Err("the site server's host name or IP address is missing".into());
    }
    if s.contains("://") || s.contains('/') {
        return Err(format!(
            "give the site server's host name or IP address alone (\"{s}\"), not a web address"
        ));
    }
    if let Some(rest) = s.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((v6, "")) if v6.parse::<std::net::Ipv6Addr>().is_ok() => {
                Ok(format!("[{v6}]:{SITE_DISCOVERY_PORT}"))
            }
            Some((v6, _)) if v6.parse::<std::net::Ipv6Addr>().is_ok() => port_given(),
            _ => Err(format!("\"{s}\" isn't an IP address")),
        };
    }
    if s.parse::<std::net::Ipv6Addr>().is_ok() {
        return Ok(format!("[{s}]:{SITE_DISCOVERY_PORT}"));
    }
    if s.contains(':') {
        return port_given();
    }
    if s.chars().any(char::is_whitespace) {
        return Err(format!("\"{s}\" isn't a host name or IP address"));
    }
    Ok(format!("{s}:{SITE_DISCOVERY_PORT}"))
}

/// The message of the `409` a server in another server's site answers a PC leaving through
/// it (`DELETE /api/v1/updates/launchers/{machineId}`): it names the site's server, `server`
/// being its discovery address as the membership keeps it (`host:5959`, `[v6]:5959`,
/// [`site_discovery_address`]). The Launcher reads it back with [`leave_elsewhere_host`].
pub fn leave_elsewhere_message(server: &str) -> String {
    format!(
        "this server isn't the site's server: leave through the site's server (the machine at \
         {server}), or an admin removes this PC in Vesper Site Manager ▸ Devices there"
    )
}

/// A `409 siteRunHere` in plain words: the site's server runs on this machine, so there is no
/// other server's site to leave, and what to do instead (Vesper Site Manager ▸ Security's "Join that site",
/// once the site's other machines are gone). The same sentence everywhere: the server's answer
/// to `POST /api/v1/site/leave`, the Launcher's refusal to leave (its window, `vesper-launcher
/// leave`), and Oriel's `siteRunHereText` (`apps/oriel/src/lib/state/siteRunHere.ts`, which
/// must say exactly this).
pub fn site_run_here_message(site: &crate::ErrorSite) -> String {
    format!(
        "{} runs the site “{}” itself, so there is no other server's site to leave. To make it \
         part of another server's site, use “Join that site” under This server on Vesper Site Manager ▸ \
         Security (this site's other machines leave or are removed first).",
        site.server_name, site.site_name
    )
}

/// The host of the site's server a [`leave_elsewhere_message`] names: without its port, IPv6
/// without brackets (`192.0.2.10:5959` → `192.0.2.10`, `[2001:db8::1]:5959` →
/// `2001:db8::1`). `None` when the message names none, or something that isn't a host.
pub fn leave_elsewhere_host(message: &str) -> Option<String> {
    let rest = message.split_once("(the machine at ")?.1;
    let named = rest.split_once(')')?.0.trim();
    let host = if let Some(v6) = named.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        if !(after.is_empty() || after.strip_prefix(':')?.parse::<u16>().is_ok()) {
            return None;
        }
        h
    } else if named.matches(':').count() > 1 {
        named // IPv6 without brackets: no port
    } else {
        match named.split_once(':') {
            Some((h, p)) => {
                p.parse::<u16>().ok()?;
                h
            }
            None => named,
        }
    };
    let bad = host.is_empty()
        || host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '[' | ']' | '?' | '#' | '\\'))
        || (host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err());
    (!bad).then(|| host.to_string())
}

/// How machines join the site (the site option `join.mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum JoinMode {
    /// A machine asks; an operator compares the code both screens show and approves.
    Approval,
    /// A machine that types a join code joins at once; one without a code waits for approval.
    #[default]
    CodeOrApproval,
    /// A machine must type a join code, then still waits for approval.
    CodeAndApproval,
}

impl JoinMode {
    /// IDN's value (`approval`, `code_or_approval`, `code_and_approval`).
    pub fn as_str(self) -> &'static str {
        match self {
            JoinMode::Approval => "approval",
            JoinMode::CodeOrApproval => "code_or_approval",
            JoinMode::CodeAndApproval => "code_and_approval",
        }
    }
}

/// A user's role on the site. Ordered: each may do what the ones before it may.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SiteRole {
    /// Watches: status, devices, the audit; `read` tokens.
    Viewer,
    /// Watches and operates: identify, logs; `control`, `bus:<bus>` and `iem:<mix>` tokens.
    Operator,
    /// Everything: joins, devices, users, settings.
    Admin,
}

/// `GET /api/v1/site`: the site as this server runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteStatus {
    /// The site's name ("the church's site name"): what the Launcher's site search lists and
    /// this server advertises over mDNS (TXT `site`) while it runs its own site. An IDN site
    /// has no name of its own (IDN's site search shows the Site Manager host's name), so it is
    /// Vesper's, kept with this server's site settings. Until set (`PUT /api/v1/site/name`),
    /// this server's name (the machine's host name unless renamed).
    #[serde(default)]
    pub name: String,
    /// The name was set (`false`: [`SiteStatus::name`] is the default, the server's name).
    #[serde(default)]
    pub name_set: bool,
    /// This server is the site's designated Site Manager (stored setting).
    pub enabled: bool,
    /// The Site Manager module is running.
    pub running: bool,
    /// Why it isn't running although enabled (a port in use, a folder not writable, turned off
    /// on the command line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Why the running Site Manager serves no API, e.g. its port taken by
    /// another program; no other port is tried. Its discovery server and the site's authority
    /// run, but what needs the API (pairing a client, API keys, changes run as a user) answers
    /// errors. Only while running; gone at the next start with the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_error: Option<String>,
    /// The site settings (`site.json`) were damaged at start: this server started with access
    /// `users` and counts the site as set up, and a PC nobody signed in on only reads until an
    /// admin sets the access again (`PUT /api/v1/site/settings`, from the server machine or
    /// signed in as an admin), which clears it.
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settings_damaged: bool,
    /// The access is `users` and the site has no admin user (its users' file was damaged, or
    /// the last one was removed on another tool): paired PCs only read until an admin user is
    /// added on the server machine.
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_admin_user: bool,
    /// How machines join.
    pub join_mode: JoinMode,
    /// The approval window is open: machines without a code may ask now.
    pub pairing_open: bool,
    /// The site's id (16 hex digits of its CA fingerprint), while running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_id: Option<String>,
    /// The site CA's SHA-256 fingerprint (64 hex digits), while running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ca_fingerprint: Option<String>,
    /// The discovery server's port while running: always IDN's standard 5959
    /// ([`SITE_DISCOVERY_PORT`]; machines join by this server's host alone). Only a test
    /// server's may differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub discovery_port: Option<u16>,
    /// The Site Manager's own HTTPS API port, while running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_port: Option<u16>,
    /// SHA-256 of that API's certificate (to compare with what a browser shows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_certificate_sha256: Option<String>,
    /// Who this client acts as on the site.
    pub you: SiteSession,
    /// The settings' revision (`If-Match` for `PUT /api/v1/site/settings`).
    pub revision: String,
    /// This server's membership of another Vesper server's site (`state: none` while it runs
    /// its own).
    pub membership: SiteMembership,
    /// The machine's IDN Node as this server has it: hosted in the server, a client of one
    /// already running on the machine, or none (with the reason).
    #[serde(default)]
    pub idn_node: IdnNodeStatus,
    /// Whether the site is set up, and who holds its setup until it is.
    #[serde(default)]
    pub setup: crate::SiteSetupState,
}

/// How this server has the machine's IDN Node (`SiteStatus.idnNode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IdnNodeMode {
    /// Running in the server's own process (no separate IDN Node program).
    Hosted,
    /// Another IDN Node already runs on this machine (one installed by hand, or an earlier
    /// Launcher's): the server is its client.
    Client,
    /// None: `reason` says why.
    #[default]
    Unavailable,
}

/// This server's IDN Node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnNodeStatus {
    /// Hosted, a client, or none.
    pub mode: IdnNodeMode,
    /// Why there is none (`unavailable`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
    /// Hosting is turned off on this server (`--idn-node client-only`): it only uses a Node
    /// that already runs.
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub client_only: bool,
    /// The Node's fingerprint (the machine's identity in the site), once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// This machine's address as its site sees it (hosted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_address: Option<String>,
    /// The hosted Node's site membership: `none`, `pending`, `enrolled`, … (IDN's states).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_state: Option<String>,
    /// The site clock is usable here (master, or a locked slave), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub clock_locked: Option<bool>,
    /// Why this server stopped opening the site's approval window for its own Node (it runs
    /// the site, and the Node didn't ask to join in several windows): shown as a problem until
    /// the Node gets in or its status changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admission_problem: Option<String>,
    /// The sites the hosted Node remembers (one active; IDN keeps a machine's membership of
    /// several sites). Empty: none, or not hosted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<IdnSite>>")]
    pub sites: Vec<IdnSite>,
    /// The hosted Node's latest site switch, revocation or "too many sites".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_notice: Option<IdnSiteNotice>,
}

/// A site a machine's IDN Node remembers (IDN's remembered sites: one active, the others kept
/// to switch back to without asking the site again).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnSite {
    /// Its name as announced (else its Site Manager's host name).
    pub name: String,
    /// Its id (16 hex digits of its CA fingerprint); absent while the machine waits to join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    /// Its server (Discovery Server) as set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[ts(optional, as = "Option<String>")]
    pub server: String,
    /// Active now.
    #[serde(default)]
    pub active: bool,
    /// Found on the network at the last look.
    #[serde(default)]
    pub found: bool,
    /// It approved this machine (false while waiting to join).
    #[serde(default)]
    pub joined: bool,
    /// It refused this machine's certificate: only forgetting it is left.
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub revoked: bool,
    /// It locked this machine (while active, switching away is refused).
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// What a machine's IDN Node did with its sites ([`IdnSiteNotice`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IdnSiteNoticeKind {
    /// It switched its active site.
    #[default]
    Switched,
    /// A remembered site refused its certificate.
    Revoked,
    /// It was asked to join more sites than it remembers.
    TooMany,
    /// A notice of a newer box this version doesn't know (its `text` says what).
    #[serde(other)]
    Unknown,
}

/// A machine's IDN Node's latest site notice: a switch (by itself, or by hand), a revocation,
/// too many sites.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnSiteNotice {
    /// What happened.
    pub kind: IdnSiteNoticeKind,
    /// The site switched to, or the one that revoked the machine (its name, else its id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site: Option<String>,
    /// The site switched from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub from: Option<String>,
    /// The Node switched by itself (the active site out of reach, one other found).
    #[ts(optional, as = "Option<bool>")]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// The most sites it remembers (`tooMany`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max: Option<u32>,
    /// The Node's words.
    #[serde(default)]
    pub text: String,
    /// When (Unix seconds).
    #[serde(default)]
    pub at: u64,
}

/// `POST /api/v1/site/join` (admins): join another Vesper server's site as one of its
/// machines. This server's own Site Manager stops once it is in (one Site Manager per
/// site), and starts again when it leaves (`POST /api/v1/site/leave`). Refused (`409`)
/// while this server's own site still has other machines: remove or move them first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JoinSite {
    /// The site server's host name or IP address, alone: its discovery server is always on
    /// port 5959 ([`SITE_DISCOVERY_PORT`]; a port given is refused). Leave it out to type a code
    /// into a join already under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<String>,
    /// A join code from that site's server (`"482 913"` or `"482913"`): joins at once where the
    /// site's join mode allows it. Without one, the machine asks and waits for approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<String>,
}

/// Where this server stands with another server's site (IDN's trust states).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MembershipState {
    /// Not joining another site: this server runs its own.
    #[default]
    None,
    /// Contacting the site's server.
    Starting,
    /// The address answers, but isn't a site's server.
    NoSite,
    /// The site's approval window is closed: open it there. Asks again by itself.
    WaitingForWindow,
    /// Waiting for an operator to approve; `code` is the comparison code both sides show.
    WaitingForApproval,
    /// The site needs a join code typed here (`POST /api/v1/site/join {code}`).
    CodeNeeded,
    /// The code was right; waiting for approval.
    CodeAccepted,
    /// The code was wrong (`triesLeft`).
    WrongCode,
    /// The code expired, was used or burned: ask the site for a new one.
    CodeExpired,
    /// In the site.
    Enrolled,
    /// The site denied this server.
    Denied,
    /// The site removed this server.
    Removed,
    /// Something went wrong (`error`); retried.
    Error,
}

/// `GET /api/v1/site/membership` (also `SiteStatus.membership`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteMembership {
    /// Where it stands.
    pub state: MembershipState,
    /// The site server's discovery address, while joining or in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<String>,
    /// The site's id, once in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_id: Option<String>,
    /// This server's fingerprint as the site lists it, while joining or in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// The comparison code (`waitingForApproval`), shown `"482 913"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<String>,
    /// The site's server is reachable now (`enrolled`; not needed to keep working).
    #[serde(default)]
    pub connected: bool,
    /// Wrong-code tries left (`wrongCode`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tries_left: Option<u32>,
    /// What went wrong (`error`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `GET/PUT /api/v1/site/settings` (admins; `PUT` takes `If-Match`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteSettings {
    /// This server runs its own site's Site Manager. Every server is in a site: it is on
    /// unless the server has joined another server's site (`POST /api/v1/site/join`), and it
    /// can't be turned off otherwise, nor on while the server is in another site (`409`).
    pub enabled: bool,
    /// How machines join (applies while running).
    pub join_mode: JoinMode,
    /// Who may do admin actions. `operatorPcs` needs the admin password set
    /// (`PUT /api/v1/site/admin-password`); `users` needs an admin user. A change ends every
    /// unlock and sign-in.
    pub access: crate::AccessSetup,
    /// The admin password is set (responses only; ignored in requests).
    #[serde(default)]
    pub admin_password_set: bool,
    /// The settings' revision (responses only; ignored in requests).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revision: Option<String>,
}

/// Who a request acts as on the site (`GET/DELETE /api/v1/site/session`; the answer to a
/// sign-in or an unlock). See README, "Site access and pairing".
///
/// The server machine itself acts as `admin` whatever the [`crate::AccessSetup`]. A paired PC:
/// - `open`: `admin`.
/// - `operatorPcs`: its own role; `admin` in a session unlocked with the admin password.
/// - `users`: view only (`viewer`) until someone signs in in this session; then the user's
///   own role (the PC's role doesn't apply in `users`).
///
/// A **session** is one Oriel window or browser tab: `POST /api/v1/site/unlock` and
/// `POST /api/v1/site/session` answer its token (`session`, once), which the client sends with
/// its key on every request as the header [`crate::SESSION_HEADER`]. It ends on lock or
/// sign-out, after 30 minutes idle (for an unlock: without an admin action), when the server
/// restarts, or when the PC is removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteSession {
    /// The site's access setup.
    pub access: crate::AccessSetup,
    /// The user acted as (`admin`: the site's built-in administrator; none: not acting as a
    /// user).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user: Option<String>,
    /// The effective role (none: the status and lists only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<SiteRole>,
    /// The signed-in user's own role (`users`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user_role: Option<SiteRole>,
    /// The PC the request comes from (none: the server machine, or a server of the site that
    /// isn't the site's server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pc: Option<crate::SessionPc>,
    /// This session is signed in as `user` (`users`).
    pub signed_in: bool,
    /// This session is unlocked with the admin password (`operatorPcs`).
    #[serde(default)]
    pub unlocked: bool,
    /// Seconds until an unlocked session locks again unless it does an admin action (each one
    /// starts the time again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unlock_seconds_left: Option<u64>,
    /// The session's token: only in the answer to an unlock or a sign-in. Send it as
    /// [`crate::SESSION_HEADER`] with the PC's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<String>,
}

/// `POST /api/v1/site/session`: sign a session of this PC in as a site user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteSignIn {
    /// User name.
    pub user: String,
    /// Password.
    pub password: String,
}

/// `PUT /api/v1/site/name`: the site's name ([`SiteStatus::name`]), and the answer. 1 to
/// [`SITE_NAME_MAX`] characters once trimmed, no control characters. Admins; also the server
/// machine itself without a key while the name was never set, even when the server doesn't
/// trust its machine (`--no-trust-localhost`): the Launcher names a new site during its
/// first-run setup. Audited.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteName {
    /// The name.
    pub name: String,
}

/// The longest site name, in characters.
pub const SITE_NAME_MAX: usize = 60;

/// A machine asking to join (`GET /api/v1/site/join-requests`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequestInfo {
    /// The request's id (for approve / deny).
    pub id: u64,
    /// The name the machine gives (not proof of anything: compare the code).
    pub name: String,
    /// `app`, `output` or `input`.
    pub kind: String,
    /// The machine's key fingerprint (64 hex digits).
    pub fingerprint: String,
    /// The comparison code as shown, `"482 913"`: the machine shows the same one. Absent for a
    /// machine that typed a valid join code (`byCode`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<String>,
    /// Where it asked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// It typed a valid join code (`code_and_approval`): approve by name and address.
    pub by_code: bool,
    /// When it asked (RFC 3339).
    pub asked_at: String,
}

/// `POST /api/v1/site/join-requests/{id}/approve` (optional body).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ApproveJoin {
    /// The machine's name in the site, instead of the one it asked with: its certificate is
    /// issued under it (the device list shows it), and a machine with an IDN Node is named so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

/// `POST /api/v1/site/pairing` (optional body): open the approval window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenPairing {
    /// How long, 10 to 3600 seconds (default 600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seconds: Option<u64>,
}

/// A join code (`GET/POST /api/v1/site/join-code`, `GET /api/v1/site/join-codes`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JoinCodeInfo {
    /// The code's id.
    pub id: u64,
    /// The code as shown, `"482 913"`: while this server holds it (codes issued through this
    /// API, until used, expired or burned). Codes issued elsewhere are listed without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<String>,
    /// When it expires (RFC 3339).
    pub expires_at: String,
    /// Seconds until then.
    pub expires_in_seconds: u64,
    /// Wrong tries left before it is burned.
    pub tries_left: u32,
    /// Who issued it.
    pub issuer: String,
}

/// A machine's health in the device list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DeviceHealth {
    /// Connected, nothing wrong.
    Online,
    /// Connected, but something is wrong (`reason`, `problems`).
    NeedsAttention,
    /// Not connected (`lastSeen`).
    Offline,
    /// Services restarting (`restarting`), or asked to restart one and not back yet.
    Restarting,
    /// An update is running on it (`updating`).
    Updating,
    /// Removed from the site (revoked): its joins are refused until allowed again.
    Removed,
}

/// Something that needs attention on a machine (as its IDN Node and the Site Manager see it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProblem {
    /// Which problem it is, on its device: the same while it goes on, another one once it is
    /// worse ([`crate::problem_key`], [`crate::name_problems`]).
    pub key: String,
    /// IDN's name for it (`clock_unlocked`, `version_mismatch`, `service_failed`, …).
    pub problem: String,
    /// How much it matters.
    pub level: SiteEventLevel,
    /// Words for people.
    pub text: String,
    /// Everything else it carries.
    #[ts(type = "unknown")]
    pub fields: serde_json::Value,
}

/// One of a machine's services, as its IDN Node last reported it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceService {
    /// Its id: what `RestartDevice.service` takes.
    pub id: String,
    /// Its name for people (`Display`, `Switcher`, …).
    pub name: String,
    /// IDN's word for its state: `running`, `starting`, `restarting`, `failed`, `off`,
    /// `unset` (not set up yet), `unsupported` (not on this machine) or `no_session` (runs in
    /// a log-in session, and none is there); empty when not reported. Show an unknown one as
    /// it is.
    pub state: String,
}

/// What machine a device is (G9), as its IDN Node last reported it: CPU, GPUs, system, start
/// and memory. Absent from a device whose Node doesn't report it (an older Node, a device
/// without a Node); what the machine's system doesn't say is left out. An idle Node reports
/// every 30 s, so `memoryFree` can be up to 30 s old (`reportedAt`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteDeviceMachine {
    /// The CPU's model name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cpu: Option<String>,
    /// Logical CPUs (hardware threads).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cpus: Option<u32>,
    /// Its GPUs' adapter names (empty: none reported).
    #[serde(default)]
    pub gpus: Vec<String>,
    /// The operating system (`Ubuntu`, `Windows 11 Pro`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os: Option<String>,
    /// Its version (`24.04`, `24H2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os_version: Option<String>,
    /// The kernel's release (Linux, macOS) or the build (Windows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kernel: Option<String>,
    /// When the machine started (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub booted_at: Option<String>,
    /// Its memory, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory_total: Option<u64>,
    /// Its memory available when its Node last reported, in bytes (not on macOS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory_free: Option<u64>,
    /// When its Node reported these (RFC 3339): up to 30 s ago while it is online.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reported_at: Option<String>,
}

/// A machine of the site (`GET /api/v1/site/devices`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteDevice {
    /// Key fingerprint (64 hex digits): the device's id in the API.
    pub fingerprint: String,
    /// Name at enrolment.
    pub name: String,
    /// `app`, `output` or `input`.
    pub kind: String,
    /// Health.
    pub health: DeviceHealth,
    /// What needs attention, the first of `problems` (`needsAttention`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
    /// Everything that needs attention on it now (empty: nothing).
    pub problems: Vec<DeviceProblem>,
    /// How much is wrong on it, for a Vesper server of the site (the list itself:
    /// `GET …/{fingerprint}/faults`): this server's own now, another's up to about half a
    /// minute old. What somebody acknowledged isn't counted. Absent: another kind of machine,
    /// offline, or not known (yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub faults: Option<crate::FaultCounts>,
    /// When it was last connected or last reported (RFC 3339): now while online; absent when
    /// never seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_seen: Option<String>,
    /// The IDN build its Node runs (`0.2.0-Alpha93 …`), as last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// Its services restarting now (their ids), as its Node last reported.
    pub restarting: Vec<String>,
    /// Its services, as its Node last reported them: what `…/restart` takes (empty: no Node
    /// has reported).
    #[serde(default)]
    pub services: Vec<DeviceService>,
    /// An update running on it: `downloading`, `staged`, `installing` or `checking`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub updating: Option<String>,
    /// The application carrying its IDN Node (its release product: `vesper`, a Vesper server
    /// hosting it; `vesper-mosaic-display`), as its Node last reported: it installs the
    /// machine's updates, and the Site Manager would offer the machine only its releases.
    /// Absent: no carrier reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub update_managed_by: Option<String>,
    /// It runs an IDN Node (identify, restart and logs work).
    pub node: bool,
    /// When its Node started (RFC 3339), as last reported; absent when no Node has reported.
    /// With `machine.bootedAt`: the Node (re)started, or the machine did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub node_started_at: Option<String>,
    /// What machine it is (G9), as its Node last reported; absent when its Node doesn't say
    /// (an older Node, a device without one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<SiteDeviceMachine>,
    /// Part of Vesper itself: the Codex's own membership of its site, on the site's server
    /// (shown as "Codex (built-in)"). It can't be removed (`409`): it would only join again at
    /// the next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub built_in: bool,
    /// It relays Oriel pairings (IDN's pairing relay mark): it shows the site's pairing codes,
    /// so a client typing one there pairs without anyone's approval. Vesper marks its own
    /// boxes itself (when they join, and at the site server's start); an admin can set it
    /// on a Vesper box, or take it off any machine (`POST …/relay`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub relay: bool,
    /// How it is connected to the site now (IDN's machine list; empty: offline): `lan`,
    /// `link` (IDN's site link, from outside the site's network or a PC's Launcher).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<DeviceConnection>>")]
    pub connections: Vec<DeviceConnection>,
    /// Whether its IDN version (`version`) works with the site's Site Manager, by IDN's rule
    /// (`idn_common::compat`: from the Site Manager's own release, as `0.4.0` to `0.4.x`).
    /// Absent: no version reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub idn_compat: Option<IdnCompat>,
    /// The PC of the site this machine is ([`crate::SitePc::id`]): it joined the site's link at
    /// its Vesper Launcher's pairing. Absent: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pc: Option<String>,
    /// Its link to the site's server, while it is reached over IDN's site link (IDN's
    /// `link.online`: speed, loss, round trip, "slow", the last link test). Absent: not on
    /// the link now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<DeviceLink>,
}

/// A machine's link to the site's server (IDN idn-link.md §L.4.9). **Up** is what the machine
/// sends, **down** what it receives; kbit/s are 1000 bits a second. The speeds are the
/// traffic the link carried over the last sample (an idle link reads near 0), not what it
/// could carry: a link test ([`LinkTestResult`]) says that.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLink {
    /// The link machine's fingerprint (the device's own, or the one its Node linked as).
    pub machine: String,
    /// How it is carried: `quic` or `websocket` (IDN's words).
    pub transport: String,
    /// The round trip, ms (none until the first answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rtt_ms: Option<f64>,
    /// What the machine sent over the last sample, kbit/s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub up_kbps: Option<u64>,
    /// What the machine received over the last sample, kbit/s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub down_kbps: Option<u64>,
    /// The machine's packets lost, % (QUIC only; none when too few were sent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub up_loss_pct: Option<f64>,
    /// The packets to the machine lost, % (as `up_loss_pct`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub down_loss_pct: Option<f64>,
    /// When the last sample was taken (RFC 3339; none yet: absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sampled_at: Option<String>,
    /// Why the link counts as slow now (IDN's words: `rtt`, `loss`, `test_up`,
    /// `test_down`); empty: it doesn't.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub slow: Vec<String>,
    /// Since when it has (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slow_since: Option<String>,
    /// The last link test, running or ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub test: Option<LinkTestResult>,
}

/// A link test's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LinkTestState {
    /// Under way.
    #[default]
    Running,
    /// Ended with its result.
    Done,
    /// Ended without one (`error` says why).
    Failed,
}

/// A link test (`POST /api/v1/site/devices/{fp}/link-test`): a short burst down, then up, at
/// bulk priority (live media first), each way at most [`LinkTestResult::max_bytes`] or
/// [`LinkTestResult::max_ms`] (IDN: 16 MiB or 5 s). Refused while the link carries more than
/// 2 Mbit/s either way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkTestResult {
    /// Running, done or failed.
    pub state: LinkTestState,
    /// When it started (RFC 3339).
    pub started_at: String,
    /// When it ended (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ended_at: Option<String>,
    /// Its limit each way, bytes.
    pub max_bytes: u64,
    /// Its limit each way, ms.
    pub max_ms: u64,
    /// What it was judged against up, kbit/s (0: not judged).
    pub need_up_kbps: u64,
    /// What it was judged against down, kbit/s (0: not judged).
    pub need_down_kbps: u64,
    /// What the machine sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub up: Option<LinkTestLeg>,
    /// What the machine received.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub down: Option<LinkTestLeg>,
    /// Both ways reached what was needed; absent with nothing needed, or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub enough: Option<bool>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// One way of a link test, measured where it arrived.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkTestLeg {
    /// kbit/s; absent when too little arrived to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kbps: Option<u64>,
    /// The bytes that arrived.
    pub bytes: u64,
    /// From the first byte to the last, ms.
    pub ms: u64,
    /// What ended it: `bytes` (all of it arrived: the speed is at least this) or `time`.
    pub limited_by: String,
}

/// What the site needs of a machine's link (`GET/PUT /api/v1/site/link-need`; IDN's
/// `link_need`): under it the link counts as slow (`site_link_slow`), and a link test is judged
/// on it. 0: not judged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteLinkNeed {
    /// kbit/s the machine must send (0: not judged).
    pub up_kbps: u64,
    /// kbit/s the machine must receive (0: not judged).
    pub down_kbps: u64,
    /// A round trip over this, ms, counts as slow (0: not checked).
    pub rtt_ms: u64,
    /// A loss over this, %, counts as slow (0: not checked).
    pub loss_pct: f64,
}

/// `PUT /api/v1/site/link-need` (admins): those given change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteLinkNeedPut {
    /// [`SiteLinkNeed::up_kbps`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub up_kbps: Option<u64>,
    /// [`SiteLinkNeed::down_kbps`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub down_kbps: Option<u64>,
    /// [`SiteLinkNeed::rtt_ms`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rtt_ms: Option<u64>,
    /// [`SiteLinkNeed::loss_pct`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub loss_pct: Option<f64>,
}

/// How a machine reaches the site's Site Manager (IDN's `connections`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DeviceConnection {
    /// The trust connection on the site's network (IDN's `trust`).
    Lan,
    /// IDN's link from outside the site's network (IDN's `link`).
    Link,
}

/// A machine's IDN version against the site's Site Manager's (IDN's `compat` status).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IdnCompat {
    /// Works with it.
    Ok,
    /// Older than the oldest the Site Manager works with: update the machine.
    TooOld,
    /// Of a series newer than the Site Manager knows: update the site's server.
    TooNew,
    /// Not a version IDN can read.
    Unknown,
}

/// `POST /api/v1/site/devices/{fingerprint}/relay` (admins): mark the machine a pairing relay,
/// or not. Kept as the admin set it (Vesper doesn't mark it again at its next start).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetDeviceRelay {
    /// Relays pairings.
    pub on: bool,
}

/// `POST /api/v1/site/devices/{fingerprint}/identify` (optional body).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdentifyDevice {
    /// How long its screens show its name (default 10 s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seconds: Option<u64>,
}

/// `POST /api/v1/site/devices/{fingerprint}/restart`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestartDevice {
    /// The machine's service to restart (as its IDN Node names it).
    pub service: String,
}

/// A log snapshot fetched from a machine (`GET /api/v1/site/devices/{fingerprint}/logs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogSnapshot {
    /// Its name (`YYYYMMDD-HHMMSS`); `GET …/logs/{snapshot}/{file}` reads a file.
    pub snapshot: String,
    /// Its files.
    pub files: Vec<LogFile>,
}

/// One file of a [`LogSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    /// File name.
    pub name: String,
    /// Size, bytes.
    pub size: u64,
}

/// A site user (`GET /api/v1/site/users`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteUser {
    /// User name.
    pub name: String,
    /// Role.
    pub role: SiteRole,
    /// Revision (`If-Match` for `PUT/DELETE /api/v1/site/users/{name}`).
    pub revision: String,
}

/// `PUT /api/v1/site/users/{name}`: add a user or change one (admins).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutSiteUser {
    /// Role (a new user without one is a viewer; an existing user keeps theirs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<SiteRole>,
    /// A new password, 8 characters or more (needed for a new user).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub password: Option<String>,
}

/// `PUT /api/v1/site/password`: the site password, the built-in administrator's (admins).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetSitePassword {
    /// The new password (8 characters or more).
    pub password: String,
}

/// `POST /api/v1/site/tokens`: a site-signed token for an IDN engine.
///
/// With access `users` it is the signed-in user's, scopes by role: viewers `read`; operators
/// and admins also `control`, `bus:<bus>` and `iem:<mix>`. Otherwise any scope the effective
/// role allows, issued to a name of the PC's own (`vesper:<pc id>`), so one PC's tokens can be
/// withdrawn alone (`DELETE /api/v1/site/tokens/{user}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IssueToken {
    /// The engine: `desk`, `switcher`, `display`, `data` or `node`.
    pub engine: String,
    /// The machine (fingerprint); absent: any of the site's machines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<String>,
    /// `read`, `control`, `bus:<bus>` or `iem:<mix>`.
    pub scope: String,
    /// Lifetime, seconds (at most 12 hours, the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ttl_seconds: Option<u64>,
}

/// A token issued (`POST /api/v1/site/tokens`): shown once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IssuedToken {
    /// The token (`idn1.…`): `Authorization: Bearer <token>` at the engine.
    pub token: String,
    /// Its id.
    pub id: String,
    /// Who it is for: a site user, `vesper:<client id>` (a client's own), or `admin`.
    pub user: String,
    /// The engine.
    pub engine: String,
    /// The machine (`*`: any).
    pub machine: String,
    /// Scope.
    pub scope: String,
    /// Issued at (RFC 3339).
    pub issued_at: String,
    /// Expires at (RFC 3339).
    pub expires_at: String,
}

/// Where an audit entry was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SiteAuditSource {
    /// This server's own: sign-ins, unlocks and locks, the settings, withdrawn tokens, and
    /// requests refused before they reached the Site Manager.
    Vesper,
    /// The Site Manager's audit: the changes and tokens it carried out for this API (with the
    /// client and its address), machines (join codes typed), and changes made on its own
    /// HTTPS API.
    SiteManager,
}

/// One audit entry (`GET /api/v1/site/audit?n=`, newest first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteAuditEntry {
    /// When (RFC 3339).
    pub at: String,
    /// Who (a site user, `admin`; empty for a machine).
    pub user: String,
    /// From where (an IP address).
    pub peer: String,
    /// The client (a paired client's name, `server machine`), when known.
    pub client: String,
    /// What (`approve`, `revoke`, `join_code`, `user`, `token (host)`, `sign_in`, `unlock`, …).
    pub action: String,
    /// It was done.
    pub ok: bool,
    /// Why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Details, secrets left out.
    #[ts(type = "unknown")]
    pub detail: serde_json::Value,
    /// Which audit it comes from.
    pub source: SiteAuditSource,
}

/// The site's typed event names: IDN's (the Site Manager's and the machines' typed failure
/// events) and the ones this server derives from the site's state. A newer server or IDN
/// release may send names not listed here: show their `text`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SiteEventName {
    /// A machine asks to join (`requestId`; refetch the join requests).
    JoinRequested,
    /// A join request left the list (`requestId`): withdrawn (the machine stopped asking, the
    /// window closed), answered (a `device_joined` or `join_denied` says which), or approved
    /// with the approval not saved (no `device_joined` then: it isn't in the site).
    JoinCancelled,
    /// A machine joined the site (approved, or by code).
    DeviceJoined,
    /// A machine connected.
    DeviceOnline,
    /// A machine disconnected.
    DeviceOffline,
    /// A join request was denied.
    JoinDenied,
    /// A denied or removed machine asked again and was refused.
    JoinRefused,
    /// A machine approved by code withdrew: its person didn't confirm the code on it.
    JoinWithdrawn,
    /// A machine was approved, but the site couldn't keep it (`detail.reason`: its disk): it
    /// isn't in the site and may ask again.
    JoinFailed,
    /// A machine was removed from the site.
    DeviceRevoked,
    /// A join code was issued.
    JoinCodeIssued,
    /// A join code was used (`codeId`).
    JoinCodeUsed,
    /// A wrong join code was typed (`triesLeft`).
    JoinCodeWrong,
    /// A join code can't be used any more: 5 wrong tries, or a newer code replaced it
    /// (`detail.replaced`).
    JoinCodeBurned,
    /// A join code expired unused.
    JoinCodeExpired,
    /// A join code was taken back.
    JoinCodeCancelled,
    /// (A machine) it is already in a site.
    AlreadyInSite,
    /// (A machine) the Site Manager can't be reached.
    SiteManagerUnreachable,
    /// (A machine) it was removed from its site (`detail.over`: let in again).
    SiteRevoked,
    /// (A machine) two Site Managers claim the network.
    TwoSites,
    /// A client asks to pair and waits for approval (`detail.pairing`: its id in
    /// `GET /api/v1/site/pairings`; `machine`: the server it asked at).
    KeyRequested,
    /// A pairing waiting for approval ended unanswered: its server disconnected, or 10 minutes
    /// passed (`detail.pairing`).
    KeyRequestCancelled,
    /// A machine left the site by itself (it may join again).
    DeviceLeft,
    /// A machine asks off site to join with an off-site join token (`detail.pairing`: its
    /// `j<n>` in `GET /api/v1/site/pairings`; `detail.token`: the token's id): it is not on the
    /// site until a person approves it.
    JoinWaiting,
    /// A machine's off-site request to join ended (`detail.admitted`: approved, it joins at its
    /// next asking; else refused).
    JoinWaitingEnded,
    /// An admin acknowledged an alert (`detail.key`; `machine`: the one it is about).
    AlertAcknowledged,
    /// An admin took that back: the alert shows again (`detail.key`).
    AlertAcknowledgeUndone,
}

/// How much a site event matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SiteEventLevel {
    /// For information.
    Info,
    /// Something to look at.
    Warning,
    /// Something failed.
    Error,
    /// A problem is over.
    Ok,
}

/// A typed site event (`{"type": "siteEvent", "event": {…}}` on the WebSocket; the newest at
/// `GET /api/v1/site/events`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteEvent {
    /// Its name: a [`SiteEventName`], or a newer one.
    #[ts(
        type = "\"join_requested\" | \"join_cancelled\" | \"device_joined\" | \"device_online\" | \"device_offline\" | \"join_denied\" | \"join_refused\" | \"join_withdrawn\" | \"join_failed\" | \"device_revoked\" | \"join_code_issued\" | \"join_code_used\" | \"join_code_wrong\" | \"join_code_burned\" | \"join_code_expired\" | \"join_code_cancelled\" | \"already_in_site\" | \"site_manager_unreachable\" | \"site_revoked\" | \"two_sites\" | \"key_requested\" | \"key_request_cancelled\" | \"device_left\" | \"join_waiting\" | \"join_waiting_ended\" | \"alert_acknowledged\" | \"alert_acknowledge_undone\" | (string & {})"
    )]
    pub name: String,
    /// Level.
    pub level: SiteEventLevel,
    /// Words for people.
    pub text: String,
    /// When (RFC 3339).
    pub at: String,
    /// The machine it is about (fingerprint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// The machine's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<String>,
    /// Where it came from (an IP address).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// The join request (`join_requested`, `join_cancelled`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request_id: Option<u64>,
    /// The join code (`join_code_*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code_id: Option<u64>,
    /// Wrong tries left (`join_code_wrong`; 0: used up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tries_left: Option<u32>,
    /// Everything else the event carries.
    #[ts(type = "unknown")]
    pub detail: serde_json::Value,
}

/// A part of the site's state that changed (`siteChanged`): refetch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SitePart {
    /// `GET /api/v1/site` and `/site/settings` (running, join mode, approval window).
    Status,
    /// `GET /api/v1/site/join-requests`.
    JoinRequests,
    /// `GET /api/v1/site/join-codes`.
    JoinCodes,
    /// `GET /api/v1/site/devices`.
    Devices,
    /// `GET /api/v1/site/users`.
    Users,
    /// A client's own session (`GET /api/v1/site/session`): an unlock or a sign-in ended.
    Session,
    /// This server's membership of another site (`GET /api/v1/site/membership`).
    Membership,
    /// `GET /api/v1/site/pairings`: clients waiting for approval.
    Pairings,
    /// `GET /api/v1/site/api-keys`.
    ApiKeys,
    /// `GET /api/v1/mosaic`: the display boxes, their screens and the channels.
    Mosaic,
    /// `GET /api/v1/signage`: signage channels, playlists, feeds, settings, the override.
    Signage,
    /// `GET /api/v1/site/pcs`: the site's PCs.
    Pcs,
    /// `GET /api/v1/phones`: the site's phones, and what the sound desk gives them.
    Phones,
    /// `GET /api/v1/site/pairing-code` and `…/pairing-codes`: the rolling code rotated, or a
    /// minted code was made, used, taken back or ended.
    PairingCodes,
    /// `GET /api/v1/site/remote-access`: its settings changed, or the link started or stopped.
    RemoteAccess,
    /// `GET /api/v1/site/cloud-backup`: its settings changed, or a "Back up now" was
    /// made (its status moves on its own: read it again while shown).
    CloudBackup,
    /// `GET /api/v1/site/storage`: a storage location or the hold on transfers changed, or a
    /// location stopped or started working.
    Storage,
    /// `GET /api/v1/site/alerts/acknowledged`: one was acknowledged, taken back, or is over.
    Alerts,
}

/// A client's pairing waiting for a site admin's approval (`GET /api/v1/site/pairings`):
/// asked without a code at the site's server, or at another server of the site (relayed).
/// Approve or deny it: `POST /api/v1/site/pairings/{id}/approve`, `…/deny`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    /// Its id here (`p<n>`: at this server; `k<n>`: relayed by another server of the site;
    /// `j<n>`: a machine asking off site to join, [`PairingRequest::asking_to_join`]).
    pub id: String,
    /// The client's name (as its key will be named: `Oriel – Booth laptop`).
    pub client: String,
    /// The server it asked at.
    pub via: String,
    /// That server's fingerprint in the site (relayed requests).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub via_fingerprint: Option<String>,
    /// The client's address (requests at this server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// Relayed by another server of the site.
    pub relayed: bool,
    /// When it asked (RFC 3339).
    pub asked_at: String,
    /// A Vesper Launcher asking to join (its machine ID): approved, it gets that machine's
    /// Launcher key (update reports and packages only), not a client's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub launcher: Option<String>,
    /// A Vesper Launcher asking for the PC's app keys too (`PairRequest.appKeys`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub app_keys: bool,
    /// A Vesper Launcher's request: the check code made for it (6 digits, `PairPending.checkCode`),
    /// which that machine shows while it waits. Approve only when the two match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub check_code: Option<String>,
    /// A machine asking off site with an off-site join token (`OffSiteJoin`): the token's name
    /// (its id when it has none). The token only let it ask: approving it is what lets it
    /// join (and, for a Vesper Launcher, makes it a PC of the site with the role chosen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub off_site_join: Option<String>,
    /// A machine asking off site to join the site (ids `j<n>`): it is not on the site at
    /// all yet. Approved, it joins the site's link; a Vesper Launcher on it is then paired at
    /// once with the role chosen. Denied, or unanswered for an hour, it is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub asking_to_join: bool,
    /// A Vesper Launcher giving the machine ID of a PC the site has already: that PC's name.
    /// Approved, it takes that PC's place, and the PC's keys, sessions and link from before
    /// are revoked. Approve only if it is that PC pairing again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub replaces_pc: Option<String>,
}

/// `POST /api/v1/site/pairings/{id}/deny` body (optional).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DenyPairing {
    /// Said to the client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

/// A named site API key, as the Site Manager lists it (`GET /api/v1/site/api-keys`): the
/// paired clients' keys and any other (Stream Deck, Companion). Never the key itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteApiKey {
    /// Its id (`DELETE /api/v1/site/api-keys/{id}`).
    pub id: String,
    /// Its name (`Oriel – Booth laptop`).
    pub name: String,
    /// Its audience's engine (`app:vesper`, `desk`, …).
    pub engine: String,
    /// Its audience's machine (`*`: any of the site's).
    pub machine: String,
    /// `control`, `read`, …
    pub scope: String,
    /// Made (RFC 3339).
    pub created_at: String,
    /// By whom: a user, or `user (via machine)` for a relayed pairing.
    pub by: String,
    /// When it ends (RFC 3339).
    pub expires_at: String,
    /// Revoked (listed until it would have ended).
    pub revoked: bool,
    /// When it was revoked (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revoked_at: Option<String>,
    /// When it was last used (RFC 3339), where told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_used: Option<String>,
    /// The machine it was last used on (its fingerprint), where told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_machine: Option<String>,
    /// The PC row it belongs to (`SitePc.id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pc: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sentence Oriel's `siteRunHereText` says too (its test has the same words).
    #[test]
    fn site_run_here_is_said_in_one_sentence() {
        let site = crate::ErrorSite {
            site_name: "Test Site".into(),
            server_name: "BOX-1".into(),
        };
        assert_eq!(
            site_run_here_message(&site),
            "BOX-1 runs the site “Test Site” itself, so there is no other server's site to \
             leave. To make it part of another server's site, use “Join that site” under This \
             server on Vesper Site Manager ▸ Security (this site's other machines leave or are removed first)."
        );
    }

    /// Review 4: the leave `409` names the membership's discovery address (with its port);
    /// the host is read from the very text the server sends.
    #[test]
    fn the_leave_409_names_the_sites_server_host() {
        for (typed, want) in [
            ("192.0.2.10", "192.0.2.10"),
            ("site-server.local", "site-server.local"),
            ("2001:db8::1", "2001:db8::1"),
            ("[2001:db8::1]", "2001:db8::1"),
        ] {
            let m = leave_elsewhere_message(&site_discovery_address(typed).unwrap());
            assert_eq!(leave_elsewhere_host(&m).as_deref(), Some(want), "{m}");
        }
        for m in [
            "this server runs no site now",
            "(the machine at )",
            "(the machine at a b)",
            "(the machine at u@h:1)",
            "(the machine at [::1)",
            "(the machine at h:port)",
        ] {
            assert_eq!(leave_elsewhere_host(m), None, "{m}");
        }
    }

    #[test]
    fn a_site_is_joined_by_its_host_alone() {
        let a = |s: &str| site_discovery_address(s);
        assert_eq!(a("192.0.2.7").unwrap(), "192.0.2.7:5959");
        assert_eq!(a(" site.example ").unwrap(), "site.example:5959");
        assert_eq!(a("2001:db8::7").unwrap(), "[2001:db8::7]:5959");
        assert_eq!(a("[2001:db8::7]").unwrap(), "[2001:db8::7]:5959");
        for port in [
            "192.0.2.7:5959",
            "192.0.2.7:5960",
            "site.example:80",
            "[2001:db8::7]:5959",
        ] {
            let e = a(port).unwrap_err();
            assert!(
                e.contains("without a port") && e.contains("5959"),
                "{port}: {e}"
            );
        }
        for bad in ["", "  ", "http://192.0.2.7", "[nope]", "two words"] {
            assert!(a(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn event_names_in_the_typescript_type() {
        let cfg = ts_rs::Config::default();
        let decl = <SiteEvent as TS>::decl(&cfg);
        let names = <SiteEventName as TS>::decl(&cfg);
        let listed: Vec<&str> = names.split('"').skip(1).step_by(2).collect();
        assert_eq!(listed.len(), 27, "{names}");
        for n in listed {
            assert!(
                decl.contains(&format!("\"{n}\"")),
                "{n} missing from SiteEvent.name"
            );
        }
    }
}
