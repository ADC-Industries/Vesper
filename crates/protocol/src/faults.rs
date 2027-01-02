//! What is wrong on a machine now, and which of its programs keep crashing
//! (`GET /api/v1/server/faults`, `GET /api/v1/site/devices/{fingerprint}/faults`; Vesper Site
//! Manager ▸ Devices).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How bad a fault is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FaultLevel {
    /// Something doesn't work.
    Error,
    /// It works, but somebody should look.
    Warning,
    /// Good to know.
    Info,
}

impl FaultLevel {
    /// As it is sent.
    pub fn as_str(self) -> &'static str {
        match self {
            FaultLevel::Error => "error",
            FaultLevel::Warning => "warning",
            FaultLevel::Info => "info",
        }
    }
}

/// One thing that is wrong on a machine now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MachineFault {
    /// Which fault it is, and which occurrence of it: the same while it goes on, though `text`
    /// counts up or `since` moves; another one once it is worse, or is over and comes back
    /// ([`crate::fault_key`]).
    pub key: String,
    /// Which of its programs, by the name people know (`Sound desk`).
    pub program: String,
    /// How bad it is.
    pub level: FaultLevel,
    /// What is wrong, in plain words.
    pub text: String,
    /// Since when (RFC 3339).
    pub since: String,
}

/// One time a program ended by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProgramCrash {
    /// When (RFC 3339).
    pub at: String,
    /// How: `ended by signal 9 (killed)`, `ended with exit code 1`.
    pub why: String,
}

/// A program that ended by itself lately and runs again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProgramRestarts {
    /// The program, by the name people know (`Sound desk`).
    pub name: String,
    /// How often it was started again after a crash since the server was started.
    pub restarts: u32,
    /// How often it crashed in the last `windowSecs`.
    pub crashes: u32,
    /// The time `crashes` is counted over, in seconds (an hour).
    pub window_secs: u32,
    /// The last of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_crash: Option<ProgramCrash>,
}

/// `GET /api/v1/server/faults`, `GET /api/v1/site/devices/{fingerprint}/faults`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MachineFaults {
    /// What is wrong now: errors first, then warnings, then infos, each the oldest first.
    pub faults: Vec<MachineFault>,
    /// The programs that crashed in the last hour and run again. One that is still down is in
    /// `faults` instead.
    pub programs: Vec<ProgramRestarts>,
}

impl MachineFaults {
    /// How many errors and warnings.
    pub fn counts(&self) -> FaultCounts {
        let of = |l| self.faults.iter().filter(|f| f.level == l).count() as u32;
        FaultCounts {
            errors: of(FaultLevel::Error),
            warnings: of(FaultLevel::Warning),
        }
    }
}

/// How much is wrong on a machine, in `GET /api/v1/site/devices`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FaultCounts {
    /// Errors now.
    pub errors: u32,
    /// Warnings now.
    pub warnings: u32,
}
