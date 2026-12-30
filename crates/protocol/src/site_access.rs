//! Site access and pairing (the contract; `README.md`, "Site access and pairing"): the PCs of
//! a site with their app keys and roles, the pairing codes that carry a role, the three access
//! setups, the admin password, the "not set up yet" flag, and the admin pass-through to the
//! server machine's Vesper Launcher.
//!
//! - **PCs** ([`SitePc`]): one row per PC in the site, with the keys its apps hold (its Vesper
//!   Launcher's machine key, and one key per app ([`PcApp`]: Oriel, Transept, Cantor)), its role
//!   ([`PcRole`]) and when it was last seen. Approving a Launcher's pairing makes them all at
//!   once; the Launcher holds the app keys until each app is installed and takes its own. A
//!   display box gets its Launcher key only. Oriel paired by itself (no Launcher) is a row with
//!   its Oriel key only. Remove revokes every key of the row.
//! - **Codes carry a role** ([`SitePairingCode`]): the server's rolling code (Admin until the
//!   site is set up, Operator after) and one-time codes an admin mints with a role.
//! - **Effective role**: [`AccessSetup`] decides it from the PC's role, an unlock with the
//!   admin password, or a signed-in user (a sign-in can only raise a session, never lower it).
//! - **Set up** ([`SiteSetupState`]): a new site isn't set up; the first PC paired while it
//!   isn't holds the setup until it is finished ([`FinishSetup`]).
//!
//! Roles keep IDN's spelling (`operator`, `admin`), as [`crate::SiteRole`].

use crate::{LauncherReport, SiteRole};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The admin password's least length, in characters.
pub const ADMIN_PASSWORD_MIN_CHARS: usize = 8;
/// How long a pairing code lasts (the rolling code and a minted one): 10 minutes.
pub const PAIRING_CODE_SECONDS: u64 = 600;
/// At most this many minted pairing codes wait at once (`409` for one more).
pub const MAX_MINTED_PAIRING_CODES: usize = 8;
/// An unlock with the admin password ends after this long without an admin action.
pub const UNLOCK_IDLE_SECONDS: u64 = 30 * 60;
/// The request header a session's token goes in, with the PC's key
/// (`SiteSession.session`): `X-Vesper-Session`.
pub const SESSION_HEADER: &str = "x-vesper-session";

/// How the site decides who may do its admin actions (the site setting `access`, chosen in the
/// setup wizard's second step and on Vesper Site Manager ▸ Security). Replaces the access levels `open`,
/// `pin` and `users` of `SiteAccess`.
///
/// The server machine itself (a trusted local request) is always the site's administrator.
/// A Launcher's machine key never acts on the site's routes, whatever the setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AccessSetup {
    /// Every paired PC acts as Admin, whatever its role (kept for when the setup changes).
    #[default]
    Open,
    /// A paired PC acts with its own role ([`PcRole`], Operator unless its code or its approval
    /// said Admin). "Unlock admin" with the site's admin password ([`AdminUnlock`]) raises that
    /// PC's session to Admin until it locks: on demand, or after [`UNLOCK_IDLE_SECONDS`]
    /// without an admin action. Needs the admin password set.
    OperatorPcs,
    /// People sign in with the site's users ([`crate::SiteSignIn`]). With nobody signed in a
    /// PC is view only (a Viewer, whatever its role); a signed-in user's role applies, raised
    /// to the PC's role when that is higher. Needs an admin user.
    Users,
}

impl AccessSetup {
    /// The value as on the wire (`open`, `operatorPcs`, `users`).
    pub fn as_str(self) -> &'static str {
        match self {
            AccessSetup::Open => "open",
            AccessSetup::OperatorPcs => "operatorPcs",
            AccessSetup::Users => "users",
        }
    }
}

/// A PC's role in the site: what its code (or its approval) gave it. Ordered.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "snake_case")]
pub enum PcRole {
    /// Runs the show; no site admin actions (with [`AccessSetup::OperatorPcs`] until unlocked).
    #[default]
    Operator,
    /// Everything.
    Admin,
}

impl PcRole {
    /// The site role it is.
    pub fn site_role(self) -> SiteRole {
        match self {
            PcRole::Operator => SiteRole::Operator,
            PcRole::Admin => SiteRole::Admin,
        }
    }
}

