//! # `vesper-site` — the site: IDN's Site Manager as a module of the Vesper server
//!
//! Also who a request comes from ([`auth`]: the server's identity, pairing codes, paired
//! clients) and the `/api/v1/site` routes ([`api`], over any router state that gives the
//! [`Site`]). The server (`vesper-server`) re-exports this crate as `site` and [`auth`] as
//! `auth`.
//!
//! Every Vesper server is always in a site, and each site has exactly one Site Manager (the site
//! authority, its discovery server and its HTTPS API), run in-process through
//! `idn_site_manager::host` by one Vesper server. A server on its own runs its own, so a
//! standalone install is a one-machine site. A server can instead join another server's site
//! as one of its machines (an IDN `Enrollment` in `<data>/machine/site-member/`, by code and/or
//! approval: [`Site::join`]); once it is in, its own Site Manager stops and stays off until it
//! leaves ([`Site::leave`]), when it runs its own site again. A server whose own site has other
//! machines can't join another. (`vesper --no-site-manager` keeps it off, for tests.)
//!
//! - **Paired PCs' keys:** pairing makes named site API keys per PC with the Site Manager
//!   (its app keys, Oriel's, Transept's and Cantor's: `app:vesper`, scope `control`; its Launcher's:
//!   [`launchers`]), and records
//!   the PC's row ([`pcs`]); every server checks
//!   keys locally ([`Site::verify`]): the site's server with `Handle::verify_token`, the
//!   others with `TokenCheck::from_enrollment`, which also reports each key's use to the site.
//!   Pairing at a machine of the site that isn't its server is relayed to the site's server:
//!   with the pairing code the site gave that machine it is approved at once, otherwise it
//!   waits for an admin's approval there ([`pairing`]).
//!
//! ```text
//!  Oriel ──REST /api/v1/site/*──► site::api ──► Site ──Handle::run_from(user, caller, cmd)──► Site Manager
//!        ◄──WS siteEvent / siteChanged──┐        │   (role checked + audited by IDN)           │
//!                                       └── event thread: Handle::events_wait ◄────────────────┘
//! ```
//!
//! - **Files** (all under `<data>/machine/`, part of a backup): `site-manager/` is the Site
//!   Manager's folder (the site CA key, devices, users, its audit, join codes); `site.json` holds
//!   this server's own part (designated or not, the access setup, the admin password's hash,
//!   the set-up flag, the PCs and their keys, when each device was last seen);
//!   `site-audit.jsonl` what this server decides itself (sign-ins, unlocks, the access setup,
//!   PCs, requests refused before they reach the Site Manager); `acknowledged.json` the alerts
//!   somebody acknowledged.
//! - **Ports** (IDN's port map): discovery 5959, the Site Manager's HTTPS API 29202 (and IDN
//!   Voice on the next port). [`SiteConfig`] overrides them.
//! - **Who acts:** see [`Actor`], decided by the site's access setup ([`AccessSetup`]: `open`,
//!   `operatorPcs`, `users`) from the PC's role ([`pcs`]), the session's unlock or sign-in
//!   ([`access`]). Changes run as a user through the Site Manager, which checks their role
//!   (IDN's rules: joins, devices, users and settings are the admins'; operators may identify
//!   and fetch logs) and writes its audit with the client and its address ([`host::Caller`]).
//! - **The admin password** (`operatorPcs`): stored as an Argon2id hash in `site.json`; an
//!   unlock is a session (one Oriel window, `X-Vesper-Session`) kept in memory, ending after
//!   [`SiteConfig::unlock_idle`] without an admin action, on demand, or with a restart. Wrong
//!   passwords: [`PASSWORD_TRIES`] in a row lock the PC out for
//!   [`SiteConfig::password_lockout`], doubling each time (at most [`PASSWORD_LOCKOUT_MAX`]).
//! - **Events:** a thread per running Site Manager waits for its typed events
//!   (`Handle::events_wait`) and sends them as `siteEvent` and `siteChanged` ([`events`]).
//! - **Health:** the device list is `Handle::device_health` with the removed machines.
//! - **Tokens** for the IDN engines are issued through the host handle for the user a client
//!   acts as: its site user with `users`, else a name of the PC's own (`vesper:<pc id>`), so
//!   one PC's tokens can be withdrawn alone ([`Actor::token_user`]). The scope a role may
//!   have is decided here ([`scope_role`]).
//!
//! Every method that touches the Site Manager blocks: call them from `spawn_blocking`.

mod access;
mod acknowledged;
pub mod api;
pub mod auth;
mod auto_hold;
mod cloud;
mod devices;
pub mod events;
mod joins;
mod keys;
pub mod launchers;
mod lifecycle;
mod login;
mod machine_names;
mod membership;
mod naming;
mod storage;
pub use naming::clean_site_name;
mod offsite;
pub use offsite::{OffSiteMachine, offsite_may_reach};
pub mod pairing;
mod pcs;
mod phones;
mod relays;
pub mod remote;
pub mod restore;
pub use relays::is_vesper_box;
mod users;

