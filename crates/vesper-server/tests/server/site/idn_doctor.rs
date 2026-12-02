//! IDN's network checks on the server's machine (`GET /api/v1/diagnostics/idn`): a synthetic
//! IDN doctor report (the server's runner replaced, nothing listens on the network) shown as
//! Vesper shows it, problems first with IDN's fix and the GPU's group, given again within
//! the reuse window; operators and admins only (a locked PIN client is a viewer: `403`).

use super::*;
use idn_open_protocol::doctor::{Check, Facts, Group, Report, SCHEMA, Status, ids};
use std::sync::atomic::{AtomicUsize, Ordering};
use vesper_server::idn_doctor::DoctorRun;

fn synthetic() -> Report {
    Report {
        schema: SCHEMA,
        started_unix_ms: 1_764_000_000_000,
        duration_ms: 4_200,
        checks: vec![
            Check::new(
                Group::Network,
                ids::NETWORK_INTERFACE,
                "Network interface",
                Status::Ok,
                "Wired, 1000 Mbit/s.",
            )
            .subject("eth0"),
            Check::new(
                Group::Discovery,
                ids::DISCOVERY_SOURCES,
                "Sources",
                Status::Failed,
                "No sources were found.",
            )
            .fix("Check that the senders are on this network."),
            Check::new(
                Group::Gpu,
                ids::GPU_ENCODERS,
                "Hardware encoders",
                Status::Ok,
                "H.264 (VA-API).",
            ),
        ],
        facts: Facts {
            host: "test-server".into(),
            ..Facts::default()
        },
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn idn_checks_for_operators_problems_first() {
    let fx = fixture("site-idn-doctor");
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        idn_doctor: Some(DoctorRun(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            synthetic()
        }))),
        ..ServerConfig::new(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a, b) = (Some(a.as_str()), Some(b.as_str()));

    // Without a key: refused before anything runs.
    assert_eq!(
        call(addr, "GET", "/api/v1/diagnostics/idn", None, None)
            .await
            .status,
        401
    );

    // Access "open": a paired client is the site's admin.
    let r = ok(
        &call(addr, "GET", "/api/v1/diagnostics/idn", b, None).await,
        200,
        "idn checks",
    );
    assert_eq!(r["ran"], true);
    assert_eq!(r["level"], "problem", "{r}");
    assert_eq!(r["problems"], 1);
    assert_eq!(r["groups"][0]["id"], "discovery", "problems first: {r}");
    assert_eq!(r["groups"][0]["status"], "failed");
    assert_eq!(
        r["groups"][0]["checks"][0]["fix"],
        "Check that the senders are on this network."
    );
    assert!(
        r["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["id"] == "gpu"),
        "{r}"
    );
    assert_eq!(r["groups"][1]["checks"][0]["subject"], "eth0");
    assert_eq!(r["facts"]["host"], "test-server");
    assert!(
        r["groups"][1]["about"]
            .as_str()
            .unwrap()
            .contains("network"),
        "{r}"
    );
    // Asked again at once: the same report, not a second run.
    ok(
        &call(addr, "GET", "/api/v1/diagnostics/idn", b, None).await,
        200,
        "again",
    );
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Access "users", nobody signed in: a paired PC is a viewer and may not run the checks.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/root",
            a,
            Some(json!({"role": "admin", "password": "root-password"})),
        )
        .await,
        200,
        "an admin user",
    );
    ok(&set_access(addr, a, "users").await, 200, "users");
    assert_eq!(
        call(addr, "GET", "/api/v1/diagnostics/idn", b, None)
            .await
            .status,
        403,
        "a viewer runs no checks"
    );
    // Vesper's own diagnostics stay open to every paired client.
    assert_eq!(
        call(addr, "GET", "/api/v1/diagnostics", b, None)
            .await
            .status,
        200
    );
}