/// One of a PC's app keys (never the key itself).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PcKey {
    /// The key's id in the site (as in `GET /api/v1/site/api-keys`).
    pub key_id: String,
    /// Made (RFC 3339).
    pub created_at: String,
    /// Last used (RFC 3339), where told; absent: never used yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_used: Option<String>,
}

/// A Vesper app that holds a key of its own on each PC (`Oriel – <PC>`, `Site Manager – <PC>`,
/// `Transept – <PC>`, `Cantor – <PC>`): made with the PC's Launcher pairing, held by the Launcher and handed to the
/// app on that PC (`GET /launcher/v1/app-key/{app}`). Spelled `oriel`, `site-manager`,
/// `transept`, `cantor` on the wire and in paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PcApp {
    /// Vesper Oriel, the control app.
    Oriel,
    /// Vesper Site Manager, which looks after the site.
    #[serde(rename = "site-manager")]
    SiteManager,
    /// Vesper Transept, the livestream switcher's app.
    Transept,
    /// Cantor | Live, the sound desk's app (of the Vesper Cantor family).
    Cantor,
}

impl PcApp {
    /// Every app, in the order they are listed.
    pub const ALL: [PcApp; 4] = [
        PcApp::Oriel,
        PcApp::SiteManager,
        PcApp::Transept,
        PcApp::Cantor,
    ];

    /// Its id, as on the wire and in paths (`oriel`).
    pub fn as_str(self) -> &'static str {
        match self {
            PcApp::Oriel => "oriel",
            PcApp::SiteManager => "site-manager",
            PcApp::Transept => "transept",
            PcApp::Cantor => "cantor",
        }
    }

    /// Its name for people (`Oriel`); its keys are named `<name> – <PC>`.
    pub fn name(self) -> &'static str {
        match self {
            PcApp::Oriel => "Oriel",
            PcApp::SiteManager => "Site Manager",
            PcApp::Transept => "Transept",
            PcApp::Cantor => "Cantor | Live",
        }
    }

    /// The app with id `id` (`None`: no such app).
    pub fn parse(id: &str) -> Option<PcApp> {
        PcApp::ALL.into_iter().find(|a| a.as_str() == id)
    }
}

impl std::fmt::Display for PcApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where one of a PC's app keys stands ([`SitePcApp::state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AppKeyState {
    /// Made with the Launcher's pairing, held by the Launcher and never used yet: "not
    /// installed yet". Never revoked as unused while the PC's Launcher key lives.
    NotInstalled,
    /// The app uses it (or it was made for the app itself).
    InUse,
}

/// One of a PC's app keys ([`SitePc::apps`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SitePcApp {
    /// The app.
    pub app: PcApp,
    /// Its key, shared by everyone who uses the app on the PC.
    pub key: PcKey,
    /// Where it stands.
    pub state: AppKeyState,
}

/// A PC of the site (`GET /api/v1/site/pcs`): one row per PC, whichever of its apps paired.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SitePc {
    /// Its id: the Launcher's machine id (`LauncherReport.machineId`) for a PC paired by its
    /// Launcher; `pc-` and 16 hex digits for one paired by Oriel alone (or a browser).
    pub id: String,
    /// Its name (the Launcher's machine name, or the name Oriel paired with). Its keys are named
    /// after it: `Vesper Launcher – <name>`, `Oriel – <name>`, `Transept – <name>`,
    /// `Cantor – <name>`.
    pub name: String,
    /// Its role.
    pub role: PcRole,
    /// Its Vesper Launcher's machine key (update reports, packages, its join code and its app
    /// keys; nothing else).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub launcher: Option<PcKey>,
    /// Its app keys, in [`PcApp::ALL`]'s order (empty: a display box). A PC paired by Oriel
    /// alone has its Oriel key only.
    #[serde(default)]
    pub apps: Vec<SitePcApp>,
    /// Oriel in a web browser (its key lives a year).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub browser: bool,
    /// Paired through another server of the site (a relay): that server's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub via: Option<String>,
    /// When it paired first (RFC 3339).
    pub paired_at: String,
    /// When one of its keys was last used (RFC 3339), where told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_seen: Option<String>,
    /// It holds the site's setup ([`SiteSetupState::holder`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub setup_holder: bool,
    /// The answer to a rename only (`PUT /site/pcs/{id}`): each of its keys that kept its old
    /// name, `"<key id>: <why>"` (the PC is renamed anyway; the key goes on working).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub keys_not_renamed: Vec<String>,
}

