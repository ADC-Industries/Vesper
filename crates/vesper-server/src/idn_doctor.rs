//! IDN's network checks on the server's machine (`GET /api/v1/diagnostics/idn`, operators and
//! admins): IDN Open Protocol's doctor library (`idn_open_protocol::doctor`) with the GPU's
//! encoders and decoder (`idn_ffmpeg::doctor::add`, from the FFmpeg the server probed once at
//! its start, [`media::machine_ffmpeg`]), shown next to Vesper's own diagnostics.
//!
//! The checks take a few seconds (they listen on the network); they run off the async threads
//! within [`TIMEOUT`], one run at a time, and a report from the last [`REUSE`] is given again
//! instead of running them twice. The report is mapped by [`protocol::idn_doctor::from_report`]
//! (groups, problems first, each check's explanation and fix); without an IDN Node (none hosted
//! by the server or used by it, none installed) its checks read "not used by this machine yet",
//! and a Node the server should host but doesn't is a problem with the reason
//! ([`MachineNode::Failed`]).

use idn_open_protocol::doctor::{self, Group, Options, Report};
use idn_open_protocol::node::Node;
use protocol::IdnDoctorReport;
use protocol::idn_doctor::NodeUse;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the checks may take in all.
pub const TIMEOUT: Duration = Duration::from_secs(45);
/// How long a report is given again instead of running the checks again.
pub const REUSE: Duration = Duration::from_secs(10);

/// What makes the IDN doctor report ([`crate::ServerConfig::idn_doctor`]): tests pass a
/// synthetic one. Called off the async threads.
#[derive(Clone)]
pub struct DoctorRun(pub Arc<dyn Fn(NodeUse) -> Report + Send + Sync>);

impl std::fmt::Debug for DoctorRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DoctorRun")
    }
}

/// The checks the server runs: every group but the media tests (they need a source named),
/// then the GPU's. `conn`: the server's own connection to the machine's Node, asked instead
/// of a connection of the doctor's own (`None`: the doctor probes the Node itself).
pub fn options(node: NodeUse, conn: Option<Arc<Node>>) -> Options {
    Options {
        groups: Some(vec![
            Group::Network,
            Group::Node,
            Group::Clock,
            Group::Firewall,
            Group::SharedNetwork,
            Group::Discovery,
        ]),
        // Without a Node, nothing waits for one: sources are found by mDNS.
        use_node: node == NodeUse::Installed,
        app_name: protocol::PRODUCT_ID.into(),
        node: conn.filter(|_| node == NodeUse::Installed),
        discovery_time: Duration::from_secs(3),
        service_types_time: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(2),
        ..Options::default()
    }
}

/// IDN's checks on this machine, with the GPU's (`conn`: see [`options`]).
pub fn run_checks(node: NodeUse, conn: Option<Arc<Node>>) -> Report {
    let mut r = doctor::run(&options(node, conn));
    idn_ffmpeg::doctor::add(&mut r, media::machine_ffmpeg());
    r
}

/// The machine's IDN Node as the server has it, for the checks ([`IdnDoctor::new`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineNode {
    /// In use: hosted by the server, or one it is a client of. Its checks count.
    InUse,
    /// The server should host it but none runs (the reason: starting it failed, or the Node it
    /// used went away): its checks count and the reason is a problem.
    Failed(String),
    /// None wanted here (`IDN_NODE=off`, hosting off with none running, a server that doesn't
    /// use the machine's Node): its checks count only with an IDN Node installed.
    NotUsed,
}

/// The checks' runner and its last report.
pub struct IdnDoctor {
    run: DoctorRun,
    /// The machine's IDN Node as the server has it.
    machine_node: Arc<dyn Fn() -> MachineNode + Send + Sync>,
    last: tokio::sync::Mutex<Option<(Instant, IdnDoctorReport)>>,
}

