//! IDN's network checks ("IDN doctor") as Vesper shows them: `GET /api/v1/diagnostics/idn`
//! on the server and the Vesper Launcher's diagnostics page (`GET /launcher/v1/diagnostics`).
//!
//! The checks themselves are IDN Open Protocol's doctor library (`::idn_doctor`;
//! the GPU ones from `idn_ffmpeg::doctor`). With the feature `idn-doctor`, [`from_report`]
//! turns its report into an [`IdnDoctorReport`]: groups with a sentence saying what each
//! checks, problems first (groups and the checks inside them), IDN's own explanation and fix
//! for each check, a headline for people, and the machine's facts as IDN's JSON.
//!
//! The IDN Node: on a machine where none runs (not hosted by a Vesper program, none installed:
//! [`NodeUse::NotUsedYet`]) the checks that need it read "not used by this machine yet"
//! (skipped), never as a problem. A Node a Vesper program should host but doesn't (it failed
//! to start, or the Node it used went away) is a problem with the reason ([`hosting_failed`]).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How a check (or a group) came out, from best to worst. IDN's statuses, as IDN names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IdnCheckStatus {
    /// Fine.
    Ok,
    /// Not run: not asked for, or what it needs isn't there; the explanation says why.
    Skipped,
    /// Works, but worth checking (Wi-Fi, a slow link, phones on the AV network).
    Warning,
    /// A problem that stops video or sound.
    Failed,
}

impl IdnCheckStatus {
    /// How much it matters: skipped counts as fine.
    fn weight(self) -> u8 {
        match self {
            IdnCheckStatus::Ok | IdnCheckStatus::Skipped => 0,
            IdnCheckStatus::Warning => 1,
            IdnCheckStatus::Failed => 2,
        }
    }
}

/// The headline's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IdnDoctorLevel {
    /// No problems and nothing worth checking.
    Ok,
    /// Something is worth checking, or the checks couldn't run.
    Warning,
    /// At least one problem.
    Problem,
}

/// One check's result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnDoctorCheck {
    /// IDN's stable check id (`network.interface`, `discovery.sources`, …).
    pub id: String,
    /// What it is about when the check runs for several things (an interface, a source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subject: Option<String>,
    /// A short title.
    pub title: String,
    /// How it came out.
    pub status: IdnCheckStatus,
    /// What was found, in a sentence or two (IDN's words).
    pub explanation: String,
    /// What to do about it, when there is something to do (IDN's words).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix: Option<String>,
}

/// A group of checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnDoctorGroup {
    /// IDN's group id: `network`, `node`, `clock`, `firewall`, `shared_network`, `discovery`,
    /// `media` or `gpu`; or Vesper's own `helpers` (its helper programs).
    pub id: String,
    /// Its heading.
    pub title: String,
    /// What it checks, in plain language.
    pub about: String,
    /// The worst status of its checks (`skipped` when none ran).
    pub status: IdnCheckStatus,
    /// Its checks, problems first.
    pub checks: Vec<IdnDoctorCheck>,
}

/// IDN's network checks on one machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IdnDoctorReport {
    /// The checks ran (`false`: they couldn't; [`problem`](Self::problem) says why).
    pub ran: bool,
    /// When they started, Unix time in milliseconds (0 when they didn't run).
    pub started_unix_ms: u64,
    /// How long they took, ms.
    pub duration_ms: u64,
    /// The headline's level.
    pub level: IdnDoctorLevel,
    /// The headline for people.
    pub headline: String,
    /// How many checks failed.
    pub problems: u32,
    /// How many checks have a warning.
    pub warnings: u32,
    /// Why the checks couldn't run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The groups, problems first.
    pub groups: Vec<IdnDoctorGroup>,
    /// What IDN learnt about the machine (IDN's `doctor::Facts` as JSON: interfaces, multicast
    /// route, IDN Node, site clock, firewall, sources, GPU). No keys or tokens are in it.
    #[ts(type = "unknown")]
    pub facts: serde_json::Value,
}

impl IdnDoctorReport {
    /// A report for checks that couldn't run.
    pub fn not_run(headline: impl Into<String>, problem: impl Into<String>) -> Self {
        IdnDoctorReport {
            ran: false,
            started_unix_ms: 0,
            duration_ms: 0,
            level: IdnDoctorLevel::Warning,
            headline: headline.into(),
            problems: 0,
            warnings: 0,
            problem: Some(problem.into()),
            groups: Vec::new(),
            facts: serde_json::Value::Null,
        }
    }

