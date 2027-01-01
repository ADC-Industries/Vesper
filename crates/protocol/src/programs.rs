//! The server's programs (`GET /api/v1/server/programs`, `docs/PROGRAMS-PLAN.md`): the Vesper
//! server runs as several programs, kept running by a small starter, so that a crash in one
//! doesn't take the others down.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What one of the server's programs does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ProgramRole {
    /// The machine's IDN Node: its key, its site membership, the link, the site clock.
    Node,
    /// Vesper Cantor's sound desk.
    Desk,
    /// Everything seen and heard: the screens and their outputs, the players, the show's sound,
    /// captions.
    Display,
    /// The livestream switcher: its cameras, scenes, streams and recording; and the recording and
    /// the streams of a screen.
    Switcher,
    /// Everything else: the API every app talks to, what is live, the Codex, the site.
    Control,
}

impl ProgramRole {
    /// `node`, `desk`, `display`, `switcher`, `control`: as on the command line and in the log.
    pub fn as_str(self) -> &'static str {
        match self {
            ProgramRole::Node => "node",
            ProgramRole::Desk => "desk",
            ProgramRole::Display => "display",
            ProgramRole::Switcher => "switcher",
            ProgramRole::Control => "control",
        }
    }
}

impl std::fmt::Display for ProgramRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ProgramRole {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "node" => Ok(ProgramRole::Node),
            "desk" => Ok(ProgramRole::Desk),
            "display" => Ok(ProgramRole::Display),
            "switcher" => Ok(ProgramRole::Switcher),
            "control" => Ok(ProgramRole::Control),
            _ => Err(format!(
                "`{s}`: expected `node`, `desk`, `display`, `switcher` or `control`"
            )),
        }
    }
}

/// How one of the server's programs is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ProgramState {
    /// Started, not ready yet.
    Starting,
    /// Does its work.
    Running,
    /// It ended by itself and is started again (`startsAgainAt`).
    Down,
    /// The server is being stopped.
    Stopping,
    /// Its service is turned off (`GET /api/v1/server/services`): it doesn't run.
    Off,
}

/// How a program ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProgramEnd {
    /// When (RFC 3339).
    pub at: String,
    /// How: `ended by signal 9 (killed)`, `ended with exit code 1`.
    pub why: String,
    /// The last error it logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// One of the server's programs, in `GET /api/v1/server/programs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProgramStatus {
    /// What it does.
    pub role: ProgramRole,
    /// How it is doing.
    pub state: ProgramState,
    /// Since when it is in this state (RFC 3339).
    pub since: String,
    /// Its process while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pid: Option<u32>,
    /// How often it ended by itself since the server was started.
    pub restarts: u32,
    /// How it last ended by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ended: Option<ProgramEnd>,
    /// The times it ended by itself in the last hour, the oldest first (without `error`; the
    /// newest 128).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<ProgramEnd>>")]
    pub crashes: Vec<ProgramEnd>,
    /// When it is started again, while it is down (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub starts_again_at: Option<String>,
    /// While it isn't running after a crash: what that means, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
}