use crate::auth::{Access, Client};
use events::{rfc3339, unix_now};
use idn_common::code::{Code, code_of};
use idn_open_protocol::trust::token::Scope;
use idn_open_protocol::trust::{
    self as idn_trust, DeviceRole, Enrollment, EnrollmentConfig, JoinMode as IdnJoinMode,
    TrustState,
};
use idn_site_manager::host;
use idn_site_manager::typed::{SiteCommand, TokenAud};
use idn_site_manager::users::{self as idn_users, Role, Users};
use idn_web::TokenCheck;
use protocol::{
    AccessSetup, ApiError, DeviceHealth, DeviceProblem, ErrorCode, JoinCodeInfo, JoinMode,
    JoinRequestInfo, MembershipState, PcRole, ServerMessage, SessionPc, SiteAuditEntry,
    SiteAuditSource, SiteDevice, SiteEvent, SiteMembership, SitePart, SiteRole, SiteSession,
    SiteSettings, SiteStatus, SiteUser,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::Write as _;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// How the Site Manager module runs (the server's `ServerConfig::site`).
#[derive(Clone, Debug)]
pub struct SiteConfig {
    /// The module may run (when the stored setting says so). `false` keeps it off whatever
    /// the setting (`vesper --no-site-manager`, tests).
    pub available: bool,
    /// The discovery server's port: always IDN's standard 5959 (nothing in the product moves
    /// it; machines join a site by its server's host alone). 0 (any free port) is for tests
    /// only ([`SiteConfig::loopback`]), and lets this server join a test site at `IP:port`.
    pub discovery_port: u16,
    /// The Site Manager's HTTPS API port (IDN: 29202; 0 = any free port). IDN Voice takes
    /// the next one.
    pub api_port: u16,
    /// Announce the site on mDNS.
    pub announce: bool,
    /// A new site (no machine yet) opens its approval window this long at the start.
    pub open_new_site: Option<Duration>,
    /// How long the event thread waits for an event before it looks whether to stop (a
    /// stop takes at most this long).
    pub event_wait: Duration,
    /// How often the approval window, the join mode, the sessions and the minted codes are
    /// looked at (for `siteChanged`).
    pub tick: Duration,
    /// A session ends after this long idle: an unlock without an admin action, a sign-in
    /// without a request.
    pub unlock_idle: Duration,
    /// The first lockout after [`PASSWORD_TRIES`] wrong admin passwords in a row (each next
    /// one doubles).
    pub password_lockout: Duration,
    /// How long a minted pairing code lasts.
    pub minted_code_life: Duration,
    /// How long a client's pairing waits for its answer, and an answer for its client
    /// ([`pairing::PAIRING_LIFE`]).
    pub pairing_life: Duration,
    /// At a relay, how long `POST /api/v1/pair` with a code waits for the site's answer
    /// before it answers `202` (a right code is approved at once at the site's server).
    pub relayed_code_wait: Duration,
    /// At the site's server, a key Vesper made for an Oriel pairing that is still unused this
    /// long after it was made is revoked ([`pairing::UNUSED_KEY_LIFE`]: 24 hours).
    pub unused_key_life: Duration,
    /// How often the unused keys are looked for (hourly).
    pub unused_key_sweep: Duration,
    /// A Site Manager that didn't start (a port in use) is tried again this often while it
    /// should run.
    pub start_retry: Duration,
    /// A pairing waiting for approval whose client hasn't asked for its answer this long ends
    /// ([`pairing::PAIRING_IDLE`]; a waiting client asks every second or so).
    pub pairing_idle: Duration,
    /// How long a machine asking off site to join waits for a person's answer before it is
    /// refused ([`pairing::OFFSITE_ASK_LIFE`]: an hour).
    pub offsite_ask_life: Duration,
    /// How long the server opens the approval window for its own IDN Node (2 minutes); on a
    /// site whose join mode needs a code, how long the join code it gives its Node lasts
    /// before it takes the code back.
    pub own_node_window: Duration,
    /// While its Node still isn't in, the server opens that window (or gives it a code) again
    /// at most this often (5 minutes).
    pub own_node_reopen: Duration,
    /// Remote access ([`remote`]): the link component's HTTP address (IDN's `IDN_HTTP`,
    /// `0.0.0.0:8080`: the WebSocket link `/idn/link`, what a tunnel points at).
    pub link_http: std::net::SocketAddr,
    /// The link's QUIC socket (UDP 29206).
    pub link_quic: std::net::SocketAddr,
    /// This server's LAN addresses (IPv4) at its start ([`Site::lan_hosts_now`] after that),
    /// given to linked machines after the public ones ([`remote`]): a PC on site links to the server's LAN address. Empty: none given (tests;
    /// a PC's Launcher still puts the address it paired with first).
    pub lan_hosts: Vec<String>,
}

impl Default for SiteConfig {
    fn default() -> Self {
        SiteConfig {
            available: true,
            discovery_port: idn_open_protocol::discovery::ds::DEFAULT_PORT,
            api_port: idn_site_manager::PANEL_PORT,
            announce: true,
            open_new_site: Some(Duration::from_secs(600)),
            event_wait: Duration::from_millis(250),
            tick: Duration::from_millis(500),
            unlock_idle: Duration::from_secs(protocol::UNLOCK_IDLE_SECONDS),
            password_lockout: Duration::from_secs(60),
            minted_code_life: Duration::from_secs(protocol::PAIRING_CODE_SECONDS),
            pairing_life: pairing::PAIRING_LIFE,
            relayed_code_wait: Duration::from_secs(3),
            unused_key_life: pairing::UNUSED_KEY_LIFE,
            unused_key_sweep: Duration::from_secs(3600),
            start_retry: Duration::from_secs(15),
            pairing_idle: pairing::PAIRING_IDLE,
            offsite_ask_life: pairing::OFFSITE_ASK_LIFE,
            own_node_window: joins::OWN_NODE_WINDOW,
            own_node_reopen: joins::OWN_NODE_REOPEN,
            link_http: std::net::SocketAddr::from(([0, 0, 0, 0], 8080)),
            link_quic: std::net::SocketAddr::from((
                [0, 0, 0, 0],
                idn_common::ports::SITE_MANAGER_QUIC,
            )),
            lan_hosts: Vec::new(),
        }
    }
}

impl SiteConfig {
    /// The module never runs.
    pub fn off() -> Self {
        SiteConfig {
            available: false,
            ..SiteConfig::default()
        }
    }

    /// For tests only: any free ports (the discovery port too, which a real site never moves
    /// from IDN's 5959), no mDNS, no window at the start, quick ticks.
    pub fn loopback() -> Self {
        SiteConfig {
            available: true,
            discovery_port: 0,
            api_port: 0,
            announce: false,
            open_new_site: None,
            event_wait: Duration::from_millis(100),
            tick: Duration::from_millis(100),
            link_http: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
            link_quic: std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
            ..SiteConfig::default()
        }
    }
}

/// `<data>/machine/site.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    /// This server is the designated Site Manager.
    #[serde(default = "yes")]
    enabled: bool,
    /// The site's first start was done (its join mode set).
    #[serde(default)]
    initialized: bool,
    /// The join mode, as last read (shown while the module is off).
    #[serde(default)]
    join_mode: JoinMode,
    /// Who may do admin actions (`accessSetup`: the old `access` levels aren't read).
    #[serde(default, rename = "accessSetup")]
    access: AccessSetup,
    /// The admin password's Argon2id hash (PHC string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admin_password_hash: Option<String>,
    /// The site was set up (the setup wizard finished, `POST /api/v1/site/setup`).
    #[serde(default)]
    set_up: bool,
    /// Not set up yet: who holds the setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    setup_holder: Option<pcs::Holder>,
    /// The site's PCs ([`pcs`]) by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pcs: BTreeMap<String, pcs::Pc>,
    /// The site's phones ([`phones`]) by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    phones: BTreeMap<String, phones::KeptPhone>,
    /// Device fingerprint → when it was last seen connected (Unix seconds).
    #[serde(default)]
    last_seen: BTreeMap<String, u64>,
    /// This server joining, or in, another server's site: that site's discovery address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    member: Option<String>,
    /// Started from a damaged file (its access unknown): until the access is set again, the
    /// site is on `users` and the status says so (a site on `operatorPcs` normally has no
    /// users at all).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    damaged: bool,
    /// The machines whose pairing relay mark was decided on ([`relays`]): marked by this
    /// server (a Vesper box), or set by an admin. Never marked again by the start's pass.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    relay_decided: BTreeSet<String>,
    /// The site's name ([`naming`]; `None`: never set, the server's name is shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site_name: Option<String>,
    /// Storage transfers are not paused by themselves during a service ([`auto_hold`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    auto_pause_off: bool,
    /// The pause made for a service, still on: since when, and when it lifts by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_pause: Option<(u64, u64)>,
}