    /// The report as text for support: the headline, each group and check (status, title,
    /// subject, explanation, fix) and the facts as JSON. Callers redact it.
    pub fn to_text(&self) -> String {
        let mut t = format!("IDN network checks: {}\n", self.headline);
        if let Some(p) = &self.problem {
            t.push_str(&format!("{p}\n"));
        }
        for g in &self.groups {
            t.push_str(&format!("\n{} [{}]\n", g.title, word(g.status)));
            for c in &g.checks {
                let subject = c
                    .subject
                    .as_deref()
                    .map_or(String::new(), |s| format!(" ({s})"));
                t.push_str(&format!(
                    "  {} {}{}: {}\n",
                    mark(c.status),
                    c.title,
                    subject,
                    c.explanation
                ));
                if let Some(f) = &c.fix {
                    t.push_str(&format!("      Fix: {f}\n"));
                }
            }
        }
        if !self.facts.is_null() {
            t.push_str("\nIDN facts:\n");
            t.push_str(&serde_json::to_string_pretty(&self.facts).unwrap_or_default());
            t.push('\n');
        }
        t
    }
}

fn word(s: IdnCheckStatus) -> &'static str {
    match s {
        IdnCheckStatus::Ok => "ok",
        IdnCheckStatus::Skipped => "skipped",
        IdnCheckStatus::Warning => "worth checking",
        IdnCheckStatus::Failed => "problem",
    }
}

fn mark(s: IdnCheckStatus) -> &'static str {
    match s {
        IdnCheckStatus::Ok => "[ok]",
        IdnCheckStatus::Skipped => "[--]",
        IdnCheckStatus::Warning => "[!]",
        IdnCheckStatus::Failed => "[X]",
    }
}

/// Whether this machine has an IDN Node Vesper should check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeUse {
    /// An IDN Node is installed here: its checks count.
    Installed,
    /// No IDN Node is installed: its checks read "not used by this machine yet".
    NotUsedYet,
}

/// The explanation of a Node check on a machine without an IDN Node.
pub const NODE_NOT_USED: &str =
    "Not used by this machine yet: no IDN Node runs here (not hosted by Vesper, none installed).";

/// The group of IDN's helper programs (Vesper's own, not IDN's doctor's): one check per
/// helper, `vesper.helper.<name>`, a warning when it is missing, saying what stops working.
pub const HELPERS_GROUP: &str = "helpers";

/// What a group checks, in plain language (by IDN's group id).
pub fn about(group: &str) -> &'static str {
    match group {
        "network" => {
            "Whether this machine has a working network connection IDN can use (a wired one is best) and a route for multicast."
        }
        "node" => {
            "Whether this machine's IDN Node (the service that joins it to the site) runs, and the Discovery Server it uses."
        }
        "clock" => {
            "Whether this machine's clock agrees with the site's, so video and sound stay in step."
        }
        "firewall" => "Whether a firewall on this machine could block the network ports IDN needs.",
        "shared_network" => {
            "Whether other devices on this network (phones, TVs, smart speakers) could disturb video: many of them can flood it with announcements."
        }
        "discovery" => "Which cameras, screens and senders this machine can see on the network.",
        "media" => "A test connection to a source: pictures, rate and errors.",
        "gpu" => "Which video encoders and decoders this machine's graphics card offers.",
        HELPERS_GROUP => {
            "Whether the helper programs Vesper installs for IDN are there: IDN Voice's talkback and in-ear feeds, site media, the library's thumbnails, cloud backup and the sound desk's plugins run them."
        }
        _ => "Other checks.",
    }
}

