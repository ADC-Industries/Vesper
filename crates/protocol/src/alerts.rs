//! Alerts somebody acknowledged (`/api/v1/site/alerts/acknowledged`; Vesper Site Manager ▸
//! Devices and Overview), and what makes an alert the same one.
//!
//! An alert is named by its key. It says which occurrence it is, so that the same problem shows
//! again when it ends and comes back, or gets worse:
//!
//! | Alert | Key |
//! |---|---|
//! | A fault on a Vesper server ([`fault_key`]) | `fault:<server>:<its own key>` |
//! | A problem of a device ([`problem_key`]) | `problem:<fingerprint>:<its own key>` |
//! | A device that is offline ([`offline_key`]) | `offline:<fingerprint>:<last seen>` |
//! | A program that stopped ([`stopped_key`]) | `stopped:<machine>:<product>` |
//! | An update that failed ([`update_key`]) | `update:<machine>:<product>:<when>` |
//! | An app that couldn't be installed ([`install_key`]) | `install:<machine>:<product>:<when>` |
//! | A restore that failed ([`restore_key`]) | `restore:<its ID>` |
//! | A cloud copy that fails or is late ([`cloud_key`]) | `cloud:<machine>/<job>:<failing or late>` |
//!
//! A key whose kind has no time in it is dropped by the server once the alert is over. Vesper
//! Site Manager makes the same keys (`packages/client/src/site/alerts.ts`); the tests of both
//! hold the same examples.

use crate::{DeviceProblem, MachineFault, SiteEventLevel};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Stands for this server in a key while its machine has no fingerprint, and for this server's
/// own cloud copies.
pub const THIS_SERVER: &str = "self";

/// The kinds of alerts that can be acknowledged: what a key starts with.
pub const ALERT_KINDS: [&str; 8] = [
    "fault", "problem", "offline", "stopped", "update", "install", "restore", "cloud",
];

/// An alert somebody acknowledged (`GET /api/v1/site/alerts/acknowledged`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AcknowledgedAlert {
    /// Which alert, and which occurrence of it.
    pub key: String,
    /// What it said, in plain words.
    pub text: String,
    /// The machine it is about, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<String>,
    /// Who acknowledged it.
    pub by: String,
    /// When (RFC 3339).
    pub at: String,
}

/// `POST /api/v1/site/alerts/acknowledged` (admins).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AcknowledgeAlert {
    /// Which alert, and which occurrence of it.
    pub key: String,
    /// What it says, in plain words.
    pub text: String,
    /// The machine it is about, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<String>,
}

/// `POST /api/v1/site/alerts/acknowledged/undo` (admins): the alert shows again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UndoAcknowledge {
    /// The alert's key.
    pub key: String,
}

/// A fault of the Vesper server whose machine is `server` (a fingerprint, or [`THIS_SERVER`]).
pub fn fault_key(server: &str, f: &MachineFault) -> String {
    format!("fault:{server}:{}", f.key)
}

/// A problem the site sees on a device.
pub fn problem_key(fingerprint: &str, p: &DeviceProblem) -> String {
    format!("problem:{fingerprint}:{}", p.key)
}

/// What a problem can be about, as its fields name it: two links can be down at once.
const ABOUT: [&str; 3] = ["link", "stream", "service"];

/// Sets the keys of one device's problems: `<problem>:<level>`, and what it is about where its
/// fields name that. Two that are still alike are told apart by what they say, so that
/// acknowledging one never hides the other.
pub fn name_problems(problems: &mut [DeviceProblem]) {
    for p in problems.iter_mut() {
        let level = match p.level {
            SiteEventLevel::Info => "info",
            SiteEventLevel::Warning => "warning",
            SiteEventLevel::Error => "error",
            SiteEventLevel::Ok => "ok",
        };
        p.key = format!("{}:{level}", p.problem);
        for about in ABOUT {
            if let Some(name) = p.fields.get(about).and_then(|v| v.as_str()) {
                p.key = format!("{}:{name}", p.key);
            }
        }
    }
    let keys: Vec<String> = problems.iter().map(|p| p.key.clone()).collect();
    for p in problems.iter_mut() {
        if keys.iter().filter(|k| **k == p.key).count() > 1 {
            let text: String = p.text.chars().take(120).collect();
            p.key = format!("{}:{text}", p.key);
        }
    }
}

/// A device that is offline, last seen then (RFC 3339; empty: never).
pub fn offline_key(fingerprint: &str, last_seen: &str) -> String {
    format!("offline:{fingerprint}:{last_seen}")
}