fn yes() -> bool {
    true
}

impl Stored {
    /// What a damaged `site.json` (moved aside, kept for a look) is started with: the defaults,
    /// but access `users`, set up (the rolling code never gives admin) and `damaged`, never
    /// more open than it was: PCs only read (sign in as a site user if there is one) until an
    /// admin sets the access again.
    fn after_damage(file: &Path, e: &serde_json::Error) -> Stored {
        let aside = vesper_core::fs::keep_aside(file)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|e| format!("(not moved: {e})"));
        tracing::error!(
            file = %file.display(),
            kept = %aside,
            "the site settings are damaged ({e}): this server starts with access \"users\", no PCs and no admin password, and every client pairs again and only reads; set the access again on the server machine"
        );
        Stored {
            // A Site Manager that ran before keeps its own join mode.
            initialized: file.with_file_name("site-manager").is_dir(),
            access: AccessSetup::Users,
            set_up: true,
            damaged: true,
            ..Stored::default()
        }
    }
}

impl Default for Stored {
    fn default() -> Self {
        Stored {
            enabled: true,
            initialized: false,
            join_mode: JoinMode::default(),
            access: AccessSetup::default(),
            admin_password_hash: None,
            set_up: false,
            setup_holder: None,
            auto_pause_off: false,
            auto_pause: None,
            pcs: BTreeMap::new(),
            phones: BTreeMap::new(),
            last_seen: BTreeMap::new(),
            member: None,
            damaged: false,
            relay_decided: BTreeSet::new(),
            site_name: None,
        }
    }
}

/// Who makes a request, on the site (README, "Site access and pairing").
///
/// - The server machine itself (a trusted local request) acts as `admin`, whatever the setup.
/// - `open`: a paired PC acts as `admin`.
/// - `operatorPcs`: a PC acts with its own role ([`PcRole`]); a session unlocked with the admin
///   password acts as `admin` until it locks.
/// - `users`: a PC acts as a viewer until someone signs in in the session; then the user's
///   own role (the PC's role doesn't apply in `users`). That holds too when the site has no
///   admin user left (a damaged users' file, or one removed on another tool), and after a
///   damaged `site.json` (its access unknown): the server machine puts it right.
///
/// At a server of the site that isn't the site's server, keys aren't bound to PCs there (the
/// site's server keeps the PCs): a key acts as `admin` (`open`), `operator` (`operatorPcs`)
/// or a viewer (`users`); the site's changes are made at the site's server.
#[derive(Clone, Debug)]
pub struct Actor {
    /// The site's access setup.
    pub access: AccessSetup,
    /// The user it acts as: the signed-in user, else `admin` (the built-in administrator)
    /// when its role is `admin`.
    pub user: Option<String>,
    /// Its effective role.
    pub role: Option<Role>,
    /// The signed-in user's own role.
    pub user_role: Option<Role>,
    /// Its session is signed in as `user` (`users`).
    pub signed_in: bool,
    /// Its session is unlocked with the admin password (`operatorPcs`), and for how much longer
    /// without an admin action.
    pub unlocked: Option<Duration>,
    /// The paired client's key id.
    pub client_id: Option<String>,
    /// The PC the key belongs to.
    pub pc: Option<SessionPc>,
    /// Its session's token (`X-Vesper-Session`), when it names a live session of the PC.
    pub session: Option<String>,
    /// A trusted local request (the server machine itself).
    pub local: bool,
    /// The client, for the audit (its name, or `server machine`).
    pub client: String,
    /// Its address.
    pub peer: String,
}

/// The audience of the keys and tokens this server takes: `app:vesper`, for every Vesper
/// server of the site.
pub const APP: &str = protocol::PRODUCT_ID;
/// The audience as IDN writes it (`app:vesper`).
pub fn app_audience() -> String {
    format!("{}{APP}", idn_open_protocol::trust::token::APP_PREFIX)
}

/// This server's membership of another server's site: the IDN enrollment, and the check of
/// that site's keys and tokens (reporting each named key's use to the site).
struct Member {
    server: String,
    enrollment: Arc<Enrollment>,
    check: Arc<TokenCheck>,
}

/// The client named in the audit for the server machine itself.
pub const SERVER_MACHINE: &str = "server machine";
/// Tokens issued to a PC that doesn't act as a site user are this followed by its id.
pub const CLIENT_TOKEN_PREFIX: &str = "vesper:";