/// Puts the groups in order and fills in each group's status and the headline: problems
/// first (groups, and checks inside each group), IDN's order otherwise.
pub fn finish(r: &mut IdnDoctorReport) {
    for g in &mut r.groups {
        g.checks
            .sort_by_key(|c| std::cmp::Reverse(c.status.weight()));
        g.status = g
            .checks
            .iter()
            .map(|c| c.status)
            .filter(|s| *s != IdnCheckStatus::Skipped)
            .max()
            .unwrap_or(IdnCheckStatus::Skipped);
    }
    r.groups
        .sort_by_key(|g| std::cmp::Reverse(g.status.weight()));
    let all = r.groups.iter().flat_map(|g| &g.checks);
    r.problems = all
        .clone()
        .filter(|c| c.status == IdnCheckStatus::Failed)
        .count() as u32;
    r.warnings = all.filter(|c| c.status == IdnCheckStatus::Warning).count() as u32;
    let (headline, level) = match (r.problems, r.warnings) {
        (0, 0) => (
            "Everything IDN needs on this machine works.".to_string(),
            IdnDoctorLevel::Ok,
        ),
        (0, 1) => (
            "No problems; one thing is worth checking (below).".into(),
            IdnDoctorLevel::Warning,
        ),
        (0, w) => (
            format!("No problems; {w} things are worth checking (below)."),
            IdnDoctorLevel::Warning,
        ),
        (1, _) => (
            "One problem needs fixing before video works well here (below).".into(),
            IdnDoctorLevel::Problem,
        ),
        (p, _) => (
            format!("{p} problems need fixing before video works well here (below)."),
            IdnDoctorLevel::Problem,
        ),
    };
    r.headline = headline;
    r.level = level;
}

/// Without an installed IDN Node, the Node's and the site clock's checks that didn't pass
/// read "not used by this machine yet" (skipped): Vesper doesn't run a Node here.
pub fn node_not_used(r: &mut IdnDoctorReport) {
    for g in r
        .groups
        .iter_mut()
        .filter(|g| g.id == "node" || g.id == "clock")
    {
        for c in g
            .checks
            .iter_mut()
            .filter(|c| c.status != IdnCheckStatus::Ok)
        {
            c.status = IdnCheckStatus::Skipped;
            c.explanation = NODE_NOT_USED.into();
            c.fix = None;
        }
    }
}

/// The check [`hosting_failed`] adds.
pub const NODE_HOSTING_CHECK: &str = "vesper.node-hosting";

/// The machine's IDN Node should run in a Vesper program but doesn't (`reason`: why, as
/// `IdnNodeStatus.reason` says): a failed check in the Node group, first, with a fix.
pub fn hosting_failed(r: &mut IdnDoctorReport, reason: &str) {
    let check = IdnDoctorCheck {
        id: NODE_HOSTING_CHECK.into(),
        subject: None,
        title: "IDN Node in Vesper".into(),
        status: IdnCheckStatus::Failed,
        explanation: format!(
            "This machine's IDN Node should run inside Vesper, but it doesn't: {reason}."
        ),
        fix: Some(
            "Restart the Vesper service (or Vesper Mosaic Display on a display box) and look at \
             its log for the IDN Node. If another program holds the IDN Node's place on this \
             machine, stop it."
                .into(),
        ),
    };
    match r.groups.iter_mut().find(|g| g.id == "node") {
        Some(g) => g.checks.insert(0, check),
        None => r.groups.push(IdnDoctorGroup {
            id: "node".into(),
            title: "IDN Node".into(),
            about: about("node").into(),
            status: IdnCheckStatus::Failed,
            checks: vec![check],
        }),
    }
    finish(r);
}

#[cfg(feature = "idn-doctor")]
mod from_idn {
    use super::*;
    use ::idn_doctor::{Group, Report, Status};

    fn status(s: Status) -> IdnCheckStatus {
        match s {
            Status::Ok => IdnCheckStatus::Ok,
            Status::Skipped => IdnCheckStatus::Skipped,
            Status::Warning => IdnCheckStatus::Warning,
            Status::Failed => IdnCheckStatus::Failed,
        }
    }

