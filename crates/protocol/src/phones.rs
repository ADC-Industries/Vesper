//! The site's phones (`/api/v1/phones…`): people's phones paired with the site, once, for every
//! program that has something for them. See the README, "The site's phones".
//!
//! - **The site keeps who a phone is**: its name, its credential, its expiry, whether it is
//!   archived. A phone pairs with a code (typed, or the QR code's link) at `POST /phones/enrol`
//!   and gets a credential that opens `POST /phones/session`, its mix socket and nothing else.
//! - **It is a phone with the app, or a browser** ([`PhoneKind`]): a tablet or phone that opens
//!   the server's mix page to set an in-ear pack ([`crate::packs`]).
//! - **A program gives it something to do**: today the sound desk (Cantor | Live: in-ear mixes,
//!   talkback). The session answers what every program gives the phone now; a program that
//!   isn't running gives nothing, and the session is as good as ever.
//! - **Each phone is its own name in the site**, `phone:<id>` (never a site user): the tokens
//!   it gets are issued to that name.

use crate::PhonePack;
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

/// The most phones a site pairs (archived ones counted).
pub const PHONES_MAX: usize = 64;

/// A phone's name, at most this many characters.
pub const PHONE_MAX_NAME: usize = 64;

/// A pairing code's characters (no 0, 1, I, O).
pub const PHONE_CODE_ALPHABET: &str = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// A pairing code's length.
pub const PHONE_CODE_LEN: usize = 10;

/// A pairing code is good this long, seconds (24 hours).
pub const PHONE_CODE_SECONDS: u64 = 24 * 3600;

/// Wrong pairing codes taken a minute from one address before the rest are refused (`429`).
pub const PHONE_ENROL_PER_MINUTE: u32 = 5;

/// A phone's name in the site is this and its id.
pub const PHONE_USER_PREFIX: &str = "phone:";

/// Phone `id`'s own name in the site: `phone:<id>`.
pub fn phone_user(id: &str) -> String {
    format!("{PHONE_USER_PREFIX}{id}")
}

/// What a phone of the site is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PhoneKind {
    /// A phone with the app: in-ear mixes, talkback.
    #[default]
    Phone,
    /// A phone or tablet's browser on the server's mix page ([`crate::MIX_PAGE`]): it sets an
    /// in-ear pack's mix, and has no sound of its own.
    Browser,
}

/// Where a phone is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PhoneState {
    /// Added: its pairing code waits to be used.
    #[default]
    Pending,
    /// Paired.
    Active,
    /// Off and kept: its credential is refused until it is reactivated (the same credential,
    /// no new pairing).
    Archived,
}

/// What happens to a phone when its expiry date passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PhoneExpiry {
    /// Archived (off, kept, can be reactivated).
    #[default]
    Archive,
    /// Removed.
    Delete,
}

/// One in-ear mix a phone may use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhoneMix {
    /// The mix's id.
    pub mix: String,
    /// Its name.
    pub name: String,
}

/// One phone of the site.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Phone {
    /// Its id.
    pub id: String,
    /// Its name, as people named it.
    pub name: String,
    /// Its own name in the site (`phone:<id>`).
    pub user: String,
    /// The app, or a browser.
    #[serde(default)]
    pub kind: PhoneKind,
    /// Waiting for its code, paired or archived.
    pub state: PhoneState,
    /// When it was added, ms since 1970.
    pub created_ms: u64,
    /// When it last paired, ms since 1970 (absent: it never did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub paired_ms: Option<u64>,
    /// Pending: when its pairing code stops working, ms since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code_expires_ms: Option<u64>,
    /// When it expires, ms since 1970 (absent: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expires_ms: Option<u64>,
    /// What its expiry does.
    #[serde(default)]
    pub on_expiry: PhoneExpiry,
    /// What the phone said it is when it paired ("Android 14 / Pixel 8").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    /// When it was last heard of (it paired, asked for a session, or was connected), ms since
    /// 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_seen_ms: Option<u64>,
    /// A program has it on now (it listens to a mix or talks).
    #[serde(default)]
    pub connected: bool,
    /// The in-ear mixes it was given in Cantor | Live (`null`: not known now, the sound desk
    /// isn't running).
    #[serde(default)]
    pub mixes: Option<Vec<PhoneMix>>,
    /// The in-ear packs it may set, given in Cantor | Live (`null`: not known now).
    #[serde(default)]
    pub packs: Option<Vec<PhonePack>>,
}

/// `POST /api/v1/phones` (operators): a new phone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddPhone {
    /// Its name (absent: "New phone 3").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// The app (absent), or a browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<PhoneKind>,
}

fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `PATCH /api/v1/phones/{id}` (admins): what is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchPhone {
    /// Its name (1 to [`PHONE_MAX_NAME`] characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its expiry, ms since 1970 (`null`: never).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional, type = "number | null")]
    pub expires_ms: Option<Option<u64>>,
    /// What its expiry does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on_expiry: Option<PhoneExpiry>,
}