impl Actor {
    /// A site admin now (what [`Site::require`] lets do admins' things), checked without
    /// starting an unlocked session's idle time again.
    pub fn is_admin(&self) -> bool {
        self.role.is_some_and(|r| r >= Role::Admin)
    }

    /// Who the Site Manager's audit names for a change: the address and the client.
    pub fn caller(&self) -> host::Caller {
        host::Caller {
            address: self.peer.clone(),
            client: self.client.clone(),
        }
    }

    /// The user engine tokens are issued to and withdrawn from for this client: the site user
    /// its session signed in as (`users`); for a PC a name of its own, `vesper:<pc id>`
    /// (`vesper:<key id>` for a key without a PC here), so its tokens can be withdrawn without
    /// anyone else's; the server machine itself: `admin`.
    pub fn token_user(&self) -> Option<String> {
        if self.signed_in {
            return self.user.clone();
        }
        match (&self.pc, &self.client_id) {
            (Some(pc), _) => Some(format!("{CLIENT_TOKEN_PREFIX}{}", pc.id)),
            (None, Some(id)) => Some(format!("{CLIENT_TOKEN_PREFIX}{id}")),
            (None, None) => self.user.clone(),
        }
    }

    /// The protocol's view.
    pub fn session(&self) -> SiteSession {
        SiteSession {
            access: self.access,
            user: self.user.clone(),
            role: self.role.map(site_role),
            user_role: self.user_role.map(site_role),
            pc: self.pc.clone(),
            signed_in: self.signed_in,
            unlocked: self.unlocked.is_some(),
            unlock_seconds_left: self.unlocked.map(|d| d.as_secs_f64().ceil() as u64),
            session: None,
        }
    }
}

/// IDN's role as the protocol's.
pub fn site_role(r: Role) -> SiteRole {
    match r {
        Role::Viewer => SiteRole::Viewer,
        Role::Operator => SiteRole::Operator,
        Role::Admin => SiteRole::Admin,
    }
}

/// The protocol's role as IDN's.
pub fn idn_role(r: SiteRole) -> Role {
    match r {
        SiteRole::Viewer => Role::Viewer,
        SiteRole::Operator => Role::Operator,
        SiteRole::Admin => Role::Admin,
    }
}

fn our_mode(m: IdnJoinMode) -> JoinMode {
    match m {
        IdnJoinMode::Approval => JoinMode::Approval,
        IdnJoinMode::CodeOrApproval => JoinMode::CodeOrApproval,
        IdnJoinMode::CodeAndApproval => JoinMode::CodeAndApproval,
    }
}

/// The least role that may have a token with `scope`: viewers `read`; operators `control`,
/// `bus:<bus>` and `iem:<mix>` (as the Site Manager's own token command allows). `None`: not
/// a scope.
pub fn scope_role(scope: &str) -> Option<Role> {
    let named = |p: &str| {
        scope
            .strip_prefix(p)
            .is_some_and(|n| !n.is_empty() && n.len() <= 64 && !n.contains(char::is_whitespace))
    };
    match scope {
        "read" => Some(Role::Viewer),
        "control" => Some(Role::Operator),
        _ if named("bus:") || named("iem:") => Some(Role::Operator),
        _ => None,
    }
}

/// The PC role as IDN's.
pub fn pc_role(r: PcRole) -> Role {
    idn_role(r.site_role())
}

/// An admin password this API accepts: [`protocol::ADMIN_PASSWORD_MIN_CHARS`] characters or
/// more (at most 256), no control characters.
pub fn valid_admin_password(p: &str) -> Result<(), ApiError> {
    let n = p.chars().count();
    if !(protocol::ADMIN_PASSWORD_MIN_CHARS..=256).contains(&n) || p.chars().any(char::is_control) {
        return Err(api_err(
            ErrorCode::BadRequest,
            format!(
                "the admin password is {} to 256 characters, without control characters",
                protocol::ADMIN_PASSWORD_MIN_CHARS
            ),
        ));
    }
    Ok(())
}

/// An Argon2id hash of `secret` (PHC string).
fn hash_secret(secret: &str) -> Result<String, ApiError> {
    use argon2::password_hash::{PasswordHasher, SaltString};
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?;
    let salt =
        SaltString::encode_b64(&salt).map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?;
    argon2::Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))
}

/// `secret` matches `hash` (from [`hash_secret`]).
fn verify_secret(hash: &str, secret: &str) -> bool {
    use argon2::password_hash::{PasswordHash, PasswordVerifier};
    PasswordHash::new(hash).is_ok_and(|h| {
        argon2::Argon2::default()
            .verify_password(secret.as_bytes(), &h)
            .is_ok()
    })
}

use vesper_core::idn::busy;
pub use vesper_core::idn::from_idn;

fn api_err(code: ErrorCode, msg: impl Into<String>) -> ApiError {
    ApiError::new(code, msg)
}

fn not_running() -> ApiError {
    api_err(
        ErrorCode::Unavailable,
        "this server isn't running the site's Site Manager: turn the site on in its site settings first",
    )
}

/// Events kept for `GET /api/v1/site/events`.
const RECENT_EVENTS: usize = 200;
/// Sign-in attempts allowed per address per minute.
const SIGN_INS_PER_MINUTE: usize = 5;
/// Wrong admin passwords in a row before a PC is locked out.
pub const PASSWORD_TRIES: u32 = 5;
/// The longest admin password lockout.
pub const PASSWORD_LOCKOUT_MAX: Duration = Duration::from_secs(15 * 60);
/// At most this many sessions live at once (the oldest idle one goes first).
const SESSIONS_MAX: usize = 1024;
/// A device asked to restart that isn't back after this long is shown as it is.
const RESTART_GRACE: Duration = Duration::from_secs(120);
/// The audit file is trimmed to the newest [`AUDIT_KEEP`] lines past this many.
const AUDIT_MAX: usize = 50_000;
const AUDIT_KEEP: usize = 40_000;