/// `PUT /api/v1/site/pcs/{id}`: rename a PC (its keys are renamed with it) or change its role.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutPc {
    /// A new name (1 to 40 characters once trimmed, no control characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// A new role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<PcRole>,
}

/// Which pairing code it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PairingCodeKind {
    /// The server's rolling code: rotates when used, every 10 minutes, and after 10 wrong codes.
    /// At a relay, the code the site's Site Manager gives it (5 minutes).
    Rolling,
    /// A one-time code an admin minted with a role.
    Minted,
}

/// A pairing code and the role a PC paired with it gets (`GET /api/v1/site/pairing-code`,
/// `GET/POST /api/v1/site/pairing-codes`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SitePairingCode {
    /// 6 digits.
    pub code: String,
    /// The role it gives: the rolling code's is Admin until the site is set up, Operator after.
    pub role: PcRole,
    /// Rolling or minted.
    pub kind: PairingCodeKind,
    /// Seconds until it ends.
    pub expires_in_seconds: u64,
    /// A minted code's id (`DELETE /api/v1/site/pairing-codes/{id}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<u64>,
    /// A minted code's maker: the user, and the PC it was minted from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub made_by: Option<String>,
}

/// `POST /api/v1/site/pairing-codes`: mint a one-time pairing code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MintPairingCode {
    /// The role a PC paired with it gets.
    pub role: PcRole,
}

/// `POST /api/v1/site/pairings/{id}/approve` body (optional).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ApprovePairing {
    /// The PC's role (absent: Admin while the site isn't set up, Operator after).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<PcRole>,
}

/// A key handed over besides the caller's own: one of the PC's app keys, made with its
/// Launcher's pairing ([`PairedAppKey`] in `PairResponse.appKeys`) and re-issued with
/// `POST /api/v1/updates/launchers/{machineId}/app-key/{app}`. Shown once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PairedKey {
    /// The bearer token (`idn1.…`).
    pub token: String,
    /// The key's id in the site.
    pub key_id: String,
}

/// One of the PC's app keys made with its Launcher's pairing (`PairResponse.appKeys`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PairedAppKey {
    /// The app.
    pub app: PcApp,
    /// Its key.
    pub key: PairedKey,
}

/// One of the PC's app keys as the Launcher on that PC hands it to the app (the Launcher's
/// local API, `GET /launcher/v1/app-key/{app}`, and `POST /launcher/v1/app-key/{app}/reissue`
/// after the site refused it). Only for this machine's programs; `404` when this PC isn't in a
/// site or holds no key for the app (a display box).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppKeyHandoff {
    /// The app the key is for.
    pub app: PcApp,
    /// The site's id.
    pub site_id: String,
    /// The site's name.
    pub site_name: String,
    /// The site's server (`ServerInfo.id`).
    pub server_id: String,
    /// The site's server's address, `http://<host>:<port>`.
    pub base_url: String,
    /// This PC's row in the site ([`SitePc::id`]).
    pub pc_id: String,
    /// The key.
    pub key: PairedKey,
}

/// The PC a request comes from (`SiteSession.pc`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionPc {
    /// Its id ([`SitePc::id`]).
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its role.
    pub role: PcRole,
}

/// Who holds a site's setup while it isn't set up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetupHolder {
    /// The PC ([`SitePc::id`]); absent: the server machine itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pc_id: Option<String>,
    /// Its name, for "being set up from <name>".
    pub name: String,
}

/// Whether the site is set up (`SiteStatus.setup`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteSetupState {
    /// Set up ([`FinishSetup`]). Until then the rolling code gives Admin.
    pub set_up: bool,
    /// Not set up yet: who holds the setup (the first PC paired since; absent: nobody yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub holder: Option<SetupHolder>,
    /// This request's PC holds it (or this is the server machine itself, which may always set
    /// the site up).
    #[serde(default)]
    pub you_hold: bool,
}

/// `POST /api/v1/site/setup`: the setup wizard's last step (Access setup + admin password):
/// sets the access setup and the admin password, and marks the site set up, in one go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FinishSetup {
    /// The access setup.
    pub access: AccessSetup,
    /// The admin password ([`ADMIN_PASSWORD_MIN_CHARS`] or more). Needed for
    /// [`AccessSetup::OperatorPcs`] unless one is set already; optional otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub admin_password: Option<String>,
}