    /// IDN's group id (its serde name).
    pub fn group_id(g: Group) -> String {
        serde_json::to_value(g)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| format!("{g:?}").to_ascii_lowercase())
    }

    /// IDN's doctor report as Vesper shows it (see the [module docs](super)).
    pub fn from_report(report: &Report, node: NodeUse) -> IdnDoctorReport {
        let mut groups: Vec<(Group, IdnDoctorGroup)> = Vec::new();
        for c in &report.checks {
            let i = match groups.iter().position(|(g, _)| *g == c.group) {
                Some(i) => i,
                None => {
                    let id = group_id(c.group);
                    groups.push((
                        c.group,
                        IdnDoctorGroup {
                            about: about(&id).to_string(),
                            id,
                            title: c.group.title().to_string(),
                            status: IdnCheckStatus::Skipped,
                            checks: Vec::new(),
                        },
                    ));
                    groups.len() - 1
                }
            };
            groups[i].1.checks.push(IdnDoctorCheck {
                id: c.id.clone(),
                subject: c.subject.clone(),
                title: c.title.clone(),
                status: status(c.status),
                explanation: c.explanation.clone(),
                fix: c.fix.clone(),
            });
        }
        let mut r = IdnDoctorReport {
            ran: true,
            started_unix_ms: report.started_unix_ms,
            duration_ms: report.duration_ms,
            level: IdnDoctorLevel::Ok,
            headline: String::new(),
            problems: 0,
            warnings: 0,
            problem: None,
            groups: groups.into_iter().map(|(_, g)| g).collect(),
            facts: serde_json::to_value(&report.facts).unwrap_or_default(),
        };
        if node == NodeUse::NotUsedYet {
            node_not_used(&mut r);
        }
        finish(&mut r);
        r
    }

    /// Whether an IDN Node is installed on this machine where Vesper or IDN put one: the
    /// `vesper-idn-node` package's or IDN's own service on Linux, the Vesper Launcher's
    /// bundled Node on Windows. `extra` is another place to look (the Launcher's IDN folder).
    pub fn node_installed(extra: Option<&std::path::Path>) -> bool {
        let exe = format!("idn-node{}", std::env::consts::EXE_SUFFIX);
        if extra.is_some_and(|d| d.join(&exe).is_file()) {
            return true;
        }
        #[cfg(windows)]
        {
            std::env::var_os("ProgramFiles").is_some_and(|p| {
                std::path::Path::new(&p)
                    .join("Vesper Launcher")
                    .join("idn-node")
                    .join(&exe)
                    .is_file()
            })
        }
        #[cfg(not(windows))]
        {
            std::path::Path::new("/usr/lib/vesper-idn-node")
                .join(&exe)
                .is_file()
                || std::path::Path::new("/etc/systemd/system/idn-node.service").is_file()
        }
    }
}

#[cfg(feature = "idn-doctor")]
pub use from_idn::{from_report, group_id, node_installed};

#[cfg(test)]
mod tests {
    use super::*;

    fn check(id: &str, status: IdnCheckStatus) -> IdnDoctorCheck {
        IdnDoctorCheck {
            id: id.into(),
            subject: None,
            title: id.into(),
            status,
            explanation: "found".into(),
            fix: (status == IdnCheckStatus::Failed).then(|| "do this".into()),
        }
    }

    fn group(id: &str, checks: Vec<IdnDoctorCheck>) -> IdnDoctorGroup {
        IdnDoctorGroup {
            id: id.into(),
            title: id.into(),
            about: about(id).into(),
            status: IdnCheckStatus::Skipped,
            checks,
        }
    }

    fn report(groups: Vec<IdnDoctorGroup>) -> IdnDoctorReport {
        IdnDoctorReport {
            ran: true,
            started_unix_ms: 1,
            duration_ms: 2,
            level: IdnDoctorLevel::Ok,
            headline: String::new(),
            problems: 0,
            warnings: 0,
            problem: None,
            groups,
            facts: serde_json::json!({"host": "booth"}),
        }
    }

