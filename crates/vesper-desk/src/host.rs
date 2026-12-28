//! What the desk needs of the server it belongs to: one trait, [`Host`]. The desk never knows
//! the server's types, and everything asked and answered is plain data but three things a
//! program of its own has at hand itself: the machine's IDN Node, the desk's membership of the
//! site, and Vesper's sound.
//!
//! Any call may be made from any of the desk's threads, some may block (said where), and none
//! is made while the desk holds a lock a call back into it would want.

use idn_open_protocol::node::Node;
use idn_open_protocol::trust::Enrollment;
use protocol::{ApiError, CantorStatus, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// What the engine is handed at a start.
#[derive(Clone, Default)]
pub struct Discovery {
    /// Announce on mDNS.
    pub mdns: bool,
    /// The site's discovery server while this box is in another server's site.
    pub server: Option<String>,
    /// This machine's IDN Node, when the server has one.
    pub node: Option<Arc<Node>>,
    /// The machine is to have a Node: with none in `node` it is late, and the desk's outputs
    /// on the network take no receiver until it is there
    /// ([`look_again`](crate::Cantor::look_again)).
    pub node_awaited: bool,
}

/// Where IDN Voice's administrators' API is, and the key it takes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceAdmin {
    pub base: String,
    pub key: String,
}

/// What a musician's phone is told of the site.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneSite {
    /// How a phone reaches IDN Voice (the Site Manager's `voice_info`).
    pub voice: Value,
    /// The site CA, PEM, for the phone to pin.
    pub ca_pem: String,
    pub ca_fingerprint: String,
}

/// A site token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteToken {
    pub token: String,
    /// When it ends (Unix time, ms).
    pub expires_ms: u64,
}

/// A recording as the media library has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub id: String,
    /// Its title there (`None`: the library has no more than its id yet).
    pub title: Option<String>,
}

/// Vesper's program sound, a block at a time (left and right).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundBlock {
    /// Samples a second.
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Vesper's program sound as it comes. Dropped when the desk stops.
pub trait ProgramSound: Send {
    /// Waits up to `timeout` for the next block and puts it in `block` (its buffers are used
    /// again): whether one came.
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool;
}

/// What the desk needs of its server (see the module docs).
pub trait Host: Send + Sync + 'static {
    /// Where the desk announces itself, and the machine's IDN Node.
    fn discovery(&self) -> Discovery;

    /// Vesper's program sound from now on (`None`: there is none to have).
    fn program_sound(&self) -> Option<Box<dyn ProgramSound>>;

    // ---- telling people ----

    /// The status changed: every app is told (`cantorChanged`).
    fn status_changed(&self, status: CantorStatus);

    /// Tells every app something about a recording in a notice, in place of the one before;
    /// `None` takes it back.
    fn notice(&self, message: Option<String>);

    // ---- the site ----

    /// Keeps the desk's own membership of this server's site: joined while `on` (blocking, up
    /// to 15 s), put away while off or while this server runs no site.
    fn follow_membership(&self, on: bool);

    /// The server stops: the membership is put away until the next start.
    fn leave_membership(&self);

    /// The desk's own membership, while it is a member: the site's tokens are checked with it
    /// and the phones' port has its certificate.
    fn membership(&self) -> Option<Arc<Enrollment>>;

    /// IDN Voice's administrators' API, while this server runs it.
    fn voice_admin(&self) -> Option<VoiceAdmin>;

    /// What a phone is told of the site (`None`: this server runs no Site Manager now).
    fn phone_site(&self) -> Option<PhoneSite>;

    /// A site token for `user` at `engine` with `scope`, living `life` (blocking).
    fn issue_token(
        &self,
        user: &str,
        engine: &str,
        scope: &str,
        life: Duration,
    ) -> Result<SiteToken, ApiError>;

    /// Ends every token of `user` (blocking).
    fn withdraw_tokens(&self, user: &str) -> Result<(), String>;

    // ---- the media library ----

    /// The media library's folder, while the desk's recordings go there: this server hosts the
    /// Codex and its library is open.
    fn library_root(&self) -> Option<PathBuf>;

    /// The library's item at each of `paths` (in it, `/` between folders), `None` for one it
    /// hasn't listed; `None` altogether while the library isn't on this server.
    fn library_items(&self, paths: &[String]) -> Option<Vec<Option<LibraryItem>>>;

    /// Has the library look at its folder again (blocking): whether it did.
    fn library_rescan(&self) -> bool;

    /// Gives item `id` a title, the rest of what the library keeps about it as it is.
    fn library_set_title(&self, id: &str, title: &str) -> Result<(), String>;

    /// Moves item `id` into the library's trash, by `by`.
    fn library_delete(&self, id: &str, by: &str) -> Result<(), String>;
}

/// No server: the desk alone (before [`set_host`](crate::Cantor::set_host), and in tests).
pub struct Alone;

const NO_SERVER: &str = "the desk isn't connected to its server";

impl Host for Alone {
    fn discovery(&self) -> Discovery {
        Discovery::default()
    }
    fn program_sound(&self) -> Option<Box<dyn ProgramSound>> {
        None
    }
    fn status_changed(&self, _: CantorStatus) {}
    fn notice(&self, _: Option<String>) {}
    fn follow_membership(&self, _: bool) {}
    fn leave_membership(&self) {}
    fn membership(&self) -> Option<Arc<Enrollment>> {
        None
    }
    fn voice_admin(&self) -> Option<VoiceAdmin> {
        None
    }
    fn phone_site(&self) -> Option<PhoneSite> {
        None
    }
    fn issue_token(&self, _: &str, _: &str, _: &str, _: Duration) -> Result<SiteToken, ApiError> {
        Err(ApiError::new(ErrorCode::Unavailable, NO_SERVER))
    }
    fn withdraw_tokens(&self, _: &str) -> Result<(), String> {
        Err(NO_SERVER.into())
    }
    fn library_root(&self) -> Option<PathBuf> {
        None
    }
    fn library_items(&self, _: &[String]) -> Option<Vec<Option<LibraryItem>>> {
        None
    }
    fn library_rescan(&self) -> bool {
        false
    }
    fn library_set_title(&self, _: &str, _: &str) -> Result<(), String> {
        Err(NO_SERVER.into())
    }
    fn library_delete(&self, _: &str, _: &str) -> Result<(), String> {
        Err(NO_SERVER.into())
    }
}