/// `PUT /api/v1/site/admin-password`: choose the site's admin password. Stored only as a hash,
/// never shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetAdminPassword {
    /// The password now: needed when one is set, except in a trusted local request on the
    /// server machine (the reset: the Launcher on that PC, or
    /// `vesper-launcher admin-password reset`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current: Option<String>,
    /// The new password ([`ADMIN_PASSWORD_MIN_CHARS`] or more).
    pub password: String,
}

/// `POST /api/v1/site/unlock`: unlock admin on this PC with the site's admin password
/// ([`AccessSetup::OperatorPcs`]). Replaces `SiteUnlock {pin}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AdminUnlock {
    /// The admin password.
    pub password: String,
}

/// `GET /api/v1/server-machine`: the products and services of the Vesper Launcher on the site
/// server's own machine, for Vesper Site Manager (admins).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ServerMachineStatus {
    /// The machine's Launcher answered.
    pub reachable: bool,
    /// Why not, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Its report: the products, their versions and states, the machine's health.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub launcher: Option<LauncherReport>,
}

/// `POST /api/v1/server-machine/actions`: what the server machine's Launcher is asked to do
/// (admins; uninstalling the Vesper server itself only in a trusted local request).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServerMachineAction {
    /// Restart a Vesper service (a product the Launcher runs).
    Restart {
        /// The product.
        product: String,
    },
    /// Install a product the machine doesn't have, at `version`.
    Install {
        /// The product.
        product: String,
        /// The version.
        version: String,
    },
    /// Update an installed product to `version`.
    Update {
        /// The product.
        product: String,
        /// The version.
        version: String,
    },
    /// Uninstall a product (`vesper`, the server itself: trusted local only).
    Uninstall {
        /// The product.
        product: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s<T: Serialize>(v: &T) -> String {
        serde_json::to_string(v).unwrap()
    }

    #[test]
    fn wire_spelling() {
        assert_eq!(s(&AccessSetup::OperatorPcs), "\"operatorPcs\"");
        assert_eq!(s(&PcRole::Admin), "\"admin\"");
        assert_eq!(s(&AppKeyState::NotInstalled), "\"notInstalled\"");
        for a in PcApp::ALL {
            assert_eq!(s(&a), format!("\"{a}\""));
            assert_eq!(PcApp::parse(a.as_str()), Some(a));
        }
        assert_eq!(PcApp::parse("cantor"), Some(PcApp::Cantor));
        assert_eq!(PcApp::parse("site-manager"), Some(PcApp::SiteManager));
        assert_eq!(PcApp::parse("mosaic"), None);
        let keys: std::collections::BTreeMap<PcApp, u8> = [(PcApp::Transept, 2)].into();
        assert_eq!(s(&keys), r#"{"transept":2}"#, "an app is a map key too");
        assert_eq!(
            s(&ServerMachineAction::Uninstall {
                product: "vesper".into()
            }),
            r#"{"type":"uninstall","product":"vesper"}"#
        );
        assert!(PcRole::Admin > PcRole::Operator);
        assert_eq!(PcRole::default(), PcRole::Operator);
        assert_eq!(AccessSetup::default(), AccessSetup::Open);
        for a in [
            AccessSetup::Open,
            AccessSetup::OperatorPcs,
            AccessSetup::Users,
        ] {
            assert_eq!(s(&a), format!("\"{}\"", a.as_str()));
        }
    }
}

/// `POST /api/v1/site/admin-login` → this: a sign-in with the site's admin password from a
/// computer that isn't paired, without sending the password (`vesper-login`: SPAKE2 over its
/// Argon2id hash). Byte strings are hex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AdminLoginOffer {
    /// This sign-in, for one answer within a minute.
    pub login_id: String,
    /// How the password is hashed: the salt (as in the hash string) and the costs.
    pub salt: String,
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes.
    pub passes: u32,
    /// Lanes.
    pub lanes: u32,
    /// The server's half of the exchange.
    pub message: String,
}

/// `POST /api/v1/site/admin-login/{loginId}`: the client's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AdminLoginProof {
    /// The client's half of the exchange.
    pub message: String,
    /// Its proof that it knows the password.
    pub proof: String,
    /// The computer's name, for the audit.
    pub client_name: String,
}

/// The server's answer to a right [`AdminLoginProof`]: the session is open, under the token both
/// sides derived (`Authorization: Bearer`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AdminLoginDone {
    /// The server's proof that it knows the password's hash.
    pub proof: String,
}
