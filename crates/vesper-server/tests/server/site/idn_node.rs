//! `SiteStatus.idnNode`: how the server has the machine's IDN Node (hosted in the server, a
//! client of one already running, or none with the reason). A real hosted Node isn't started
//! here: it takes the machine's endpoint and fixed ports (PTP) and looks for a site on the
//! network; its decisions are `vesper-idn-host`'s unit tests.

use super::*;

/// A stand-in for the machine's Node that reports `status` and nothing else (unavailable with
/// hosting on: a hosting failure with the reason, as `MachineNode::hosting_failed`).
#[derive(Debug)]
struct ReportingNodes(protocol::IdnNodeStatus);

impl vesper_server::mosaic::Nodes for ReportingNodes {
    fn own(&self) -> Option<String> {
        self.0.fingerprint.clone()
    }
    fn source_name(&self, name: &str) -> String {
        format!("SITEHOST ({name})")
    }
    fn apply(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
        _: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        Err("no Node in this test".into())
    }
    fn report(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        None
    }
    fn status(&self) -> protocol::IdnNodeStatus {
        self.0.clone()
    }
    fn hosting_failed(&self) -> Option<String> {
        (self.0.mode == protocol::IdnNodeMode::Unavailable && !self.0.client_only)
            .then(|| self.0.reason.clone())
            .flatten()
    }
}