/// `POST /api/v1/phones` and `POST /api/v1/phones/{id}/code`: a pairing code for a phone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhonePairing {
    /// The phone, pending.
    pub phone: Phone,
    /// The code to type, `XXXXX-XXXXX` (shown once; any case, with or without the dash).
    pub code: String,
    /// What the QR code holds: `vesper-herald://pair?server=HOST:PORT&code=CODE`, for a
    /// browser the mix page's address, `http://HOST:PORT/mix/#CODE`.
    pub link: String,
    /// The link as a QR code (an SVG document).
    pub qr_svg: String,
    /// When the code stops working, ms since 1970.
    pub expires_ms: u64,
}

/// `POST /api/v1/phones/enrol` (the phone; no key): the pairing code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhoneEnrol {
    /// The code (any case, with or without the dash).
    pub code: String,
    /// What the phone is ("Android 14 / Pixel 8"), for people to tell it apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
}

/// The answer to [`PhoneEnrol`]: the phone's credential (shown once: keep it in the phone's
/// protected storage).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhoneEnrolled {
    /// The phone's id.
    pub phone_id: String,
    /// Its name.
    pub name: String,
    /// What it was added as.
    #[serde(default)]
    pub kind: PhoneKind,
    /// `vph1.<id>.<secret>`: `Authorization: Bearer` on `POST /phones/session` (a phone's) and
    /// `?token=` on `GET /phones/packs`. It opens nothing else.
    pub credential: String,
}

/// `POST /api/v1/phones/session` (the phone, `Authorization: Bearer <credential>`): what the
/// phone has now. Tokens live 12 hours at most: ask again before `expires_ms`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhoneSession {
    /// The phone's id.
    pub phone_id: String,
    /// Its name.
    pub name: String,
    /// Its own name in the site: who its tokens are issued to.
    pub user: String,
    /// The site CA certificate, PEM: what the phone pins on every connection to the site's
    /// machines.
    pub site_ca: String,
    /// The site CA's fingerprint (64 hex digits, as the site shows it), to compare.
    pub site_ca_fingerprint: String,
    /// The Site Manager's `GET /api/v1/voice` answer: where IDN Voice is.
    #[ts(type = "unknown")]
    pub voice: serde_json::Value,
    /// A site token for IDN Voice (`app:voice`, `read`).
    pub voice_token: String,
    /// When the first of the session's tokens ends, ms since 1970.
    pub expires_ms: u64,
    /// What the sound desk gives it: nothing (`running` false, no mixes) while the desk is off
    /// or can't be reached.
    pub desk: PhoneDesk,
}

/// What the sound desk (Cantor | Live) gives a phone now: talkback and its in-ear mixes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhoneDesk {
    /// The desk runs and answered. Without it there is no mix now: ask again.
    pub running: bool,
    /// The talkback channel's name in IDN Voice (absent: none is set up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub channel: Option<String>,
    /// Its talk to the desk is off now (it may still sign in; its talk is refused).
    #[serde(default)]
    pub muted: bool,
    /// The mixes it may use, in the operator's order (the receiver plays the first until the
    /// musician picks another).
    #[serde(default)]
    pub mixes: Vec<PhoneMix>,
    /// One site token for the desk, scope `iem:<mix>,<mix>,…` naming every one of `mixes`
    /// (idn_iem's receiver takes it and switches between them without reconnecting); absent
    /// while it may use none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub iem_token: Option<String>,
    /// When `iem_token` ends, ms since 1970 (the session's `expires_ms` counts it in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub iem_expires_ms: Option<u64>,
    /// Where the in-ear mixes are served (absent while the desk's phones' port isn't up: its
    /// machine isn't yet a member of the site; ask again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub receiver: Option<PhoneReceiver>,
}

/// Where a phone's in-ear receiver (IDN's `idn_iem::receiver`) reaches the desk: its address
/// with the port (`desk` in the receiver's configuration), whose certificate it presents, and
/// the desk's UDP ports for firewalls. The site CA to pin is the session's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhoneReceiver {
    /// `HOST:PORT` (the host the phone reached this server by; the phones' HTTPS port).
    pub address: String,
    /// The phones' HTTPS port ([`crate::CANTOR_PHONE_PORT`] unless the server was told
    /// another).
    pub port: u16,
    /// The fingerprint of the desk's own certificate in the site (64 hex digits): the receiver
    /// takes this machine alone (`machine` in its configuration), not any other of the site
    /// that answers in its place.
    pub machine: String,
    /// The desk's UDP port for the in-ear audio (unicast; the receiver reads it from the
    /// desk too).
    pub udp_port: Option<u16>,
    /// The multicast copy's `GROUP:PORT`, when the desk sends one.
    pub multicast: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_session_without_a_desk_says_there_is_no_mix() {
        let v = serde_json::to_value(PhoneSession::default()).unwrap();
        assert_eq!(
            v["desk"],
            json!({"running": false, "muted": false, "mixes": []})
        );
    }

    #[test]
    fn an_expiry_taken_off_is_told_from_one_left_alone() {
        let p: PatchPhone = serde_json::from_value(json!({"name": "Drums"})).unwrap();
        assert_eq!(p.expires_ms, None);
        let p: PatchPhone = serde_json::from_value(json!({"expiresMs": null})).unwrap();
        assert_eq!(p.expires_ms, Some(None));
        // The desk's part isn't the site's.
        assert!(serde_json::from_value::<PatchPhone>(json!({"mixes": ["a"]})).is_err());
    }
}
