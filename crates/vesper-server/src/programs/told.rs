//! What the desk and the switcher programs and the control program tell each other as it
//! changes: each follows the other's events. Every line says all there is to know, but for the
//! switcher's ([`SwitcherTold`]).

use crate::cantor::serve::DeskStatus;
use crate::cantor::{SitePhone, VoiceAdmin};
use crate::switcher::ScreenInfo;
use crate::switcher::gateways::Busy;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use protocol::{
    ServerMessage, TranseptSceneDoc, TranseptStatus, TranseptStreamsStatus, TranseptTitleDoc,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;
use vesper_programs::local::{self, Events};

/// Where the desk program answers with [`DeskTold`] lines.
pub const DESK_EVENTS: &str = "/program/events";
/// Where the control program answers with [`Facts`] lines.
pub const CONTROL_FACTS: &str = "/control/desk/facts";

/// What is told is looked at this often.
const LOOK: Duration = Duration::from_millis(500);

/// The desk, as the control program hears of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeskTold {
    pub desk: DeskStatus,
    /// What people are told about a recording now.
    pub notice: Option<String>,
    /// The desk's own device in this server's site (its fingerprint).
    pub member: Option<String>,
}

/// The Site Manager the control program runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnSite {
    pub id: String,
    pub discovery_port: u16,
}

/// What the desk has to know of the server.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Facts {
    /// Announce on mDNS.
    pub mdns: bool,
    /// The site's discovery server, in another server's site.
    pub server: Option<String>,
    pub site: Option<OwnSite>,
    pub library_root: Option<PathBuf>,
    pub voice: Option<VoiceAdmin>,
    /// The site's phones.
    pub phones: Option<Vec<SitePhone>>,
}

/// The routes of the control program the desk calls, each with a JSON body.
pub mod ask {
    /// The desk's membership folder made a member of this server's site ([`Joined`](super::Joined)).
    pub const JOIN: &str = "/control/desk/join";
    /// [`Token`](super::Token) → a site token.
    pub const TOKEN: &str = "/control/desk/token";
    /// A user, whose tokens end.
    pub const WITHDRAW: &str = "/control/desk/withdraw";
    /// Paths → the media library's items.
    pub const ITEMS: &str = "/control/desk/library/items";
    /// The library looks at its folder again → whether it did.
    pub const RESCAN: &str = "/control/desk/library/rescan";
    /// An item's ID: its sound asked back from the cloud.
    pub const BRING: &str = "/control/desk/library/bring";
    /// [`Item`](super::Item): its title set.
    pub const TITLE: &str = "/control/desk/library/title";
    /// [`Item`](super::Item): deleted, by `text`.
    pub const DELETE: &str = "/control/desk/library/delete";
}

/// Where the switcher program answers with [`SwitcherTold`] lines.
pub const SWITCHER_EVENTS: &str = "/program/events";
/// Where the control program answers the switcher with [`SwitcherFacts`] lines.
pub const SWITCHER_FACTS: &str = "/control/switcher/facts";
/// A media asset's ID → its picture's file.
pub const SWITCHER_STILL: &str = "/control/switcher/still";
/// [`DocChange`](crate::switcher::transept::DocChange)s to write → the documents then ([`NumberedDocuments`]), or why not.
pub const SWITCHER_WRITE: &str = "/control/switcher/documents";

/// What the switcher says.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SwitcherTold {
    /// How it is: first of all, and again when something was left out.
    Now {
        status: Box<TranseptStatus>,
        streams: Box<TranseptStreamsStatus>,
        /// What people are to be told now, by the notices' keys.
        notices: BTreeMap<String, String>,
        /// Whether a Vesper screen is recorded or streamed.
        screens: Busy,
    },
    /// What every app is to be told.
    Said(Box<ServerMessage>),
    /// What people are to be told from now on.
    Notices(BTreeMap<String, String>),
    /// Whether a Vesper screen is recorded or streamed from now on.
    Screens(Busy),
}

/// What the switcher has to know of the server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SwitcherFacts {
    /// Announce and browse on mDNS.
    pub mdns: bool,
    /// The site's discovery server, in another server's site.
    pub server: Option<String>,
    /// This server's screens, in order.
    pub screens: Vec<ScreenInfo>,
    pub documents: NumberedDocuments,
}

/// Transept's documents as one run of the control program had them: of two, the higher number
/// is the later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NumberedDocuments {
    pub run: Uuid,
    pub number: u64,
    pub scenes: Vec<TranseptSceneDoc>,
    pub titles: Vec<TranseptTitleDoc>,
}

impl NumberedDocuments {
    /// Later than `other`, or of another run.
    pub fn is_news_after(&self, other: &NumberedDocuments) -> bool {
        self.run != other.run || self.number > other.number
    }
}

/// A site token asked for.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub user: String,
    pub engine: String,
    pub scope: String,
    pub life_s: u64,
}

/// An item of the media library, and its new title or who deletes it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub text: String,
}

/// What `now` gives (made off the async threads), sent on `req`'s stream whenever it changed:
/// looked at as `changed` says, and every [`LOOK`].
pub fn tell<T: Serialize + PartialEq + Send + 'static>(
    req: Request,
    mut changed: tokio::sync::watch::Receiver<u64>,
    now: impl Fn() -> Option<T> + Clone + Send + 'static,
) -> Response {
    local::stream(req, move |to| async move {
        let (tx, rx) = mpsc::channel(16);
        let looking = tokio::spawn(async move {
            let mut said: Option<T> = None;
            loop {
                changed.borrow_and_update();
                let look = now.clone();
                let Ok(Some(t)) = tokio::task::spawn_blocking(look).await else {
                    return;
                };
                if said.as_ref() != Some(&t) {
                    if tx.send(serde_json::json!(t)).await.is_err() {
                        return;
                    }
                    said = Some(t);
                }
                tokio::select! {
                    r = changed.changed() => if r.is_err() { return },
                    _ = tokio::time::sleep(LOOK) => {}
                }
            }
        });
        Events::on(to).send(rx).await;
        looking.abort();
    })
    .into_response()
}