async fn start_reporting(fx: &Fixture, status: protocol::IdnNodeStatus) -> RunningServer {
    start(ServerConfig {
        // IDN's checks replaced: a report with no checks, nothing listens on the network.
        idn_doctor: Some(vesper_server::idn_doctor::DoctorRun(Arc::new(|_| {
            ::idn_doctor::Report {
                schema: ::idn_doctor::SCHEMA,
                started_unix_ms: 0,
                duration_ms: 0,
                checks: Vec::new(),
                facts: Default::default(),
            }
        }))),
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_nodes: Some(Arc::new(ReportingNodes(status))),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_the_machines_node_says_why() {
    let fx = fixture("site-idn-node-none");
    let server = start_site(&fx, true).await;
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["idnNode"]["mode"], "unavailable", "{st}");
    assert!(st["idnNode"]["reason"].is_string(), "{st}");
    assert!(st["idnNode"].get("clientOnly").is_none(), "{st}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosted_node_is_reported() {
    let fx = fixture("site-idn-node-hosted");
    let server = start_reporting(
        &fx,
        protocol::IdnNodeStatus {
            mode: protocol::IdnNodeMode::Hosted,
            fingerprint: Some("ab".repeat(32)),
            site_address: Some("192.0.2.20".into()),
            site_state: Some("enrolled".into()),
            clock_locked: Some(true),
            ..Default::default()
        },
    )
    .await;
    let st = get_json(server.addr, "/api/v1/site").await;
    let n = &st["idnNode"];
    assert_eq!(n["mode"], "hosted", "{st}");
    assert_eq!(n["fingerprint"], "ab".repeat(32));
    assert_eq!(n["siteAddress"], "192.0.2.20");
    assert_eq!(n["siteState"], "enrolled");
    assert_eq!(n["clockLocked"], true);
    assert!(n.get("reason").is_none(), "{st}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn client_only_without_a_running_node_is_unavailable_with_the_reason() {
    let fx = fixture("site-idn-node-client-only");
    let server = start_reporting(
        &fx,
        protocol::IdnNodeStatus {
            mode: protocol::IdnNodeMode::Unavailable,
            reason: Some("hosting the IDN Node is off on this machine (client only)".into()),
            client_only: true,
            ..Default::default()
        },
    )
    .await;
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["idnNode"]["mode"], "unavailable", "{st}");
    assert_eq!(st["idnNode"]["clientOnly"], true, "{st}");
    assert!(
        st["idnNode"]["reason"]
            .as_str()
            .unwrap()
            .contains("client only")
    );
    server.shutdown().await.unwrap();
}

/// A Node the server should host but couldn't start is a problem in IDN's checks with the
/// reason, never "not used by this machine" (R9 A4-2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_node_that_failed_is_a_problem_in_the_idn_checks() {
    let fx = fixture("site-idn-node-failed");
    let server = start_reporting(
        &fx,
        protocol::IdnNodeStatus {
            mode: protocol::IdnNodeMode::Unavailable,
            reason: Some("the IDN Node couldn't start in this program (refused)".into()),
            ..Default::default()
        },
    )
    .await;
    let r = get_json(server.addr, "/api/v1/diagnostics/idn").await;
    assert_eq!(r["level"], "problem", "{r}");
    assert_eq!(r["groups"][0]["id"], "node", "{r}");
    let c = &r["groups"][0]["checks"][0];
    assert_eq!(c["id"], protocol::idn_doctor::NODE_HOSTING_CHECK, "{r}");
    assert!(
        c["explanation"].as_str().unwrap().contains("refused"),
        "{r}"
    );
    server.shutdown().await.unwrap();
}

/// Hosting off with none running: nothing to fix here, no hosting problem.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn client_only_without_a_node_is_no_hosting_problem() {
    let fx = fixture("site-idn-node-client-only-doctor");
    let server = start_reporting(
        &fx,
        protocol::IdnNodeStatus {
            mode: protocol::IdnNodeMode::Unavailable,
            reason: Some("hosting the IDN Node is off on this machine (client only)".into()),
            client_only: true,
            ..Default::default()
        },
    )
    .await;
    let r = get_json(server.addr, "/api/v1/diagnostics/idn").await;
    assert_eq!(r["level"], "ok", "{r}");
    assert_eq!(r["problems"], 0, "{r}");
    server.shutdown().await.unwrap();
}

/// The hosted Node's remembered sites and its latest site notice reach `GET /api/v1/site`
/// (the Launcher's This PC reads them on loopback).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosted_nodes_remembered_sites_are_reported() {
    let fx = fixture("site-idn-node-sites");
    let site = |name: &str, active: bool| protocol::IdnSite {
        name: name.into(),
        id: Some("00112233aabbccdd".into()),
        server: "192.0.2.10:5959".into(),
        active,
        found: active,
        joined: true,
        ..Default::default()
    };
    let server = start_reporting(
        &fx,
        protocol::IdnNodeStatus {
            mode: protocol::IdnNodeMode::Hosted,
            site_state: Some("enrolled".into()),
            sites: vec![site("Main Campus", true), site("Chapel", false)],
            site_notice: Some(protocol::IdnSiteNotice {
                kind: protocol::IdnSiteNoticeKind::Revoked,
                site: Some("Old Hall".into()),
                text: "Old Hall revoked this machine".into(),
                at: 1_800_000_000,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await;
    let st = get_json(server.addr, "/api/v1/site").await;
    let n = &st["idnNode"];
    assert_eq!(n["sites"][0]["name"], "Main Campus", "{st}");
    assert_eq!(n["sites"][0]["active"], true);
    assert_eq!(n["sites"][1]["active"], false);
    assert!(n["sites"][1].get("revoked").is_none(), "{st}");
    assert_eq!(n["siteNotice"]["kind"], "revoked");
    assert_eq!(n["siteNotice"]["site"], "Old Hall");
    server.shutdown().await.unwrap();
}

/// A stand-in for a Node this server hosts: its key goes to the Site Manager as its host, and
/// it notes what it is told about the Site Manager beside it and any join code handed to it.
#[derive(Debug, Default)]
struct OwnNodes {
    spki: String,
    told: std::sync::Mutex<Vec<Option<(std::path::PathBuf, String)>>>,
    codes: std::sync::Mutex<Vec<String>>,
}

impl vesper_server::mosaic::Nodes for OwnNodes {
    fn own(&self) -> Option<String> {
        Some("fp-own-node".into())
    }
    fn source_name(&self, name: &str) -> String {
        format!("SITEHOST ({name})")
    }
    fn apply(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
        _: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        Err("no Node in this test".into())
    }
    fn report(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        None
    }
    fn host_identity(&self) -> Option<(String, String)> {
        Some((self.spki.clone(), "Booth Node".into()))
    }
    fn own_site_manager(&self, sm: Option<(&std::path::Path, &str)>) -> Result<(), String> {
        self.told
            .lock()
            .unwrap()
            .push(sm.map(|(d, s)| (d.to_path_buf(), s.to_string())));
        Ok(())
    }
    fn join_own_site(&self, _: &vesper_server::site::Site, code: &str) -> Result<(), String> {
        self.codes.lock().unwrap().push(code.to_string());
        Ok(())
    }
}

/// IDN Beta64+: the Node the server hosts is named to the Site Manager as its host and, after
/// the Site Manager's start, told that it is its own (`set_own_site_manager`: its folder and
/// `127.0.0.1:<discovery port>`), so it is in the site with no code or approval: the server
/// hands it no join code and opens no window for it. At the stop it is told there is none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosted_node_is_told_the_site_manager_beside_it_is_its_own() {
    let fx = fixture("site-idn-node-own-sm");
    // A synthetic Ed25519 key's SubjectPublicKeyInfo, hex.
    let spki: String = idn_open_protocol::trust::pki::spki(&[7u8; 32])
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let nodes = Arc::new(OwnNodes {
        spki,
        ..Default::default()
    });
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        mosaic_nodes: Some(nodes.clone()),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_eq!(st["running"], true, "{st}");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let told = loop {
        if let Some(t) = nodes.told.lock().unwrap().first().cloned() {
            break t;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the hosted Node was never told its Site Manager"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let (dir, at) = told.expect("told a Site Manager, not none");
    assert_eq!(dir, fx.dir.join("machine/site-manager"));
    let port = at
        .strip_prefix("127.0.0.1:")
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("the Discovery Server's address on this machine: {at}"));
    assert_ne!(port, 0, "{at}");
    // A few rounds: no join code for it, and no approval window opened for it.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        nodes.codes.lock().unwrap().is_empty(),
        "a join code was handed to a Node in the site already"
    );
    let st = get_json(server.addr, "/api/v1/site").await;
    assert_ne!(st["pairingOpen"], true, "{st}");
    server.shutdown().await.unwrap();
    assert_eq!(
        nodes.told.lock().unwrap().last().cloned(),
        Some(None),
        "told at the stop that no Site Manager runs beside it"
    );
    std::fs::remove_dir_all(&fx.dir).ok();
}