/// A program that stopped on a machine with a Vesper Launcher (its machine ID).
pub fn stopped_key(machine: &str, product: &str) -> String {
    format!("stopped:{machine}:{product}")
}

/// An update that failed then (RFC 3339).
pub fn update_key(machine: &str, product: &str, at: &str) -> String {
    format!("update:{machine}:{product}:{at}")
}

/// An app that couldn't be installed then (RFC 3339).
pub fn install_key(machine: &str, product: &str, at: &str) -> String {
    format!("install:{machine}:{product}:{at}")
}

/// A restore that failed.
pub fn restore_key(id: &str) -> String {
    format!("restore:{id}")
}

/// A machine's cloud copy `job` (`fingerprint`: empty for this server) that fails (`late`: has
/// not finished for too long).
pub fn cloud_key(fingerprint: &str, job: &str, late: bool) -> String {
    let machine = match fingerprint {
        "" => THIS_SERVER,
        f => f,
    };
    let how = if late { "late" } else { "failing" };
    format!("cloud:{machine}/{job}:{how}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FaultLevel;

    fn problem(name: &str, text: &str, fields: serde_json::Value) -> DeviceProblem {
        let mut p = [DeviceProblem {
            key: String::new(),
            problem: name.into(),
            level: SiteEventLevel::Warning,
            text: text.into(),
            fields,
        }];
        name_problems(&mut p);
        let [p] = p;
        p
    }

    #[test]
    fn two_problems_of_a_kind_on_one_device_have_their_own_keys() {
        let named = |list: &[(&str, &str, serde_json::Value)]| -> Vec<String> {
            let mut l: Vec<_> = (list.iter())
                .map(|(name, text, fields)| problem(name, text, fields.clone()))
                .collect();
            name_problems(&mut l);
            l.into_iter().map(|p| p.key).collect()
        };
        // By what they are about; what they say may count something.
        let down = |link: &str| serde_json::json!({"link": link, "seconds": 4});
        assert_eq!(
            named(&[
                ("link_down", "eth0 is down for 4 s", down("eth0")),
                ("link_down", "eth1 is down for 4 s", down("eth1")),
            ]),
            ["link_down:warning:eth0", "link_down:warning:eth1"]
        );
        // Else by what they say, as long as there are two.
        let none = serde_json::json!({});
        assert_eq!(
            named(&[
                ("odd", "One thing.", none.clone()),
                ("odd", "Another.", none.clone()),
                ("disk_full", "The disk is full.", none),
            ]),
            [
                "odd:warning:One thing.",
                "odd:warning:Another.",
                "disk_full:warning"
            ]
        );
    }

    /// The same examples as in `packages/client/src/site/alerts.test.ts`.
    #[test]
    fn keys_are_written_as_vesper_site_manager_writes_them() {
        let fault = MachineFault {
            key: "Sound desk:error:crashed".into(),
            program: "Sound desk".into(),
            level: FaultLevel::Error,
            text: "It crashed 3 times in the last hour and is starting again.".into(),
            since: "2026-12-30T09:00:00Z".into(),
        };
        let problem = problem("clock_unlocked", "clock not locked", serde_json::json!({}));
        let at = "2026-12-30T09:00:00Z";
        let keys = [
            fault_key("fp-chapel", &fault),
            fault_key(THIS_SERVER, &fault),
            problem_key("fp-lobby", &problem),
            offline_key("fp-lobby", at),
            stopped_key("m-1", "cantor"),
            update_key("m-1", "oriel", at),
            install_key("m-1", "oriel", at),
            restore_key("r-7"),
            cloud_key("", "library", false),
            cloud_key("fp-chapel", "recordings", true),
        ];
        assert_eq!(
            keys,
            [
                "fault:fp-chapel:Sound desk:error:crashed",
                "fault:self:Sound desk:error:crashed",
                "problem:fp-lobby:clock_unlocked:warning",
                "offline:fp-lobby:2026-12-30T09:00:00Z",
                "stopped:m-1:cantor",
                "update:m-1:oriel:2026-12-30T09:00:00Z",
                "install:m-1:oriel:2026-12-30T09:00:00Z",
                "restore:r-7",
                "cloud:self/library:failing",
                "cloud:fp-chapel/recordings:late",
            ]
        );
        for k in &keys {
            let kind = k.split(':').next().unwrap();
            assert!(ALERT_KINDS.contains(&kind), "{k}");
        }
    }

    #[test]
    fn levels_are_named_as_they_are_sent() {
        for l in [FaultLevel::Error, FaultLevel::Warning, FaultLevel::Info] {
            assert_eq!(serde_json::to_value(l).unwrap(), l.as_str());
        }
    }
}