struct State {
    stored: Stored,
    /// Why the module isn't running although enabled.
    error: Option<String>,
    /// Why the running module serves no API (its port taken by another program).
    api_error: Option<String>,
    /// Codes issued through this API, by id: shown until used, expired or burned.
    held_codes: BTreeMap<u64, String>,
    /// Join codes made for Launchers' display boxes (`launchers`), by machine ID: the one
    /// still waiting is taken back when the machine asks again.
    launcher_codes: HashMap<String, u64>,
    /// Devices asked to restart: since when, and whether they were seen offline since.
    restarting: HashMap<String, (Instant, bool)>,
    /// The approval window as last told (`siteChanged` `status` when it opens or closes).
    pairing_open: bool,
    /// When the server last opened the approval window for its own IDN Node
    /// ([`Site::admit_own_node`]).
    own_window_at: Option<Instant>,
    /// When the server approved its own Node's join request ([`Site::admit_own_node`]), and the
    /// checks it was a device since: for [`SiteConfig::own_node_reopen`] no other window or
    /// code for it, whatever its site state or the join mode do meanwhile; forgotten once it
    /// was a device [`joins::OWN_NODE_SETTLED`] checks running (a Node that has just taken its
    /// certificate may briefly not show as one).
    own_approved_at: Option<(Instant, u32)>,
    /// The window open now is the server's own for its Node, until when (an admin opening or
    /// closing it takes it over, and it is no longer the server's once seen closed or past
    /// that time: the server then leaves it alone).
    own_window: Option<Instant>,
    /// The windows the server opened for its own Node without the Node getting in, and what
    /// they were for (its fingerprint, its site state, the join mode): after
    /// [`joins::OWN_NODE_TRIES`] the server stops opening them until that changes.
    own_window_tries: (u32, String),
    /// Why the server stopped opening the window for its own Node (`IdnNodeStatus`).
    own_node_problem: Option<String>,
    /// The join code the server gave its own Node on a site whose join mode needs one: its
    /// id, and when the server takes it back if still unused ([`Site::admit_own_node`]).
    own_code: Option<(u64, Instant)>,
    recent: VecDeque<SiteEvent>,
    /// The sessions ([`access`]) by their token.
    sessions: HashMap<String, Session>,
    /// Wrong admin passwords per PC (or key).
    password_tries: HashMap<String, Tries>,
    /// Minted pairing codes waiting ([`pcs`]), by id.
    minted: BTreeMap<u64, pcs::Minted>,
    /// The last minted code's id.
    minted_next: u64,
    /// The membership's state as last told (`siteChanged` `membership`).
    membership_seen: MembershipState,
    /// When the unused pairing keys were last looked for.
    key_sweep: Option<Instant>,
    /// When starting the Site Manager last failed (tried again after
    /// [`SiteConfig::start_retry`]).
    start_failed: Option<Instant>,
}

/// A session: one Oriel window or browser tab of a PC, unlocked or signed in.
#[derive(Clone, Debug)]
struct Session {
    /// The PC it is on.
    pc: String,
    /// Signed in as this user (`users`); `None`: unlocked with the admin password.
    user: Option<String>,
    /// Its last activity: for an unlock its last admin action, for a sign-in its last
    /// request.
    last: Instant,
    /// Signed in with the admin password from a computer that isn't paired ([`login`]): that
    /// computer's name (its `pc` is then an id of its own).
    login: Option<String>,
}

/// A PC's wrong admin passwords.
#[derive(Default)]
struct Tries {
    /// In a row, since the last lockout.
    wrong: u32,
    /// Lockouts so far (each doubles the next).
    lockouts: u32,
    /// Locked out until then.
    until: Option<Instant>,
}