impl IdnDoctor {
    /// With this runner (`None`: IDN's checks, [`run_checks`], asking the Node over the
    /// connection `conn` gives when the machine has one); `machine_node` says how the server
    /// has the machine's IDN Node.
    pub fn new(
        run: Option<DoctorRun>,
        machine_node: Arc<dyn Fn() -> MachineNode + Send + Sync>,
        conn: Arc<dyn Fn() -> Option<Arc<Node>> + Send + Sync>,
    ) -> Self {
        IdnDoctor {
            run: run.unwrap_or_else(|| {
                DoctorRun(Arc::new(move |n| {
                    run_checks(n, (n == NodeUse::Installed).then(|| conn()).flatten())
                }))
            }),
            machine_node,
            last: tokio::sync::Mutex::new(None),
        }
    }

    /// The report: a recent one again, else the checks run now (one run at a time; a second
    /// request waits for the first one's report).
    pub async fn report(&self) -> IdnDoctorReport {
        let mut last = self.last.lock().await;
        if let Some((at, r)) = &*last
            && at.elapsed() < REUSE
        {
            return r.clone();
        }
        let machine = (self.machine_node)();
        let node = if machine != MachineNode::NotUsed || protocol::idn_doctor::node_installed(None)
        {
            NodeUse::Installed
        } else {
            NodeUse::NotUsedYet
        };
        let run = self.run.clone();
        let r =
            match tokio::time::timeout(TIMEOUT, tokio::task::spawn_blocking(move || (run.0)(node)))
                .await
            {
                Ok(Ok(r)) => {
                    let mut r = protocol::idn_doctor::from_report(&r, node);
                    if let MachineNode::Failed(why) = &machine {
                        protocol::idn_doctor::hosting_failed(&mut r, why);
                    }
                    r
                }
                Ok(Err(e)) => IdnDoctorReport::not_run(
                    "The network check stopped with an error.",
                    format!("IDN's checks stopped: {e}"),
                ),
                Err(_) => IdnDoctorReport::not_run(
                    "The network check didn't finish.",
                    format!("IDN's checks didn't finish within {} s", TIMEOUT.as_secs()),
                ),
            };
        *last = Some((Instant::now(), r.clone()));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use idn_open_protocol::doctor::{Facts, SCHEMA};
    use std::sync::Mutex;

    fn empty() -> Report {
        Report {
            schema: SCHEMA,
            started_unix_ms: 0,
            duration_ms: 0,
            checks: Vec::new(),
            facts: Facts::default(),
        }
    }

    /// The server's own hosted Node (or one it is a client of) makes the Node's checks count,
    /// even with no IDN Node installed on the machine.
    #[tokio::test]
    async fn a_hosted_node_is_checked() {
        let seen = Arc::new(Mutex::new(None));
        let got = seen.clone();
        let doctor = IdnDoctor::new(
            Some(DoctorRun(Arc::new(move |n| {
                *got.lock().unwrap() = Some(n);
                empty()
            }))),
            Arc::new(|| MachineNode::InUse),
            Arc::new(|| None),
        );
        doctor.report().await;
        assert_eq!(*seen.lock().unwrap(), Some(NodeUse::Installed));
    }

    /// A Node the server should host but doesn't is a problem with the reason, its checks
    /// counted, never "not used by this machine" (R9 A4-2).
    #[tokio::test]
    async fn a_failed_hosted_node_is_a_problem() {
        let seen = Arc::new(Mutex::new(None));
        let got = seen.clone();
        let doctor = IdnDoctor::new(
            Some(DoctorRun(Arc::new(move |n| {
                *got.lock().unwrap() = Some(n);
                empty()
            }))),
            Arc::new(|| MachineNode::Failed("the IDN Node couldn't start (refused)".into())),
            Arc::new(|| None),
        );
        let r = doctor.report().await;
        assert_eq!(*seen.lock().unwrap(), Some(NodeUse::Installed));
        assert_eq!(r.level, protocol::IdnDoctorLevel::Problem, "{}", r.headline);
        let c = &r.groups[0].checks[0];
        assert_eq!(c.id, protocol::idn_doctor::NODE_HOSTING_CHECK);
        assert!(c.explanation.contains("refused"), "{}", c.explanation);
    }

    /// The server's own connection goes to the doctor only when the Node's checks run.
    #[test]
    fn the_doctor_asks_the_servers_node_connection() {
        assert!(options(NodeUse::Installed, None).node.is_none());
        assert!(options(NodeUse::Installed, None).use_node);
        assert!(!options(NodeUse::NotUsedYet, None).use_node);
    }
}