    #[test]
    fn problems_come_first_and_set_the_headline() {
        let mut r = report(vec![
            group(
                "network",
                vec![check("network.interface", IdnCheckStatus::Ok)],
            ),
            group(
                "discovery",
                vec![
                    check("discovery.server", IdnCheckStatus::Ok),
                    check("discovery.sources", IdnCheckStatus::Failed),
                ],
            ),
            group(
                "firewall",
                vec![check("firewall.status", IdnCheckStatus::Warning)],
            ),
            group(
                "media",
                vec![check("media.receive", IdnCheckStatus::Skipped)],
            ),
        ]);
        finish(&mut r);
        let ids: Vec<_> = r.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["discovery", "firewall", "network", "media"]);
        assert_eq!(r.groups[0].status, IdnCheckStatus::Failed);
        assert_eq!(r.groups[0].checks[0].id, "discovery.sources");
        assert_eq!(r.groups[2].status, IdnCheckStatus::Ok);
        assert_eq!(r.groups[3].status, IdnCheckStatus::Skipped);
        assert_eq!((r.problems, r.warnings), (1, 1));
        assert_eq!(r.level, IdnDoctorLevel::Problem);
        assert!(r.headline.starts_with("One problem"), "{}", r.headline);
        let t = r.to_text();
        assert!(
            t.contains("[X] discovery.sources: found\n      Fix: do this"),
            "{t}"
        );
        assert!(t.contains("\"host\": \"booth\""), "{t}");
    }

    #[test]
    fn a_missing_node_is_not_used_yet() {
        let mut r = report(vec![
            group("node", vec![check("node.running", IdnCheckStatus::Failed)]),
            group("clock", vec![check("clock.site", IdnCheckStatus::Warning)]),
            group("network", vec![check("network.up", IdnCheckStatus::Ok)]),
        ]);
        node_not_used(&mut r);
        finish(&mut r);
        assert_eq!(r.level, IdnDoctorLevel::Ok);
        let node = r.groups.iter().find(|g| g.id == "node").unwrap();
        assert_eq!(node.status, IdnCheckStatus::Skipped);
        assert_eq!(node.checks[0].explanation, NODE_NOT_USED);
        assert_eq!(node.checks[0].fix, None);
    }

    /// A hosted Node that failed is a problem with its reason, never "not used" (R9 A4-2).
    #[test]
    fn a_failed_hosted_node_is_a_problem() {
        let mut r = report(vec![group(
            "network",
            vec![check("network.up", IdnCheckStatus::Ok)],
        )]);
        finish(&mut r);
        hosting_failed(
            &mut r,
            "the IDN Node couldn't start in this program (refused)",
        );
        assert_eq!(r.level, IdnDoctorLevel::Problem);
        assert_eq!(r.problems, 1);
        assert_eq!(r.groups[0].id, "node");
        let c = &r.groups[0].checks[0];
        assert_eq!(c.id, NODE_HOSTING_CHECK);
        assert!(
            c.explanation.contains("couldn't start"),
            "{}",
            c.explanation
        );
        assert!(c.fix.is_some());
        // Into an existing Node group, first.
        let mut r = report(vec![group(
            "node",
            vec![check("node.running", IdnCheckStatus::Failed)],
        )]);
        hosting_failed(&mut r, "gone");
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.groups[0].checks[0].id, NODE_HOSTING_CHECK);
        assert_eq!(r.problems, 2);
    }

    #[test]
    fn wire_shape_is_camel_case_and_omits_absent_fields() {
        let mut r = report(vec![group(
            "network",
            vec![check("network.up", IdnCheckStatus::Ok)],
        )]);
        finish(&mut r);
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["level"], "ok");
        assert_eq!(v["startedUnixMs"], 1);
        assert_eq!(v["groups"][0]["checks"][0]["status"], "ok");
        assert!(v["groups"][0]["checks"][0].get("fix").is_none());
        assert!(v.get("problem").is_none());
    }

    #[cfg(feature = "idn-doctor")]
    #[test]
    fn idn_reports_map_group_by_group() {
        use ::idn_doctor::{Check, Facts, Group, Report, SCHEMA, Status, ids};
        let report = Report {
            schema: SCHEMA,
            started_unix_ms: 10,
            duration_ms: 20,
            checks: vec![
                Check::new(
                    Group::Network,
                    ids::NETWORK_INTERFACE,
                    "Network interface",
                    Status::Warning,
                    "Wi-Fi",
                )
                .subject("wlan0")
                .fix("Use a cable."),
                Check::new(
                    Group::Node,
                    ids::NODE_RUNNING,
                    "IDN Node",
                    Status::Failed,
                    "No IDN Node answers.",
                )
                .fix("Start it."),
                Check::new(
                    Group::SharedNetwork,
                    ids::SHARED_NETWORK_DEVICES,
                    "Shared network",
                    Status::Ok,
                    "None.",
                ),
            ],
            facts: Facts {
                host: "booth".into(),
                ..Facts::default()
            },
        };
        let r = from_report(&report, NodeUse::NotUsedYet);
        assert_eq!(r.groups[0].id, "network");
        assert_eq!(r.groups[0].title, Group::Network.title());
        assert_eq!(r.groups[0].checks[0].subject.as_deref(), Some("wlan0"));
        assert_eq!(r.groups[0].checks[0].fix.as_deref(), Some("Use a cable."));
        assert_eq!(r.level, IdnDoctorLevel::Warning);
        let ids: Vec<_> = r.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["network", "node", "shared_network"]);
        assert_eq!(r.groups[1].checks[0].explanation, NODE_NOT_USED);
        assert_eq!(r.facts["host"], "booth");
        let r = from_report(&report, NodeUse::Installed);
        assert_eq!(r.level, IdnDoctorLevel::Problem);
        assert_eq!(r.groups[0].id, "node");
        assert_eq!(r.groups[0].checks[0].fix.as_deref(), Some("Start it."));
    }
}