/// The site module (see the module docs).
pub struct Site {
    me: Weak<Site>,
    cfg: SiteConfig,
    file: PathBuf,
    idn_dir: PathBuf,
    audit_file: PathBuf,
    events: broadcast::Sender<Arc<ServerMessage>>,
    handle: RwLock<Option<Arc<host::Handle>>>,
    /// Counts the stops begun and wakes what waits on the running Site Manager (a call to a
    /// machine over its link): a stop isn't held up by them.
    stops: (std::sync::atomic::AtomicU64, tokio::sync::Notify),
    /// A stopped Site Manager something still held when its stop gave up waiting is being
    /// stopped in the background (once its last holder lets go): no new one is started over
    /// it until that has ended.
    stopping: Arc<AtomicBool>,
    state: Mutex<State>,
    /// Serializes start and stop.
    lifecycle: Mutex<()>,
    /// The event thread of the running Site Manager: its stop flag and itself.
    pump: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
    audit_lock: Mutex<()>,
    sign_ins: Mutex<crate::auth::PerIp>,
    /// Serializes admin password checks, so passwords sent at once are counted before the
    /// next is tried.
    password_check: Mutex<()>,
    /// Sign-ins with the admin password waiting for their answers ([`login`]).
    logins: Mutex<login::Logins>,
    /// This server's name (its enrollment's name in another site: `<name> (Vesper)`).
    name: String,
    /// `<data>/machine/site-member/`: this server's identity as a machine of another site.
    member_dir: PathBuf,
    member: RwLock<Option<Arc<Member>>>,
    /// This server's LAN addresses ([`SiteConfig::lan_hosts`] at first).
    lan_hosts: Mutex<Vec<String>>,
    /// Serializes joins and leaves.
    membership_lock: Mutex<()>,
    /// The server is stopping: the tick does nothing more.
    closing: AtomicBool,
    /// Counts each change of what checks site keys here (the Site Manager's handle put in
    /// or taken, the membership of another site set or dropped), bumped while its lock is
    /// held ([`Site::key_checkers`]).
    checkers: std::sync::atomic::AtomicU64,
    /// Wrong phone pairing codes of late, by address ([`phones`]).
    phone_tries: Mutex<phones::Tries>,
    /// Counts the changes of the site's phones ([`Site::phones_watch`]).
    phones_changed: tokio::sync::watch::Sender<u64>,
    /// Clients' pairings waiting for approval ([`pairing`]).
    pairings: Mutex<pairing::Pairings>,
    /// At a relay: the pairing code the site gave it ([`pairing::RelayCode`]).
    relay_code: Mutex<pairing::RelayCode>,
    /// Serializes asking the site for it.
    relay_fetch: Mutex<()>,
    /// The pause of storage transfers made for a service ([`auto_hold`]).
    auto_hold: Mutex<auto_hold::AutoHold>,
    /// The Google sign-in a restore without a recovery file uses ([`restore`]).
    restore_drive: Mutex<restore::DriveSignIn>,
    /// The searches of a cloud place begun, counted: a later one takes over ([`Site::restore_found`]).
    restore_looks: std::sync::atomic::AtomicU64,
    /// Serializes approving relayed pairings typed with the right code.
    coded_approvals: Mutex<()>,
    /// The fingerprints of this box's own services in its site (the Codex,
    /// the Codex's `codex::member`): not "other machines" of the site.
    own_services: Mutex<BTreeSet<String>>,
    /// This server's own IDN Node ([`Site::note_own_node`]).
    own_node: Mutex<Option<String>>,
    /// Serializes marking pairing relays ([`relays`]); holds the Vesper boxes approved here
    /// and not enrolled yet (by fingerprint).
    relay_marking: Mutex<BTreeSet<String>>,
    /// The machine's IDN Node as the server has it (`SiteStatus.idnNode`), set by the server
    /// ([`Site::report_idn_node`]).
    idn_node: RwLock<Option<IdnNodeReport>>,
    /// The IDN Node this server hosts, named to its Site Manager (`host::Config::host`), set by
    /// the server ([`Site::report_host_node`]) and read at every start of the Site Manager.
    host_node: RwLock<Option<HostNodeReport>>,
    /// Tells that hosted Node which Site Manager runs beside it, set by the server
    /// ([`Site::report_own_site_manager`]): called after each start of the Site Manager that
    /// named the Node as its host, and with `None` at its stop.
    own_site_manager: RwLock<Option<OwnSiteManagerHook>>,
    /// The hosted Node was told the running Site Manager is its own (IDN's
    /// `set_own_site_manager`): it is in the site with no code or approval, so the server's own
    /// join steps for it ([`Site::admit_own_node`]) aren't needed.
    own_node_told: AtomicBool,
    /// PC rows' names owed to their machines' IDN Nodes, by row ([`machine_names`]).
    pc_names: Mutex<HashMap<String, machine_names::Owed>>,
    /// Held while PC names are given to Nodes: one naming at a time ([`machine_names`]).
    pc_naming: Mutex<()>,
    /// Remote access: its settings, tokens and the Vesper API's link handler ([`remote`]).
    remote: Mutex<remote::Remote>,
    /// Fills in how much is wrong on each machine, set by the server
    /// ([`Site::report_faults`]).
    faults: RwLock<Option<FaultsReport>>,
    /// The alerts somebody acknowledged ([`acknowledged`]).
    acknowledged: Mutex<acknowledged::Acknowledged>,
}

/// Fills [`protocol::SiteDevice::faults`] of a devices list that an app reads. Blocking
/// allowed, but not on another machine.
pub type FaultsReport = Arc<dyn Fn(&mut [protocol::SiteDevice]) + Send + Sync>;

/// Reads the machine's IDN Node's status for `SiteStatus.idnNode` (blocking allowed: the
/// status is read on a blocking thread).
pub type IdnNodeReport = Arc<dyn Fn() -> protocol::IdnNodeStatus + Send + Sync>;

/// The IDN Node the server hosts in its process, for its Site Manager (`host::Config::host`):
/// its device key (SPKI, hex) and its name (empty: not known, this server's name is given).
/// `None`: the server hosts no Node (none on the machine, or a client of another program's).
/// Blocking allowed (read on the thread that starts the Site Manager).
pub type HostNodeReport = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

/// Tells the IDN Node the server hosts which Site Manager runs beside it (IDN's
/// `idn_node::host::Handle::set_own_site_manager`): the Site Manager's folder and its Discovery
/// Server's address (`HOST:PORT`), or `None` once it stopped. `Err`: the Node isn't hosted
/// here (any more). Blocking allowed (called on the thread that starts or stops the Site
/// Manager).
pub type OwnSiteManagerHook =
    Arc<dyn Fn(Option<(&Path, &str)>) -> Result<(), String> + Send + Sync>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes a file atomically and durably (flushed before and after the rename): a power cut
/// leaves the old file or the new one.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    vesper_core::fs::write_atomic(path, bytes)
}

