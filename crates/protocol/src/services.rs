//! What a Vesper server does, one switch per service (`GET /api/v1/server/services`): the
//! screens, Cantor, Transept and the Codex can each be turned off on a server that isn't meant
//! for it; the core (this API, the site, the network) can't. A service that is off doesn't run;
//! its settings and files stay, and turning it on brings all of it back.
//!
//! - `GET /api/v1/server/services` → [`ServerServices`] (any paired client).
//! - `PUT /api/v1/server/services/{id}` [`SetService`] → [`ServerServices`] (the site's admins).
//!   Turning off one somebody uses is refused with `409 liveShow`, `live` naming each use
//!   ([`ServiceUse::text`]), until it is sent with `confirm: true`. A running recording is then
//!   finished and saved first. One that can't be switched ([`ServiceStatus::locked`]) is refused
//!   with `409 conflict`.
//! - `POST /api/v1/server/services/{id}/restart` [`RestartService`] → [`ServerServices`]
//!   (admins; the same `409 liveShow`).
//! - The same for any Vesper server of the site, asked on the site's server:
//!   `GET /api/v1/site/devices/{fingerprint}/services`, `PUT …/services/{id}`,
//!   `POST …/services/{id}/restart`. For a server out of reach `GET` answers what it last said,
//!   with `reachable: false`; the others `503` (`501`: its Vesper is too old); `404`: not a
//!   Vesper server.
//! - `servicesChanged` ([`crate::ServerMessage::ServicesChanged`]) goes to every client when a
//!   service of this server is turned on or off, starts or stops.
//! - The Launcher on a PC with a Vesper server passes the same on for its Services tab:
//!   `GET /launcher/v1/services`, `PUT /launcher/v1/services/{id}`,
//!   `POST /launcher/v1/services/{id}/restart`, the last two with the site's admin
//!   `password` (`403` when it is wrong or missing and the site has one).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One of a server's services.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ServiceId {
    /// Slides, videos, their sound, the outputs and displays.
    Screens,
    /// Vesper Cantor's sound desk, its in-ear mixes and phones.
    Cantor,
    /// Vesper Transept, the livestream switcher. (A screen's own recording and streams go on
    /// without it.)
    Transept,
    /// This server's own library. Off: it uses another server's.
    Codex,
    /// This API, who may use it, the site and the network. Always on.
    Core,
}

impl ServiceId {
    /// Every service, in the order they are listed.
    pub const ALL: [ServiceId; 5] = [
        ServiceId::Screens,
        ServiceId::Cantor,
        ServiceId::Transept,
        ServiceId::Codex,
        ServiceId::Core,
    ];

    /// `screens`, `cantor`, `transept`, `codex`, `core`: as in a path and on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            ServiceId::Screens => "screens",
            ServiceId::Cantor => "cantor",
            ServiceId::Transept => "transept",
            ServiceId::Codex => "codex",
            ServiceId::Core => "core",
        }
    }
}

impl std::str::FromStr for ServiceId {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        (ServiceId::ALL.into_iter())
            .find(|id| id.as_str() == s)
            .ok_or_else(|| {
                format!("`{s}`: expected `screens`, `cantor`, `transept`, `codex` or `core`")
            })
    }
}

/// How a service is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ServiceState {
    /// Turned off: it doesn't run.
    Off,
    /// Turned on, not ready yet.
    Starting,
    /// Does its work.
    Running,
    /// Being turned off: finishing its recordings, saving its files.
    Stopping,
    /// Turned on, but it doesn't run: it crashed and is started again, or can't start
    /// (`problem` says why).
    Down,
}

/// What kind of use a [`ServiceUse`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ServiceUseKind {
    /// An app is connected to it.
    App,
    /// Something of it is in front of people: a slide on the screens, a scene on air.
    Live,
    /// It records.
    Recording,
    /// It streams.
    Streaming,
    /// Another server or display takes it: another server's library, sound or pictures.
    Machine,
}

/// Somebody or something using a service now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUse {
    /// What kind of use it is.
    pub kind: ServiceUseKind,
    /// For people, a phrase of its own without a full stop: `Cantor | Live on Sound PC`,
    /// `Recording “Sunday morning” for 42 minutes`, `Oriel on Booth PC`.
    pub text: String,
}

/// One service of a server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    /// Which one.
    pub id: ServiceId,
    /// `Screens`, `Cantor`, `Transept`, `Codex`, `Core`.
    pub name: String,
    /// What it does, in a few words (`Slides, videos and outputs`).
    pub about: String,
    /// It is turned on.
    pub enabled: bool,
    /// How it is doing.
    pub state: ServiceState,
    /// Why it can't be switched as it is now, for people (the core; the Codex of the site's
    /// server; a Codex with no other library to go to).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub locked: Option<String>,
    /// Why it doesn't run though it is turned on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Who and what uses it now (empty: nobody).
    pub uses: Vec<ServiceUse>,
    /// What stops when it is turned off now, a full sentence for the last question before it
    /// (`The recording is finished and saved, and the room has no sound from this desk.`).
    pub off_means: String,
    /// How often it stopped by itself since the server was started.
    pub restarts: u32,
}

/// `GET /api/v1/server/services`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ServerServices {
    /// The server's name.
    pub server: String,
    /// It answers now; `false`: this is what it last said (`at`), and nothing can be switched.
    pub reachable: bool,
    /// When this was so (RFC 3339).
    pub at: String,
    /// In [`ServiceId::ALL`]'s order.
    pub services: Vec<ServiceStatus>,
}

/// `PUT /api/v1/server/services/{id}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetService {
    /// Turned on or off.
    pub enabled: bool,
    /// Turn it off although it is in use.
    #[serde(default)]
    #[ts(optional, as = "Option<bool>")]
    pub confirm: bool,
    /// The site's admin password (the Launcher's tab only: `/launcher/v1/services`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub password: Option<String>,
}

/// `POST /api/v1/server/services/{id}/restart`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestartService {
    /// Restart it although it is in use.
    #[serde(default)]
    #[ts(optional, as = "Option<bool>")]
    pub confirm: bool,
    /// As [`SetService::password`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub password: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_named_the_same_everywhere() {
        for id in ServiceId::ALL {
            assert_eq!(id.as_str().parse(), Ok(id));
            assert_eq!(serde_json::to_value(id).unwrap(), id.as_str());
        }
        assert!("desk".parse::<ServiceId>().is_err());
    }
}