impl Site {
    /// Loads this server's part of the site from `<data>/machine/` (nothing is started).
    /// `name`: this server's name.
    pub fn load(
        data_dir: &Path,
        name: &str,
        cfg: SiteConfig,
        events: broadcast::Sender<Arc<ServerMessage>>,
    ) -> anyhow::Result<Arc<Site>> {
        let machine = data_dir.join("machine");
        let file = machine.join("site.json");
        let mut stored = match std::fs::read(&file) {
            Ok(b) => match serde_json::from_slice::<Stored>(&b) {
                Ok(s) => s,
                // Damaged (a power cut, a disk fault): the server still starts. The site
                // itself is the Site Manager's (its own folder); what is lost here is this
                // server's part: the PCs, the admin password, a membership of another site.
                Err(e) => {
                    let s = Stored::after_damage(&file, &e);
                    // Saved now: with no file at the next start, it would start open.
                    if let Err(e) = serde_json::to_vec_pretty(&s)
                        .map_err(std::io::Error::other)
                        .and_then(|b| write_atomic(&file, &b))
                    {
                        tracing::error!("writing {}: {e}", file.display());
                    }
                    s
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stored::default(),
            Err(e) => return Err(anyhow::anyhow!("reading {}: {e}", file.display())),
        };
        if !stored.enabled && stored.member.is_none() {
            // Every server is in a site: one not in another's runs its own.
            tracing::warn!(
                "this server's Site Manager was off without another site to be in: it runs its own site again"
            );
            stored.enabled = true;
        }
        let audit_file = machine.join("site-audit.jsonl");
        trim_audit(&audit_file);
        let auto_hold = auto_hold::AutoHold::of(stored.auto_pause);
        Ok(Arc::new_cyclic(|me| Site {
            me: me.clone(),
            lan_hosts: Mutex::new(cfg.lan_hosts.clone()),
            cfg,
            file,
            idn_dir: machine.join("site-manager"),
            audit_file,
            events,
            handle: RwLock::new(None),
            stops: (
                std::sync::atomic::AtomicU64::new(0),
                tokio::sync::Notify::new(),
            ),
            stopping: Arc::new(AtomicBool::new(false)),
            state: Mutex::new(State {
                stored,
                error: None,
                api_error: None,
                held_codes: BTreeMap::new(),
                launcher_codes: HashMap::new(),
                restarting: HashMap::new(),
                pairing_open: false,
                own_window_at: None,
                own_approved_at: None,
                own_window: None,
                own_window_tries: (0, String::new()),
                own_node_problem: None,
                own_code: None,
                recent: VecDeque::new(),
                sessions: HashMap::new(),
                password_tries: HashMap::new(),
                minted: BTreeMap::new(),
                minted_next: 0,
                membership_seen: MembershipState::None,
                key_sweep: None,
                start_failed: None,
            }),
            lifecycle: Mutex::new(()),
            pump: Mutex::new(None),
            audit_lock: Mutex::new(()),
            sign_ins: Mutex::new(crate::auth::PerIp::default()),
            password_check: Mutex::new(()),
            logins: Mutex::new(login::Logins::default()),
            name: name.to_string(),
            member_dir: machine.join("site-member"),
            member: RwLock::new(None),
            membership_lock: Mutex::new(()),
            closing: AtomicBool::new(false),
            checkers: std::sync::atomic::AtomicU64::new(0),
            phone_tries: Mutex::default(),
            phones_changed: tokio::sync::watch::Sender::new(0),
            pairings: Mutex::new(pairing::Pairings::default()),
            relay_code: Mutex::new(pairing::RelayCode::default()),
            relay_fetch: Mutex::new(()),
            auto_hold: Mutex::new(auto_hold),
            restore_drive: Mutex::default(),
            restore_looks: Default::default(),
            coded_approvals: Mutex::new(()),
            own_services: Mutex::new(BTreeSet::new()),
            own_node: Mutex::new(None),
            relay_marking: Mutex::new(BTreeSet::new()),
            idn_node: RwLock::new(None),
            host_node: RwLock::new(None),
            own_site_manager: RwLock::new(None),
            own_node_told: AtomicBool::new(false),
            pc_names: Mutex::new(HashMap::new()),
            pc_naming: Mutex::new(()),
            remote: Mutex::new(remote::Remote::load(&machine)),
            faults: RwLock::new(None),
            acknowledged: Mutex::new(acknowledged::Acknowledged::load(&machine)),
        }))
    }

    /// The module's configuration.
    pub fn config(&self) -> &SiteConfig {
        &self.cfg
    }

    /// The Site Manager's folder.
    pub fn idn_dir(&self) -> &Path {
        &self.idn_dir
    }

    fn save(&self, st: &State) {
        let res = serde_json::to_vec_pretty(&st.stored)
            .map_err(std::io::Error::other)
            .and_then(|b| write_atomic(&self.file, &b));
        if let Err(e) = res {
            tracing::error!("writing {}: {e}", self.file.display());
        }
    }

    /// The running Site Manager.
    pub fn handle(&self) -> Option<Arc<host::Handle>> {
        self.handle
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn running(&self) -> Result<Arc<host::Handle>, ApiError> {
        self.handle().ok_or_else(not_running)
    }

    fn send(&self, m: ServerMessage) {
        let _ = self.events.send(Arc::new(m));
    }

    /// Tells clients that parts of the site's state changed.
    pub fn changed(&self, parts: impl IntoIterator<Item = SitePart>) {
        let parts: Vec<SitePart> = parts
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !parts.is_empty() {
            self.send(ServerMessage::SiteChanged { parts });
        }
    }
}

/// The event thread of a running Site Manager: waits for its events and hands them to the
/// site until told to stop (it notices within `wait`) or the site is gone.
fn event_thread(
    site: Weak<Site>,
    h: Arc<host::Handle>,
    stop: Arc<AtomicBool>,
    mut since: u64,
    wait: Duration,
) {
    while !stop.load(Ordering::Relaxed) {
        let batch = h.events_wait(since, wait);
        let Some(site) = site.upgrade() else { break };
        since = batch.next;
        // A batch that came in as the site stops is still taken (a machine seen just before a
        // shutdown keeps its last-seen time).
        if batch.missed || !batch.events.is_empty() {
            site.take_events(batch);
        }
    }
    // What happened after the last wait, up to the stop: taken too, without waiting.
    if let Some(site) = site.upgrade() {
        let batch = h.events(since);
        if batch.missed || !batch.events.is_empty() {
            site.take_events(batch);
        }
    }
}

/// The site has an admin user. An error: the users can't be read just now, so nobody knows.
fn has_admin_user(users: &Users) -> std::io::Result<bool> {
    Ok(users.try_list()?.iter().any(|(_, r)| *r == Role::Admin))
}

/// `409` with `without` while the site has no admin user.
fn needs_admin_user(users: &Users, without: &str) -> Result<(), ApiError> {
    match has_admin_user(users) {
        Ok(true) => Ok(()),
        Ok(false) => Err(api_err(ErrorCode::Conflict, without)),
        Err(e) => Err(busy(&format!("the site's users can't be read: {e}"))),
    }
}

/// `429` for a PC locked out of admin password tries for `left`.
fn locked_out(left: Duration) -> ApiError {
    api_err(
        ErrorCode::RateLimited,
        format!(
            "too many wrong admin passwords; try again in {} s",
            left.as_secs_f64().ceil().max(1.0) as u64
        ),
    )
}

/// A user with its revision.
fn user_entry(name: &str, role: Role) -> SiteUser {
    let role = site_role(role);
    SiteUser {
        name: name.to_string(),
        role,
        revision: vesper_core::change::revision(&(name, role)),
    }
}

fn audit_entry(v: &Value, source: SiteAuditSource) -> (u64, SiteAuditEntry) {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    // (The Site Manager's store adds `time_ms`; the link's own entries name a `kind`.)
    let at = v
        .get("at")
        .and_then(Value::as_u64)
        .or_else(|| v.get("time_ms").and_then(Value::as_u64).map(|ms| ms / 1000))
        .unwrap_or(0);
    (
        at,
        SiteAuditEntry {
            at: rfc3339(at),
            user: s("user"),
            peer: s("peer"),
            client: s("client"),
            action: match s("action") {
                a if a.is_empty() => s("kind"),
                a => a,
            },
            ok: v.get("ok").and_then(Value::as_bool).unwrap_or(true),
            error: v.get("error").and_then(Value::as_str).map(str::to_owned),
            detail: v.get("detail").cloned().unwrap_or(Value::Null),
            source,
        },
    )
}

/// Keeps the audit file to the newest [`AUDIT_KEEP`] lines once it passes [`AUDIT_MAX`].
fn trim_audit(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= AUDIT_MAX {
        return;
    }
    let mut keep = lines[lines.len() - AUDIT_KEEP..].join("\n");
    keep.push('\n');
    let tmp = path.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, keep)
        .and_then(|_| std::fs::rename(&tmp, path))
        .is_err()
    {
        tracing::warn!("trimming {} failed", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_files_dont_stop_the_server() {
        let data =
            std::env::temp_dir().join(format!("vesper-site-damaged-{}", uuid::Uuid::new_v4()));
        let machine = data.join("machine");
        std::fs::create_dir_all(&machine).unwrap();
        // As a power cut right after a save leaves it: zeros.
        std::fs::write(machine.join("site.json"), [0u8; 64]).unwrap();
        let (tx, _) = broadcast::channel(4);
        let site = Site::load(&data, "Booth", SiteConfig::off(), tx).expect("starts");
        let s = site.settings();
        assert_eq!(s.access, AccessSetup::Users, "never more open than it was");
        assert!(s.enabled);
        // Set up: the rolling code never gives admin after a damaged file.
        assert_eq!(site.rolling_role(), PcRole::Operator);
        // A paired client only reads, though the site has no admin user (D05-3), and a restart
        // keeps it so.
        let client = Access::Paired(auth::Client {
            id: "k1".into(),
            name: "Tablet".into(),
            session: None,
        });
        let ip: IpAddr = [192, 0, 2, 7].into();
        assert_eq!(site.actor(&client, ip).role, Some(Role::Viewer));
        assert_eq!(site.actor(&Access::Local, ip).role, Some(Role::Admin));
        drop(site);
        let (tx, _) = broadcast::channel(4);
        let site = Site::load(&data, "Booth", SiteConfig::off(), tx).expect("starts again");
        assert_eq!(site.settings().access, AccessSetup::Users);
        assert_eq!(site.actor(&client, ip).role, Some(Role::Viewer));
        assert_eq!(site.rolling_role(), PcRole::Operator);
        let names: Vec<String> = std::fs::read_dir(&machine)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("site.json.damaged-")),
            "site.json kept aside: {names:?}"
        );
        std::fs::remove_dir_all(&data).ok();
    }

    /// Lane N1 D: the Node this server hosts goes to its Site Manager as `Config::host` (its
    /// key, and its name or else the server's); none without a hosted Node.
    #[test]
    fn the_hosted_node_is_named_to_the_site_manager() {
        let data = std::env::temp_dir().join(format!("vesper-site-host-{}", uuid::Uuid::new_v4()));
        let (tx, _) = broadcast::channel(4);
        let site = Site::load(&data, "Booth", SiteConfig::off(), tx).expect("starts");
        assert_eq!(
            site.host_config(),
            None,
            "nothing reported: no Node of its own"
        );
        site.report_host_node(Arc::new(|| None));
        assert_eq!(
            site.host_config(),
            None,
            "a client of another program's Node"
        );
        site.report_host_node(Arc::new(|| Some(("ab12".repeat(16), "Stage Left".into()))));
        assert_eq!(
            site.host_config(),
            Some(("ab12".repeat(16), "Stage Left".into()))
        );
        site.report_host_node(Arc::new(|| Some(("cd34".repeat(16), " ".into()))));
        assert_eq!(
            site.host_config(),
            Some(("cd34".repeat(16), "Booth".into())),
            "no name known: the server's"
        );
        site.report_host_node(Arc::new(|| Some((String::new(), "Stage Left".into()))));
        assert_eq!(site.host_config(), None, "no key: nothing to name");
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn scopes_by_role() {
        assert_eq!(scope_role("read"), Some(Role::Viewer));
        assert_eq!(scope_role("control"), Some(Role::Operator));
        assert_eq!(scope_role("bus:main"), Some(Role::Operator));
        assert_eq!(scope_role("iem:3"), Some(Role::Operator));
        for bad in ["", "full", "bus:", "iem:", "bus:a b", "READ"] {
            assert_eq!(scope_role(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn idn_errors_map_to_statuses() {
        for (code, ours) in [
            (Code::NotAllowed, ErrorCode::Forbidden),
            (Code::NotSignedIn, ErrorCode::Forbidden),
            (Code::NotFound, ErrorCode::NotFound),
            (Code::MachineOffline, ErrorCode::Conflict),
            (Code::Timeout, ErrorCode::Unavailable),
            (Code::TooMany, ErrorCode::RateLimited),
            (Code::NoRoom, ErrorCode::InsufficientStorage),
            (Code::BadRequest, ErrorCode::BadRequest),
            (Code::Internal, ErrorCode::Internal),
        ] {
            let e = from_idn(code.why("its own words"));
            assert_eq!((e.code, e.message.as_str()), (ours, "its own words"));
        }
        // Busy says to try again, once.
        for (theirs, said) in [
            ("its own words", "its own words. Try again in a moment."),
            ("Busy: try again.", "Busy: try again."),
            ("", "The server is busy. Try again in a moment."),
        ] {
            let e = from_idn(Code::Busy.why(theirs));
            assert_eq!((e.code, e.message.as_str()), (ErrorCode::Unavailable, said));
        }
    }
}
